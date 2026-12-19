//! Windows: Named Pipe nur für den eigenen Benutzer (siehe [`super`]).

use super::{BindFehler, Trenner, VerbindFehler, Verbindung};
use std::io::{self, Read, Write};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE,
    ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_OPERATION_ABORTED,
    ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE,
    HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT, WIN32_ERROR,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, WaitNamedPipeW, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenProcessToken, WaitForSingleObject,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

const PUFFER: u32 = 64 * 1024;
/// Prüftakt beim Warten auf Verbindungen (Stopp-Signal).
const TAKT_MS: u32 = 200;

/// Eigenes Handle (schließt beim Fallenlassen).
struct Handle(HANDLE);

// SAFETY: Ein Kernel-Handle darf aus jedem Thread benutzt werden; Lebensdauer über `Arc`/Drop.
unsafe impl Send for Handle {}
// SAFETY: siehe oben – Windows synchronisiert die Zugriffe auf das Objekt selbst.
unsafe impl Sync for Handle {}

impl Handle {
    fn gueltig(handle: HANDLE) -> Option<Self> {
        (!handle.is_null() && handle != INVALID_HANDLE_VALUE).then_some(Self(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: das Handle gehört nur uns und wird genau einmal geschlossen.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Mit `LocalAlloc` belegter Speicher aus Win32 (z. B. Sicherheitsbeschreibung).
struct Lokal(*mut core::ffi::c_void);

// SAFETY: unveränderlicher Speicherblock; wird nur am Ende freigegeben.
unsafe impl Send for Lokal {}
// SAFETY: siehe oben.
unsafe impl Sync for Lokal {}

impl Drop for Lokal {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Speicher stammt aus LocalAlloc der jeweiligen API.
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}

fn breit(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn letzter_fehler() -> WIN32_ERROR {
    // SAFETY: liest nur den Thread-Fehlerwert.
    unsafe { GetLastError() }
}

fn io_fehler(code: WIN32_ERROR) -> io::Error {
    io::Error::from_raw_os_error(i32::try_from(code).unwrap_or(i32::MAX))
}

/// Nullterminierte UTF-16-Zeichenkette in `String` (gibt den Speicher frei).
fn pwstr_nehmen(text: *mut u16) -> String {
    if text.is_null() {
        return String::new();
    }
    let lokal = Lokal(text.cast());
    let mut laenge = 0_usize;
    // SAFETY: die API liefert eine nullterminierte Zeichenkette.
    unsafe {
        while *text.add(laenge) != 0 {
            laenge = laenge.saturating_add(1);
        }
    }
    // SAFETY: `laenge` Zeichen ab `text` sind gültig.
    let zeichen = unsafe { std::slice::from_raw_parts(text, laenge) };
    let ergebnis = String::from_utf16_lossy(zeichen);
    drop(lokal);
    ergebnis
}

fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text: *mut u16 = null_mut();
    // SAFETY: `sid` ist eine gültige SID; das Ergebnis geben wir mit LocalFree frei.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io_fehler(letzter_fehler()));
    }
    Ok(pwstr_nehmen(text))
}

/// SID des eigenen Benutzers als Text (`S-1-5-21-…`).
pub fn eigene_sid() -> io::Result<String> {
    let mut token: HANDLE = null_mut();
    // SAFETY: Pseudo-Handle des eigenen Prozesses; Token wird über `Handle` geschlossen.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io_fehler(letzter_fehler()));
    }
    let token = Handle::gueltig(token).ok_or_else(|| io::Error::other("kein Token"))?;
    let mut laenge = 0_u32;
    // SAFETY: Größenabfrage ohne Puffer (schlägt erwartungsgemäß fehl, setzt `laenge`).
    unsafe {
        GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut laenge);
    }
    if laenge == 0 {
        return Err(io_fehler(letzter_fehler()));
    }
    // u64-Puffer für die Ausrichtung von TOKEN_USER
    let woerter = usize::try_from(laenge).unwrap_or(0).div_ceil(8);
    let mut puffer = vec![0_u64; woerter.max(1)];
    // SAFETY: Puffer hat mindestens `laenge` Bytes.
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            puffer.as_mut_ptr().cast(),
            laenge,
            &mut laenge,
        )
    } == 0
    {
        return Err(io_fehler(letzter_fehler()));
    }
    // SAFETY: die API hat eine TOKEN_USER-Struktur an den Anfang des Puffers geschrieben.
    let user = unsafe { &*puffer.as_ptr().cast::<TOKEN_USER>() };
    sid_text(user.User.Sid)
}

/// SID des Besitzers eines Kernel-Objekts (hier: der Pipe).
fn besitzer_sid(handle: HANDLE) -> io::Result<String> {
    let mut besitzer: PSID = null_mut();
    let mut beschreibung: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: Handle mit READ_CONTROL (in GENERIC_READ); Beschreibung wird mit LocalFree freigegeben.
    let rc = unsafe {
        GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut besitzer,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut beschreibung,
        )
    };
    let _frei = Lokal(beschreibung);
    if rc != 0 {
        return Err(io_fehler(rc));
    }
    if besitzer.is_null() {
        return Err(io::Error::other("Pipe ohne Besitzer"));
    }
    sid_text(besitzer)
}

/// Pipe-Name aus der SID (kurzer Hash, damit der Name keine SID verrät).
pub fn standard_adresse(_daten: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let sid = eigene_sid()?;
    let hash = crate::schluessel::hex(&Sha256::digest(sid.as_bytes()));
    let kurz = hash.get(..16).unwrap_or(&hash);
    Ok(format!(r"\\.\pipe\visutex-mcp-{kurz}"))
}

/// Sicherheitsbeschreibung: Besitzer = eigene SID, DACL geschützt, Vollzugriff nur eigene SID.
fn beschreibung_bauen() -> io::Result<Lokal> {
    let sid = eigene_sid()?;
    let sddl = breit(&format!("O:{sid}D:P(A;;GA;;;{sid})"));
    let mut beschreibung: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: nullterminierte SDDL; Ergebnis wird mit LocalFree freigegeben.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut beschreibung,
            null_mut(),
        )
    } == 0
    {
        return Err(io_fehler(letzter_fehler()));
    }
    Ok(Lokal(beschreibung))
}

fn ereignis() -> io::Result<Handle> {
    // SAFETY: unbenanntes Ereignis mit manuellem Zurücksetzen.
    let handle = unsafe { CreateEventW(null(), 1, 0, null()) };
    Handle::gueltig(handle).ok_or_else(|| io_fehler(letzter_fehler()))
}

/// Zählt die lebenden eigenen Pipe-Instanzen (wartend oder verbunden). Solange eine lebt, ist der
/// Name belegt; erst bei null muss die nächste Instanz wieder mit `FIRST_PIPE_INSTANCE` entstehen.
struct Lebend(Arc<AtomicUsize>);

impl Lebend {
    fn new(zaehler: &Arc<AtomicUsize>) -> Self {
        zaehler.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(zaehler))
    }
}

impl Drop for Lebend {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Eine eigene Pipe-Instanz des Dienstes.
struct Instanz {
    handle: Handle,
    _lebend: Lebend,
}

/// Eine Pipe-Verbindung (beide Seiten).
struct Rohr {
    handle: Handle,
    getrennt: AtomicBool,
    server: bool,
    _lebend: Option<Lebend>,
}

impl Rohr {
    fn trennen(&self) {
        self.getrennt.store(true, Ordering::SeqCst);
        // SAFETY: bricht nur E/A dieses Handles ab; Handle lebt (Arc) bis alle Hälften fort sind.
        unsafe {
            CancelIoEx(self.handle.0, null());
            if self.server {
                DisconnectNamedPipe(self.handle.0);
            }
        }
    }
}

fn ist_ende(code: WIN32_ERROR) -> bool {
    matches!(
        code,
        ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED | ERROR_OPERATION_ABORTED | ERROR_NO_DATA
    )
}

struct Haelfte {
    rohr: Arc<Rohr>,
    ereignis: Handle,
}

impl Haelfte {
    /// Überlappende E/A starten und auf das Ende warten; `Ok(None)` = Verbindung zu Ende.
    fn uebertragen(&self, lesen: bool, zeiger: *mut u8, laenge: u32) -> io::Result<Option<u32>> {
        if self.rohr.getrennt.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let mut ov = OVERLAPPED {
            hEvent: self.ereignis.0,
            ..OVERLAPPED::default()
        };
        let handle = self.rohr.handle.0;
        // SAFETY: Puffer und OVERLAPPED leben bis zum Ende der E/A (wir warten unten blockierend).
        let gestartet = unsafe {
            if lesen {
                ReadFile(handle, zeiger, laenge, null_mut(), &mut ov)
            } else {
                WriteFile(handle, zeiger, laenge, null_mut(), &mut ov)
            }
        };
        if gestartet == 0 {
            let code = letzter_fehler();
            if code != ERROR_IO_PENDING {
                return if ist_ende(code) {
                    Ok(None)
                } else {
                    Err(io_fehler(code))
                };
            }
            // Wettlauf (Review R10 N4): wurde zwischen Prüfung und Start getrennt, lief
            // `CancelIoEx` des Trenners evtl. vor unserer E/A – dann selbst abbrechen.
            if self.rohr.getrennt.load(Ordering::SeqCst) {
                // SAFETY: bricht nur diese E/A ab; das Ergebnis wird unten abgewartet.
                unsafe {
                    CancelIoEx(handle, &ov);
                }
            }
        }
        let mut uebertragen = 0_u32;
        // SAFETY: wartet auf genau diese E/A (bWait = TRUE).
        if unsafe { GetOverlappedResult(handle, &ov, &mut uebertragen, 1) } == 0 {
            let code = letzter_fehler();
            return if ist_ende(code) {
                Ok(None)
            } else {
                Err(io_fehler(code))
            };
        }
        Ok(Some(uebertragen))
    }
}

impl Read for Haelfte {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let laenge = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        match self.uebertragen(true, buf.as_mut_ptr(), laenge)? {
            Some(n) => Ok(usize::try_from(n).unwrap_or(0)),
            None => Ok(0),
        }
    }
}

impl Write for Haelfte {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let laenge = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        match self.uebertragen(false, buf.as_ptr().cast_mut(), laenge)? {
            Some(0) | None => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "Verbindung beendet",
            )),
            Some(n) => Ok(usize::try_from(n).unwrap_or(0)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn verbindung_aus(handle: Handle, server: bool, lebend: Option<Lebend>) -> io::Result<Verbindung> {
    let rohr = Arc::new(Rohr {
        handle,
        getrennt: AtomicBool::new(false),
        server,
        _lebend: lebend,
    });
    let lesen = Haelfte {
        rohr: Arc::clone(&rohr),
        ereignis: ereignis()?,
    };
    let schreiben = Haelfte {
        rohr: Arc::clone(&rohr),
        ereignis: ereignis()?,
    };
    Ok(Verbindung {
        lesen: Box::new(lesen),
        schreiben: Box::new(schreiben),
        trenner: Trenner::new(move || rohr.trennen()),
    })
}

/// Wem gehört eine schon vorhandene Pipe dieses Namens?
#[derive(Debug, PartialEq, Eq)]
enum Besitz {
    Eigen,
    Fremd(String),
    Unklar,
}

/// Prüft eine vorhandene Pipe (Review R10 M2): Öffnen verweigert → fremd (eine eigene Pipe gewährt
/// uns Vollzugriff); geöffnet → Besitzer-SID vergleichen. Es wird nichts gesendet.
fn besitz_pruefen(name: &[u16]) -> Besitz {
    for _ in 0..3 {
        // SAFETY: nullterminierter Name; SQOS „Identifikation“.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ,
                0,
                null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        };
        if let Some(handle) = Handle::gueltig(handle) {
            return match (besitzer_sid(handle.0), eigene_sid()) {
                (Ok(besitzer), Ok(eigene)) if besitzer == eigene => Besitz::Eigen,
                (Ok(besitzer), Ok(_)) => Besitz::Fremd(besitzer),
                _ => Besitz::Unklar,
            };
        }
        match letzter_fehler() {
            ERROR_ACCESS_DENIED => return Besitz::Fremd("Zugriff verweigert".into()),
            ERROR_PIPE_BUSY => {
                // SAFETY: wartet höchstens 1 s auf eine freie Instanz.
                unsafe {
                    WaitNamedPipeW(name.as_ptr(), 1000);
                }
            }
            _ => return Besitz::Unklar,
        }
    }
    Besitz::Unklar
}

/// Ausweichname, wenn ein anderer Benutzer den Standardnamen besetzt hat.
pub fn ausweich_adresse(adresse: &str) -> io::Result<String> {
    let zufall = crate::schluessel::hex(&crate::schluessel::zufall(4)?);
    Ok(format!("{adresse}-{zufall}"))
}

pub struct Server {
    adresse: String,
    name: Vec<u16>,
    beschreibung: Lokal,
    wartend: Mutex<Option<Instanz>>,
    lebende: Arc<AtomicUsize>,
    gestoppt: Arc<AtomicBool>,
}

impl Server {
    fn instanz(&self, erste: bool) -> Result<Instanz, BindFehler> {
        let attribute = SECURITY_ATTRIBUTES {
            nLength: u32::try_from(std::mem::size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
            lpSecurityDescriptor: self.beschreibung.0,
            bInheritHandle: 0,
        };
        let mut modus = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if erste {
            modus |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        // SAFETY: nullterminierter Name, gültige Sicherheitsattribute (leben in `self`).
        let handle = unsafe {
            CreateNamedPipeW(
                self.name.as_ptr(),
                modus,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                PUFFER,
                PUFFER,
                0,
                &attribute,
            )
        };
        match Handle::gueltig(handle) {
            Some(handle) => Ok(Instanz {
                handle,
                _lebend: Lebend::new(&self.lebende),
            }),
            None => {
                let code = letzter_fehler();
                if code == ERROR_ACCESS_DENIED || code == ERROR_PIPE_BUSY {
                    Err(match besitz_pruefen(&self.name) {
                        Besitz::Fremd(wer) => BindFehler::Fremd(format!(
                            "Der Pipe-Name ist von einem anderen Benutzer belegt ({wer})"
                        )),
                        Besitz::Eigen | Besitz::Unklar => BindFehler::Belegt,
                    })
                } else {
                    Err(BindFehler::Io(io_fehler(code)))
                }
            }
        }
    }

    /// Neue Instanz für den nächsten Client; ohne lebende eigene Instanz wieder mit
    /// `FIRST_PIPE_INSTANCE` (Review R10 N2).
    fn neue_instanz(&self) -> io::Result<Instanz> {
        let erste = self.lebende.load(Ordering::SeqCst) == 0;
        self.instanz(erste).map_err(|fehler| match fehler {
            BindFehler::Io(error) => error,
            other => io::Error::other(other.to_string()),
        })
    }

    fn zuruecklegen(&self, instanz: Instanz) {
        *self.wartend.lock().unwrap_or_else(PoisonError::into_inner) = Some(instanz);
    }

    pub fn binden(adresse: &str) -> Result<Self, BindFehler> {
        if !super::adresse_erlaubt(adresse) {
            return Err(BindFehler::Unsicher(format!(
                "Adresse „{}“ ist nicht erlaubt",
                crate::einzeilig(adresse, 80)
            )));
        }
        let server = Self {
            adresse: adresse.to_string(),
            name: breit(adresse),
            beschreibung: beschreibung_bauen().map_err(BindFehler::Io)?,
            wartend: Mutex::new(None),
            lebende: Arc::new(AtomicUsize::new(0)),
            gestoppt: Arc::new(AtomicBool::new(false)),
        };
        let erste = server.instanz(true)?;
        server.zuruecklegen(erste);
        Ok(server)
    }

    pub fn adresse(&self) -> &str {
        &self.adresse
    }

    pub fn stopper(&self) -> Trenner {
        let gestoppt = Arc::clone(&self.gestoppt);
        Trenner::new(move || gestoppt.store(true, Ordering::SeqCst))
    }

    pub fn annehmen(&self) -> io::Result<Option<Verbindung>> {
        let mut aktuell: Option<Instanz> = None;
        loop {
            let instanz = match aktuell.take().or_else(|| {
                self.wartend
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
            }) {
                Some(instanz) => instanz,
                None => self.neue_instanz()?,
            };
            if self.gestoppt.load(Ordering::SeqCst) {
                self.zuruecklegen(instanz);
                return Ok(None);
            }
            match self.warten(&instanz.handle) {
                Ok(Warten::Verbunden) => {}
                Ok(Warten::Gestoppt) => {
                    self.zuruecklegen(instanz);
                    return Ok(None);
                }
                Ok(Warten::Weiter) => {
                    // Client schon wieder weg: Instanz freimachen und wiederverwenden, damit der
                    // Name nicht frei wird (Review R10 N2).
                    // SAFETY: gültiges Handle einer eigenen Instanz.
                    unsafe {
                        DisconnectNamedPipe(instanz.handle.0);
                    }
                    aktuell = Some(instanz);
                    continue;
                }
                Err(error) => {
                    // SAFETY: wie oben; Instanz bleibt erhalten.
                    unsafe {
                        DisconnectNamedPipe(instanz.handle.0);
                    }
                    self.zuruecklegen(instanz);
                    return Err(error);
                }
            }
            // Vor der Übergabe die nächste Instanz anlegen, damit der Name nie frei wird.
            match self.neue_instanz() {
                Ok(naechste) => self.zuruecklegen(naechste),
                Err(fehler) => eprintln!("Nächste Pipe-Instanz fehlgeschlagen: {fehler}"),
            }
            let Instanz { handle, _lebend } = instanz;
            return verbindung_aus(handle, true, Some(_lebend)).map(Some);
        }
    }

    fn warten(&self, rohr: &Handle) -> io::Result<Warten> {
        let signal = ereignis()?;
        let mut ov = OVERLAPPED {
            hEvent: signal.0,
            ..OVERLAPPED::default()
        };
        // SAFETY: OVERLAPPED lebt bis zum Ende der Funktion; ausstehende E/A wird unten von
        // `Ausstehend` abgebrochen und abgewartet, bevor `ov` ungültig wird.
        if unsafe { ConnectNamedPipe(rohr.0, &mut ov) } != 0 {
            return Ok(Warten::Verbunden);
        }
        match letzter_fehler() {
            ERROR_PIPE_CONNECTED => return Ok(Warten::Verbunden),
            ERROR_NO_DATA => return Ok(Warten::Weiter),
            ERROR_IO_PENDING => {}
            code => return Err(io_fehler(code)),
        }
        let mut ausstehend = Ausstehend {
            handle: rohr.0,
            ov: &ov,
            offen: true,
        };
        loop {
            // SAFETY: gültiges Ereignis-Handle.
            let warte = unsafe { WaitForSingleObject(signal.0, TAKT_MS) };
            if warte == WAIT_OBJECT_0 {
                ausstehend.offen = false;
                let mut n = 0_u32;
                // SAFETY: E/A ist fertig; Ergebnis abholen.
                if unsafe { GetOverlappedResult(rohr.0, &ov, &mut n, 0) } != 0 {
                    return Ok(Warten::Verbunden);
                }
                let code = letzter_fehler();
                return if ist_ende(code) {
                    Ok(Warten::Weiter)
                } else {
                    Err(io_fehler(code))
                };
            }
            if warte != WAIT_TIMEOUT {
                // `ausstehend` bricht ab und wartet (Review R10 N3)
                return Err(io_fehler(letzter_fehler()));
            }
            if self.gestoppt.load(Ordering::SeqCst) {
                return Ok(Warten::Gestoppt);
            }
        }
    }
}

/// Wächter für ein ausstehendes `ConnectNamedPipe`: bricht beim Verlassen ab und wartet auf den
/// Abschluss, damit die E/A nie in einen ungültigen `OVERLAPPED` schreibt (Review R10 N3).
struct Ausstehend<'a> {
    handle: HANDLE,
    ov: &'a OVERLAPPED,
    offen: bool,
}

impl Drop for Ausstehend<'_> {
    fn drop(&mut self) {
        if self.offen {
            let mut n = 0_u32;
            // SAFETY: bricht genau diese E/A ab und wartet blockierend auf ihr Ende.
            unsafe {
                CancelIoEx(self.handle, self.ov);
                GetOverlappedResult(self.handle, self.ov, &mut n, 1);
            }
        }
    }
}

enum Warten {
    Verbunden,
    Gestoppt,
    Weiter,
}

/// Mit dem Dienst verbinden; wartet höchstens `frist` auf eine freie Instanz (Review R10 N20).
pub fn verbinden(adresse: &str, frist: Duration) -> Result<Verbindung, VerbindFehler> {
    if !super::adresse_erlaubt(adresse) {
        return Err(VerbindFehler::Fremd(format!(
            "Adresse „{}“ ist nicht erlaubt",
            crate::einzeilig(adresse, 80)
        )));
    }
    let ende = Instant::now() + frist;
    let name = breit(adresse);
    let handle = loop {
        // SAFETY: nullterminierter Name; SQOS „Identifikation“: der Dienst kann uns nicht vertreten.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        };
        if let Some(handle) = Handle::gueltig(handle) {
            break handle;
        }
        match letzter_fehler() {
            ERROR_FILE_NOT_FOUND => return Err(VerbindFehler::NichtDa),
            ERROR_PIPE_BUSY => {
                let rest = ende.saturating_duration_since(Instant::now());
                if rest.is_zero() {
                    return Err(VerbindFehler::Io(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "Der Dienst ist ausgelastet.",
                    )));
                }
                let ms = u32::try_from(rest.as_millis())
                    .unwrap_or(u32::MAX)
                    .clamp(1, 1000);
                // SAFETY: wartet höchstens `ms` auf eine freie Instanz.
                unsafe {
                    WaitNamedPipeW(name.as_ptr(), ms);
                }
            }
            ERROR_ACCESS_DENIED => {
                return Err(VerbindFehler::Fremd(
                    "Zugriff verweigert – der Endpunkt gehört einem anderen Benutzer".into(),
                ))
            }
            code => return Err(VerbindFehler::Io(io_fehler(code))),
        }
    };
    let eigene = eigene_sid().map_err(VerbindFehler::Io)?;
    let besitzer = besitzer_sid(handle.0).map_err(VerbindFehler::Io)?;
    if besitzer != eigene {
        return Err(VerbindFehler::Fremd(format!(
            "Die Pipe gehört {besitzer}, nicht dem eigenen Benutzer"
        )));
    }
    verbindung_aus(handle, false, None).map_err(VerbindFehler::Io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    fn testname(was: &str) -> String {
        format!(r"\\.\pipe\visutex-mcp-test-{was}-{}", std::process::id())
    }

    #[test]
    fn sid_und_standardname() {
        let sid = eigene_sid().unwrap();
        assert!(sid.starts_with("S-1-"), "{sid}");
        let name = standard_adresse(Path::new(".")).unwrap();
        assert!(super::super::adresse_erlaubt(&name), "{name}");
        assert!(!name.contains(&sid));
    }

    #[test]
    fn zweiter_server_scheitert_und_daten_fliessen_in_beide_richtungen() {
        let adresse = testname("zwei");
        let server = Arc::new(Server::binden(&adresse).unwrap());
        assert!(matches!(Server::binden(&adresse), Err(BindFehler::Belegt)));
        let s = Arc::clone(&server);
        let annehmer = std::thread::spawn(move || {
            let mut verbindung = s.annehmen().unwrap().unwrap();
            // gleichzeitig lesen und schreiben (zwei Threads, ein Handle)
            let mut lesen = BufReader::new(verbindung.lesen);
            let schreiber = std::thread::spawn(move || {
                verbindung.schreiben.write_all(b"vom Dienst\n").unwrap();
                verbindung.schreiben
            });
            let mut zeile = String::new();
            lesen.read_line(&mut zeile).unwrap();
            let _ = schreiber.join().unwrap();
            zeile
        });
        let client = verbinden(&adresse, Duration::from_secs(3)).unwrap();
        let mut lesen = BufReader::new(client.lesen);
        let mut schreiben = client.schreiben;
        let mut zeile = String::new();
        lesen.read_line(&mut zeile).unwrap();
        assert_eq!(zeile, "vom Dienst\n");
        schreiben.write_all(b"von der Bruecke\n").unwrap();
        assert_eq!(annehmer.join().unwrap(), "von der Bruecke\n");
        // auch während einer Verbindung bleibt der Name belegt
        assert!(matches!(Server::binden(&adresse), Err(BindFehler::Belegt)));
        server.stopper().trennen();
    }

    #[test]
    fn ohne_server_nicht_da_und_stopper_beendet_annehmen() {
        let adresse = testname("leer");
        assert!(matches!(
            verbinden(&adresse, Duration::from_secs(3)),
            Err(VerbindFehler::NichtDa)
        ));
        let server = Arc::new(Server::binden(&adresse).unwrap());
        let s = Arc::clone(&server);
        let annehmer = std::thread::spawn(move || s.annehmen().unwrap().is_none());
        std::thread::sleep(std::time::Duration::from_millis(50));
        server.stopper().trennen();
        assert!(annehmer.join().unwrap());
    }

    #[test]
    fn trenner_weckt_blockiertes_lesen() {
        let adresse = testname("trennen");
        let server = Arc::new(Server::binden(&adresse).unwrap());
        let s = Arc::clone(&server);
        let annehmer = std::thread::spawn(move || {
            let verbindung = s.annehmen().unwrap().unwrap();
            let trenner = verbindung.trenner.clone();
            let mut lesen = verbindung.lesen;
            let leser = std::thread::spawn(move || {
                let mut puffer = [0_u8; 16];
                lesen.read(&mut puffer).unwrap()
            });
            std::thread::sleep(std::time::Duration::from_millis(100));
            trenner.trennen();
            leser.join().unwrap()
        });
        let client = verbinden(&adresse, Duration::from_secs(3)).unwrap();
        assert_eq!(annehmer.join().unwrap(), 0);
        // Gegenseite sieht das Ende
        let mut lesen = client.lesen;
        let mut puffer = [0_u8; 4];
        assert_eq!(lesen.read(&mut puffer).unwrap(), 0);
        server.stopper().trennen();
    }

    #[test]
    fn eigene_pipe_wird_als_eigen_erkannt_und_name_bleibt_belegt() {
        let adresse = testname("eigen");
        let server = Arc::new(Server::binden(&adresse).unwrap());
        assert_eq!(besitz_pruefen(&breit(&adresse)), Besitz::Eigen);
        // Client verbindet und verschwindet sofort – die Instanz wird wiederverwendet (N2)
        let s = Arc::clone(&server);
        let annehmer = std::thread::spawn(move || s.annehmen().unwrap().map(|_| ()));
        drop(verbinden(&adresse, Duration::from_secs(3)).unwrap());
        drop(verbinden(&adresse, Duration::from_secs(3)).unwrap());
        assert!(annehmer.join().unwrap().is_some());
        assert!(matches!(Server::binden(&adresse), Err(BindFehler::Belegt)));
        assert!(server.lebende.load(Ordering::SeqCst) >= 1);
        server.stopper().trennen();
        let ausweich = ausweich_adresse(&adresse).unwrap();
        assert!(ausweich.starts_with(&adresse) && super::super::adresse_erlaubt(&ausweich));
    }

    #[test]
    fn pipe_gehoert_dem_eigenen_benutzer() {
        let adresse = testname("besitzer");
        let _server = Server::binden(&adresse).unwrap();
        let name = breit(&adresse);
        // SAFETY: Test – Handle wird über `Handle` geschlossen.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        };
        let handle = Handle::gueltig(handle).unwrap();
        assert_eq!(besitzer_sid(handle.0).unwrap(), eigene_sid().unwrap());
    }
}
