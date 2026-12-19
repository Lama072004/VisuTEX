//! Schlüssel und gegenseitiger Handschlag zwischen Brücke und Dienst (Plan B.3.2, D.3 Punkt 9).
//!
//! Der Dienst erzeugt bei jedem Start 32 Zufallsbytes und legt sie zusammen mit der Adresse des
//! Endpunkts in `${dataDir}/mcp-schluessel` ab (Linux `0600`; Windows erbt die Rechte des
//! Nutzerprofils). **Abweichung vom Plan:** Der Schlüssel wird nie über den Endpunkt geschickt.
//! Stattdessen beweisen sich beide Seiten mit HMAC-SHA256 über zwei frische Zufallswerte, dass
//! sie ihn kennen:
//!
//! 1. Brücke → Dienst: nur `nonce_b` (keine Angaben über den Client)
//! 2. Dienst → Brücke: `nonce_d`, `HMAC(k, "dienst" | nonce_b | nonce_d)`
//! 3. Brücke prüft; nur dann → Dienst: `HMAC(k, "bruecke" | nonce_b | nonce_d)` und Name/Version
//!    des Clients
//! 4. Dienst prüft; sonst trennen.
//!
//! Ein Programm, das den Namen des Endpunkts vorher besetzt hat, erfährt so weder den Schlüssel
//! noch Client-Angaben oder Werkzeugaufrufe (die Brücke sendet außer `nonce_b` nichts, bevor
//! Schritt 3 gelungen ist).

use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Länge des Schlüssels und der Zufallswerte in Bytes.
pub const LAENGE: usize = 32;
/// Dateiname im Daten-Ordner des Add-ons.
pub const DATEINAME: &str = "mcp-schluessel";
/// Kennung, die in jeden Beweis eingeht (Protokollversion des Handschlags).
const KONTEXT: &str = "visutex-mcp/1";

/// Zufallsbytes vom Betriebssystem.
pub fn zufall(laenge: usize) -> io::Result<Vec<u8>> {
    let mut puffer = vec![0_u8; laenge];
    zufall_fuellen(&mut puffer)?;
    Ok(puffer)
}

#[cfg(windows)]
fn zufall_fuellen(puffer: &mut [u8]) -> io::Result<()> {
    use windows_sys::Win32::Security::Cryptography::{
        BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    };
    let laenge = u32::try_from(puffer.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "zu viele Zufallsbytes"))?;
    // SAFETY: Puffer und Länge passen zusammen; ohne Algorithmus-Handle mit SYSTEM_PREFERRED_RNG.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            puffer.as_mut_ptr(),
            laenge,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "BCryptGenRandom fehlgeschlagen (Status {status:#x})"
        )))
    }
}

#[cfg(unix)]
fn zufall_fuellen(puffer: &mut [u8]) -> io::Result<()> {
    use std::io::Read;
    fs::File::open("/dev/urandom")?.read_exact(puffer)
}

/// Bytes als Kleinbuchstaben-Hex.
pub fn hex(bytes: &[u8]) -> String {
    const ZEICHEN: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        for halb in [byte >> 4, byte & 0x0f] {
            if let Some(zeichen) = ZEICHEN.get(usize::from(halb)) {
                out.push(char::from(*zeichen));
            }
        }
    }
    out
}

/// Hex (Groß- oder Kleinbuchstaben) in Bytes; `None` bei ungültiger Eingabe.
pub fn aus_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let wert = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    text.as_bytes()
        .chunks(2)
        .map(|paar| match paar {
            [hoch, tief] => Some(wert(*hoch)? << 4 | wert(*tief)?),
            _ => None,
        })
        .collect()
}

/// HMAC-SHA256 (RFC 2104).
pub fn hmac_sha256(schluessel: &[u8], nachricht: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0_u8; BLOCK];
    if schluessel.len() > BLOCK {
        let digest = Sha256::digest(schluessel);
        for (ziel, quelle) in k.iter_mut().zip(digest.iter()) {
            *ziel = *quelle;
        }
    } else {
        for (ziel, quelle) in k.iter_mut().zip(schluessel.iter()) {
            *ziel = *quelle;
        }
    }
    let mut innen = Sha256::new();
    innen.update(k.map(|b| b ^ 0x36));
    innen.update(nachricht);
    let innen = innen.finalize();
    let mut aussen = Sha256::new();
    aussen.update(k.map(|b| b ^ 0x5c));
    aussen.update(innen);
    aussen.finalize().into()
}

/// Vergleich in konstanter Zeit (gleiche Länge vorausgesetzt; ungleiche Länge → `false`).
pub fn gleich(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter()
        .zip(b.iter())
        .fold(0_u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

/// Rolle im Handschlag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rolle {
    Dienst,
    Bruecke,
}

impl Rolle {
    fn text(self) -> &'static str {
        match self {
            Rolle::Dienst => "dienst",
            Rolle::Bruecke => "bruecke",
        }
    }
}

/// Beweis einer Rolle über beide Zufallswerte (Hex-Text, wie er über den Endpunkt geht).
pub fn beweis(schluessel: &[u8], rolle: Rolle, nonce_bruecke: &str, nonce_dienst: &str) -> String {
    let nachricht = format!("{KONTEXT}|{}|{nonce_bruecke}|{nonce_dienst}", rolle.text());
    hex(&hmac_sha256(schluessel, nachricht.as_bytes()))
}

/// Prüft einen empfangenen Beweis (konstante Zeit).
pub fn beweis_pruefen(
    schluessel: &[u8],
    rolle: Rolle,
    nonce_bruecke: &str,
    nonce_dienst: &str,
    erhalten: &str,
) -> bool {
    let erwartet = beweis(schluessel, rolle, nonce_bruecke, nonce_dienst);
    gleich(erwartet.as_bytes(), erhalten.as_bytes())
}

/// Ein Zufallswert für den Handschlag als Hex (prüft die Form der Gegenseite mit [`nonce_gueltig`]).
pub fn nonce() -> io::Result<String> {
    Ok(hex(&zufall(LAENGE)?))
}

/// Form eines empfangenen Zufallswerts: genau 64 Hex-Zeichen.
pub fn nonce_gueltig(text: &str) -> bool {
    text.len() == LAENGE * 2 && aus_hex(text).is_some()
}

/// Inhalt der Schlüsseldatei.
#[derive(Clone, PartialEq, Eq)]
pub struct Verbindungsdaten {
    pub schluessel: Vec<u8>,
    /// Adresse des Endpunkts (Pipe-Name bzw. Socket-Pfad), wie der Dienst ihn geöffnet hat.
    pub endpunkt: String,
    /// Prozess-ID des Dienstes (nur zur Anzeige/Fehlersuche).
    pub pid: u32,
}

/// Eigene `Debug`-Ausgabe ohne den Schlüssel (Review R10 N12).
impl std::fmt::Debug for Verbindungsdaten {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Verbindungsdaten")
            .field("schluessel", &"<verborgen>")
            .field("endpunkt", &self.endpunkt)
            .field("pid", &self.pid)
            .finish()
    }
}

impl Verbindungsdaten {
    pub fn pfad(daten: &Path) -> PathBuf {
        daten.join(DATEINAME)
    }

    pub fn als_json(&self) -> serde_json::Value {
        serde_json::json!({
            "version": 1,
            "schluessel": hex(&self.schluessel),
            "endpunkt": self.endpunkt,
            "pid": self.pid,
        })
    }

    pub fn aus_json(value: &serde_json::Value) -> Option<Self> {
        if value.get("version").and_then(serde_json::Value::as_u64) != Some(1) {
            return None;
        }
        let schluessel = aus_hex(value.get("schluessel")?.as_str()?)?;
        if schluessel.len() != LAENGE {
            return None;
        }
        let endpunkt = value.get("endpunkt")?.as_str()?.to_string();
        let pid = value
            .get("pid")
            .and_then(serde_json::Value::as_u64)
            .and_then(|pid| u32::try_from(pid).ok())
            .unwrap_or(0);
        Some(Self {
            schluessel,
            endpunkt,
            pid,
        })
    }

    /// Atomar schreiben (temporäre Datei + Umbenennen), unter Unix nur für den Nutzer lesbar.
    pub fn speichern(&self, daten: &Path) -> io::Result<()> {
        fs::create_dir_all(daten)?;
        let ziel = Self::pfad(daten);
        let temp = daten.join(format!(".{DATEINAME}.{}.tmp", std::process::id()));
        let text = serde_json::to_string(&self.als_json()).map_err(io::Error::other)?;
        {
            let mut datei = privat_anlegen(&temp)?;
            datei.write_all(text.as_bytes())?;
            datei.sync_all()?;
        }
        if fs::rename(&temp, &ziel).is_ok() {
            return Ok(());
        }
        // Windows: Ziel wird evtl. gerade gelesen, oder das Profil lehnt Umbenennen ab (Fehler 17,
        // bekannt aus `addons.rs::replace_dir`) → Ziel entfernen und neu versuchen, sonst direkt
        // schreiben (nicht atomar; eine halb gelesene Datei gilt bei der Brücke als „nicht bereit“).
        let _ = fs::remove_file(&ziel);
        if fs::rename(&temp, &ziel).is_ok() {
            return Ok(());
        }
        let _ = fs::remove_file(&temp);
        let mut datei = privat_anlegen(&ziel)?;
        datei.write_all(text.as_bytes())?;
        datei.sync_all()
    }

    /// Lesen; `Ok(None)`, wenn die Datei fehlt (Dienst läuft nicht).
    pub fn laden(daten: &Path) -> io::Result<Option<Self>> {
        let text = match fs::read_to_string(Self::pfad(daten)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let value: serde_json::Value = serde_json::from_str(&text)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Schlüsseldatei ungültig"))?;
        Self::aus_json(&value)
            .map(Some)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Schlüsseldatei ungültig"))
    }

    /// Datei entfernen, wenn sie noch zu diesem Dienst gehört (gleicher Schlüssel).
    pub fn entfernen(&self, daten: &Path) {
        if let Ok(Some(aktuell)) = Self::laden(daten) {
            if gleich(&aktuell.schluessel, &self.schluessel) {
                let _ = fs::remove_file(Self::pfad(daten));
            }
        }
    }
}

#[cfg(unix)]
fn privat_anlegen(pfad: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let _ = fs::remove_file(pfad);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(pfad)
}

#[cfg(windows)]
fn privat_anlegen(pfad: &Path) -> io::Result<fs::File> {
    // Rechte erbt die Datei vom Daten-Ordner im Nutzerprofil (nur der Nutzer, SYSTEM, Administratoren).
    let _ = fs::remove_file(pfad);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(pfad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_hin_und_zurueck() {
        assert_eq!(hex(&[0, 1, 0xab, 0xff]), "0001abff");
        assert_eq!(aus_hex("0001ABff"), Some(vec![0, 1, 0xab, 0xff]));
        assert_eq!(aus_hex("abc"), None);
        assert_eq!(aus_hex("zz"), None);
    }

    #[test]
    fn hmac_nach_rfc_4231() {
        // Testfall 2
        assert_eq!(
            hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // Testfall 6 (Schlüssel länger als ein Block)
        assert_eq!(
            hex(&hmac_sha256(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn handschlag_gelingt_nur_mit_gleichem_schluessel() {
        let k = zufall(LAENGE).unwrap();
        let fremd = zufall(LAENGE).unwrap();
        assert_ne!(k, fremd);
        let nb = nonce().unwrap();
        let nd = nonce().unwrap();
        assert!(nonce_gueltig(&nb));
        assert!(!nonce_gueltig("abc"));
        let d = beweis(&k, Rolle::Dienst, &nb, &nd);
        assert!(beweis_pruefen(&k, Rolle::Dienst, &nb, &nd, &d));
        // Rollen und Zufallswerte sind nicht vertauschbar
        assert!(!beweis_pruefen(&k, Rolle::Bruecke, &nb, &nd, &d));
        assert!(!beweis_pruefen(&k, Rolle::Dienst, &nd, &nb, &d));
        assert!(!beweis_pruefen(&fremd, Rolle::Dienst, &nb, &nd, &d));
        assert!(!beweis_pruefen(&k, Rolle::Dienst, &nb, &nd, ""));
    }

    #[test]
    fn schluesseldatei_speichern_laden_entfernen() {
        let ordner =
            std::env::temp_dir().join(format!("vtx-mcp-schluessel-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ordner);
        assert_eq!(Verbindungsdaten::laden(&ordner).unwrap(), None);
        let daten = Verbindungsdaten {
            schluessel: zufall(LAENGE).unwrap(),
            endpunkt: r"\\.\pipe\visutex-mcp-test".into(),
            pid: 42,
        };
        daten.speichern(&ordner).unwrap();
        daten.speichern(&ordner).unwrap(); // Überschreiben geht
        assert_eq!(
            Verbindungsdaten::laden(&ordner).unwrap(),
            Some(daten.clone())
        );
        let debug = format!("{daten:?}");
        assert!(!debug.contains(&hex(&daten.schluessel)) && debug.contains("verborgen"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(Verbindungsdaten::pfad(&ordner))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // fremder Schlüssel wird nicht entfernt
        let anderer = Verbindungsdaten {
            schluessel: zufall(LAENGE).unwrap(),
            ..daten.clone()
        };
        anderer.entfernen(&ordner);
        assert!(Verbindungsdaten::pfad(&ordner).exists());
        daten.entfernen(&ordner);
        assert!(!Verbindungsdaten::pfad(&ordner).exists());
        fs::write(Verbindungsdaten::pfad(&ordner), "{kaputt").unwrap();
        assert!(Verbindungsdaten::laden(&ordner).is_err());
        let _ = fs::remove_dir_all(&ordner);
    }
}
