//! Unix: Socket in einem geprüften `0700`-Ordner, Gegenseite per `SO_PEERCRED` (siehe [`super`]).
//!
//! Review R10: eine Sperrdatei (`mcp.sock.lock`, `flock`) gehört dem laufenden Dienst – eine zweite
//! Instanz erkennt „belegt“, ohne sich mit dem Socket zu verbinden (M1), veraltete Sockets werden nur
//! unter der Sperre ersetzt und beim Ende nur gelöscht, wenn sie noch dieselbe Datei sind (N15).
//! Vorhandene Ordner werden nie umgestellt, sondern bei falschen Rechten abgelehnt (N13); ein
//! fremder Eigentümer führt zu `Fremd` → Ausweichordner (M2).

use super::{ordner_pruefen, peer_erlaubt, BindFehler, Trenner, VerbindFehler, Verbindung};
use std::fs;
use std::io;
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Längster erlaubter Socket-Pfad (`sun_path` hat 108 Byte inkl. Nullbyte).
const MAX_PFAD: usize = 107;
const SOCKET: &str = "mcp.sock";

fn eigene_uid() -> u32 {
    // SAFETY: getuid ist immer erfolgreich und ohne Nebenwirkungen.
    unsafe { libc::getuid() }
}

/// `XDG_RUNTIME_DIR` nur, wenn er ein echter Ordner des Benutzers mit `0700` ist (Review R10 N14).
fn laufzeit_ordner() -> Option<PathBuf> {
    let ordner = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    if !ordner.is_absolute() {
        return None;
    }
    let daten = fs::symlink_metadata(&ordner).ok()?;
    ordner_pruefen(
        daten.file_type().is_dir(),
        daten.uid(),
        daten.mode(),
        eigene_uid(),
    )
    .ok()?;
    Some(ordner)
}

/// Kandidaten für den Socket-Ordner in Vorrang-Reihenfolge.
fn kandidaten(daten: &Path) -> Vec<PathBuf> {
    let mut liste = Vec::new();
    if let Some(laufzeit) = laufzeit_ordner() {
        liste.push(laufzeit.join("visutex"));
    }
    liste.push(daten.join("run"));
    liste.push(PathBuf::from(format!("/tmp/visutex-{}", eigene_uid())));
    liste
}

fn passt(pfad: &Path) -> Option<String> {
    let text = pfad.to_str()?.to_string();
    (text.len() <= MAX_PFAD).then_some(text)
}

pub fn standard_adresse(daten: &Path) -> io::Result<String> {
    kandidaten(daten)
        .into_iter()
        .find_map(|ordner| passt(&ordner.join(SOCKET)))
        .ok_or_else(|| io::Error::other("Kein Socket-Pfad mit höchstens 107 Zeichen gefunden."))
}

/// Ausweichadresse in einem neuen, zufällig benannten Ordner (wie `mkdtemp`), wenn ein anderer
/// Benutzer den üblichen Ordner besetzt hat (Review R10 M2).
pub fn ausweich_adresse(_adresse: &str) -> io::Result<String> {
    let zufall = crate::schluessel::hex(&crate::schluessel::zufall(4)?);
    let pfad = PathBuf::from(format!("/tmp/visutex-{}-{zufall}", eigene_uid())).join(SOCKET);
    passt(&pfad).ok_or_else(|| io::Error::other("Ausweichpfad zu lang."))
}

/// Ergebnis der Ordnerprüfung.
enum Ordner {
    Gut,
    /// Gehört jemand anderem oder ist eine Verknüpfung/kein Ordner.
    Fremd(String),
    /// Eigener Ordner mit zu offenen Rechten o. Ä.
    Unsicher(String),
}

/// Ordner prüfen; `anlegen`: fehlt er, mit `0700` anlegen (nur der letzte Teil; Elternordner wie
/// üblich). Vorhandene Ordner werden nie umgestellt.
fn ordner_sichern(ordner: &Path, anlegen: bool) -> Ordner {
    let uid = eigene_uid();
    let mut daten = fs::symlink_metadata(ordner);
    if anlegen && matches!(&daten, Err(error) if error.kind() == io::ErrorKind::NotFound) {
        if let Some(eltern) = ordner.parent() {
            if let Err(error) = fs::create_dir_all(eltern) {
                return Ordner::Unsicher(error.to_string());
            }
        }
        if let Err(error) = fs::DirBuilder::new().mode(0o700).create(ordner) {
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Ordner::Unsicher(error.to_string());
            }
        }
        daten = fs::symlink_metadata(ordner);
    }
    let daten = match daten {
        Ok(daten) => daten,
        Err(error) => return Ordner::Unsicher(error.to_string()),
    };
    if !daten.file_type().is_dir() || daten.uid() != uid {
        return Ordner::Fremd(format!(
            "{} ist kein eigener Ordner (Eigentümer uid {})",
            ordner.display(),
            daten.uid()
        ));
    }
    match ordner_pruefen(true, daten.uid(), daten.mode(), uid) {
        Ok(()) => Ordner::Gut,
        Err(text) => Ordner::Unsicher(format!("{}: {text}", ordner.display())),
    }
}

/// uid der Gegenseite eines verbundenen Sockets.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut laenge = libc::socklen_t::try_from(std::mem::size_of::<libc::ucred>())
        .map_err(|_| io::Error::other("ucred zu groß"))?;
    // SAFETY: Puffer passt zur Struktur; der Socket ist verbunden.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut laenge,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(cred.uid)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    let mut uid: libc::uid_t = libc::uid_t::MAX;
    let mut gid: libc::gid_t = libc::gid_t::MAX;
    // SAFETY: verbundener Socket, gültige Zeiger.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(uid)
}

fn verbindung_aus(stream: UnixStream) -> io::Result<Verbindung> {
    let schreiben = stream.try_clone()?;
    let trenner_stream = stream.try_clone()?;
    Ok(Verbindung {
        lesen: Box::new(stream),
        schreiben: Box::new(schreiben),
        trenner: Trenner::new(move || {
            let _ = trenner_stream.shutdown(Shutdown::Both);
        }),
    })
}

/// Exklusive Sperre (`flock`) auf `<socket>.lock`; `Ok(None)` = schon von einem anderen gesperrt.
fn sperre_nehmen(pfad: &Path) -> io::Result<Option<fs::File>> {
    let datei = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(pfad)?;
    // SAFETY: gültiger Dateideskriptor; nicht blockierend.
    if unsafe { libc::flock(datei.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(Some(datei));
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::WouldBlock {
        Ok(None)
    } else {
        Err(error)
    }
}

pub struct Server {
    adresse: String,
    pfad: PathBuf,
    listener: UnixListener,
    /// Gerät/Inode des eigenen Sockets: beim Ende nur diese Datei löschen (N15).
    kennung: (u64, u64),
    _sperre: fs::File,
    gestoppt: Arc<AtomicBool>,
}

impl Server {
    pub fn binden(adresse: &str) -> Result<Self, BindFehler> {
        if !super::adresse_erlaubt(adresse) || adresse.len() > MAX_PFAD {
            return Err(BindFehler::Unsicher(format!(
                "Adresse „{}“ ist nicht erlaubt",
                crate::einzeilig(adresse, 120)
            )));
        }
        let pfad = PathBuf::from(adresse);
        let ordner = pfad
            .parent()
            .ok_or_else(|| BindFehler::Unsicher("Socket ohne Ordner".into()))?;
        match ordner_sichern(ordner, true) {
            Ordner::Gut => {}
            Ordner::Fremd(text) => return Err(BindFehler::Fremd(text)),
            Ordner::Unsicher(text) => return Err(BindFehler::Unsicher(text)),
        }
        let mut sperrpfad = pfad.clone().into_os_string();
        sperrpfad.push(".lock");
        let sperre = match sperre_nehmen(Path::new(&sperrpfad)).map_err(BindFehler::Io)? {
            Some(sperre) => sperre,
            None => return Err(BindFehler::Belegt),
        };
        // Unter der Sperre: ein vorhandener Socket ist veraltet (oder von einer alten Version
        // ohne Sperre) – nur ersetzen, wenn wirklich niemand mehr hört.
        match fs::symlink_metadata(&pfad) {
            Ok(daten) => {
                if !daten.file_type().is_socket() {
                    return Err(BindFehler::Unsicher(format!(
                        "{} ist keine Socket-Datei",
                        pfad.display()
                    )));
                }
                match UnixStream::connect(&pfad) {
                    Ok(_) => return Err(BindFehler::Belegt),
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                        ) =>
                    {
                        fs::remove_file(&pfad).map_err(BindFehler::Io)?;
                    }
                    Err(error) => return Err(BindFehler::Io(error)),
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(BindFehler::Io(error)),
        }
        let listener = match UnixListener::bind(&pfad) {
            Ok(listener) => listener,
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
                return Err(BindFehler::Belegt)
            }
            Err(error) => return Err(BindFehler::Io(error)),
        };
        let daten = fs::symlink_metadata(&pfad).map_err(BindFehler::Io)?;
        // Ordner ist 0700; die Socket-Datei zusätzlich 0600.
        fs::set_permissions(&pfad, std::os::unix::fs::PermissionsExt::from_mode(0o600))
            .map_err(BindFehler::Io)?;
        Ok(Self {
            adresse: adresse.to_string(),
            pfad,
            listener,
            kennung: (daten.dev(), daten.ino()),
            _sperre: sperre,
            gestoppt: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn adresse(&self) -> &str {
        &self.adresse
    }

    pub fn stopper(&self) -> Trenner {
        let gestoppt = Arc::clone(&self.gestoppt);
        let pfad = self.pfad.clone();
        Trenner::new(move || {
            gestoppt.store(true, Ordering::SeqCst);
            // `accept` aufwecken
            let _ = UnixStream::connect(&pfad);
        })
    }

    pub fn annehmen(&self) -> io::Result<Option<Verbindung>> {
        let uid = eigene_uid();
        loop {
            if self.gestoppt.load(Ordering::SeqCst) {
                return Ok(None);
            }
            let (stream, _) = match self.listener.accept() {
                Ok(paar) => paar,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if self.gestoppt.load(Ordering::SeqCst) {
                return Ok(None);
            }
            match peer_uid(&stream) {
                Ok(peer) if peer_erlaubt(peer, uid) => return verbindung_aus(stream).map(Some),
                Ok(peer) => eprintln!("Verbindung von fremder uid {peer} abgelehnt."),
                Err(error) => eprintln!("SO_PEERCRED fehlgeschlagen: {error}"),
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Nur den eigenen Socket löschen (gleiches Gerät/Inode), solange die Sperre noch gilt.
        if let Ok(daten) = fs::symlink_metadata(&self.pfad) {
            if (daten.dev(), daten.ino()) == self.kennung {
                let _ = fs::remove_file(&self.pfad);
            }
        }
    }
}

pub fn verbinden(adresse: &str, _frist: Duration) -> Result<Verbindung, VerbindFehler> {
    if !super::adresse_erlaubt(adresse) {
        return Err(VerbindFehler::Fremd(format!(
            "Adresse „{}“ ist nicht erlaubt",
            crate::einzeilig(adresse, 120)
        )));
    }
    let pfad = PathBuf::from(adresse);
    if let Some(ordner) = pfad.parent() {
        match fs::symlink_metadata(ordner) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(VerbindFehler::NichtDa)
            }
            _ => match ordner_sichern(ordner, false) {
                Ordner::Gut => {}
                Ordner::Fremd(text) | Ordner::Unsicher(text) => {
                    return Err(VerbindFehler::Fremd(text))
                }
            },
        }
    }
    let stream = match UnixStream::connect(&pfad) {
        Ok(stream) => stream,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Err(VerbindFehler::NichtDa)
        }
        Err(error) => return Err(VerbindFehler::Io(error)),
    };
    let peer = peer_uid(&stream).map_err(VerbindFehler::Io)?;
    if !peer_erlaubt(peer, eigene_uid()) {
        return Err(VerbindFehler::Fremd(format!(
            "Der Dienst läuft unter uid {peer}, nicht unter der eigenen"
        )));
    }
    verbindung_aus(stream).map_err(VerbindFehler::Io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::mpsc;

    fn testordner(was: &str) -> PathBuf {
        PathBuf::from(format!("/tmp/vtx-mcp-{was}-{}", std::process::id()))
    }

    /// Führt `f` in einem eigenen Thread aus; hängt es länger als 10 s, schlägt der Test fehl statt
    /// den CI-Lauf zu blockieren (Review R10 M1).
    fn mit_frist<T: Send + 'static>(was: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
        let (sender, empfaenger) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(f());
        });
        empfaenger
            .recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| panic!("Zeitüberschreitung: {was}"))
    }

    #[test]
    fn socket_zweiter_server_veralteter_socket_und_rechte() {
        let ordner = testordner("sock");
        let _ = fs::remove_dir_all(&ordner);
        let adresse = ordner.join(SOCKET).to_string_lossy().to_string();
        let server = Arc::new(Server::binden(&adresse).unwrap());
        let modus = fs::metadata(&ordner).unwrap().permissions().mode();
        assert_eq!(modus & 0o777, 0o700);
        // Datenaustausch zuerst …
        let s = Arc::clone(&server);
        let annehmer = std::thread::spawn(move || {
            if let Ok(Some(mut v)) = s.annehmen() {
                let _ = v.schreiben.write_all(b"hallo\n");
            }
        });
        let a = adresse.clone();
        let zeile = mit_frist("Lesen vom Dienst", move || {
            let client = verbinden(&a, Duration::from_secs(3)).unwrap();
            let mut zeile = String::new();
            BufReader::new(client.lesen).read_line(&mut zeile).unwrap();
            zeile
        });
        assert_eq!(zeile, "hallo\n");
        mit_frist("Annahme-Thread", move || annehmer.join().is_ok());
        // … dann die Belegt-Prüfung: über die Sperre, ohne Verbindung zum Socket
        assert!(matches!(Server::binden(&adresse), Err(BindFehler::Belegt)));
        server.stopper().trennen();
        drop(server);
        assert!(
            !Path::new(&adresse).exists(),
            "eigener Socket wird gelöscht"
        );
        // veralteter Socket (Datei da, niemand hört) wird ersetzt
        let alt = UnixListener::bind(&adresse).unwrap();
        drop(alt);
        assert!(Path::new(&adresse).exists());
        let neu = Server::binden(&adresse).unwrap();
        drop(neu);
        let _ = fs::remove_dir_all(&ordner);
    }

    #[test]
    fn offener_eigener_ordner_wird_abgelehnt_nicht_umgestellt() {
        let ordner = testordner("offen");
        let _ = fs::remove_dir_all(&ordner);
        fs::create_dir_all(&ordner).unwrap();
        fs::set_permissions(&ordner, fs::Permissions::from_mode(0o777)).unwrap();
        let adresse = ordner.join(SOCKET).to_string_lossy().to_string();
        assert!(matches!(
            verbinden(&adresse, Duration::from_secs(1)),
            Err(VerbindFehler::Fremd(_))
        ));
        assert!(matches!(
            Server::binden(&adresse),
            Err(BindFehler::Unsicher(_))
        ));
        let modus = fs::metadata(&ordner).unwrap().permissions().mode();
        assert_eq!(modus & 0o777, 0o777, "Rechte dürfen nicht verändert werden");
        let _ = fs::remove_dir_all(&ordner);
    }

    #[test]
    fn ausweichadresse_ist_erlaubt_und_neu() {
        let a = ausweich_adresse("").unwrap();
        let b = ausweich_adresse("").unwrap();
        assert_ne!(a, b);
        assert!(super::super::adresse_erlaubt(&a));
    }
}
