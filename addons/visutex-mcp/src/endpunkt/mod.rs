//! Lokaler Endpunkt zwischen Brücke und Dienst – **nur für den eigenen Benutzer** (Plan B.3.2).
//!
//! - Windows: Named Pipe `\\.\pipe\visutex-mcp-<Hash der Benutzer-SID>`, erzeugt mit
//!   `FILE_FLAG_FIRST_PIPE_INSTANCE` (niemand kann den Namen vorher besetzen und mithören),
//!   `PIPE_REJECT_REMOTE_CLIENTS` und einer expliziten DACL (Vollzugriff nur für die eigene SID,
//!   Besitzer = eigene SID). Die Brücke prüft nach dem Verbinden, dass die Pipe der eigenen SID
//!   gehört, und verbindet mit `SECURITY_IDENTIFICATION` (der Dienst kann sich nicht als Brücke
//!   ausgeben). E/A überlappend, weil synchrone Pipe-E/A je Handle serialisiert wird (gleichzeitiges
//!   Lesen und Schreiben aus zwei Threads würde sonst verklemmen).
//! - Unix: Socket `mcp.sock` in einem Ordner mit `0700`, dessen Eigentümer geprüft wird
//!   (`$XDG_RUNTIME_DIR/visutex`, sonst `${dataDir}/run`, bei zu langem Pfad `/tmp/visutex-<uid>`);
//!   beide Seiten prüfen die Gegenseite mit `SO_PEERCRED` (uid = eigene). Ein unsicherer Ordner
//!   führt zum Abbruch, nie zu einer unsicheren Rückfallebene.
//!
//! Zusätzlich beweisen sich beide Seiten mit dem Schlüssel ([`crate::schluessel`]).

use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use unix as plattform;
#[cfg(windows)]
use windows as plattform;

/// Umgebungsvariable für eine abweichende Adresse (nur Tests/Entwicklung; wird geprüft).
pub const UMGEBUNG: &str = "VISUTEX_MCP_ENDPUNKT";

/// Trennt eine Verbindung von außen (weckt blockierte Lese-/Schreibvorgänge auf).
#[derive(Clone)]
pub struct Trenner(Arc<dyn Fn() + Send + Sync>);

impl Trenner {
    pub fn new(f: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(f))
    }

    pub fn trennen(&self) {
        (self.0)();
    }
}

/// Eine aufgebaute Verbindung (Lese- und Schreibhälfte getrennt nutzbar, auch aus zwei Threads).
pub struct Verbindung {
    pub lesen: Box<dyn Read + Send>,
    pub schreiben: Box<dyn Write + Send>,
    pub trenner: Trenner,
}

/// Fehler beim Öffnen des Endpunkts (Dienst).
#[derive(Debug)]
pub enum BindFehler {
    /// Ein anderer Dienst (andere VisuTeX-Instanz) hat den Endpunkt schon.
    Belegt,
    /// Ein **anderer Benutzer** hat den Namen bzw. Ordner vorher besetzt (Review R10 M2).
    Fremd(String),
    /// Ort ist nicht sicher anlegbar (falsche Rechte, Verknüpfung, unzulässige Adresse …).
    Unsicher(String),
    Io(io::Error),
}

/// Fehler beim Verbinden (Brücke).
#[derive(Debug)]
pub enum VerbindFehler {
    /// Niemand hört (VisuTeX läuft nicht oder das Add-on ist aus).
    NichtDa,
    /// Der Endpunkt gehört nicht dem eigenen Benutzer – es wird nichts gesendet.
    Fremd(String),
    Io(io::Error),
}

impl std::fmt::Display for BindFehler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindFehler::Belegt => write!(f, "Endpunkt ist bereits belegt"),
            BindFehler::Fremd(text) => {
                write!(f, "Endpunkt von einem anderen Benutzer belegt: {text}")
            }
            BindFehler::Unsicher(text) => write!(f, "Endpunkt unsicher: {text}"),
            BindFehler::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::fmt::Display for VerbindFehler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VerbindFehler::NichtDa => write!(f, "kein Dienst erreichbar"),
            VerbindFehler::Fremd(text) => write!(f, "fremder Endpunkt: {text}"),
            VerbindFehler::Io(error) => write!(f, "{error}"),
        }
    }
}

/// Wartender Endpunkt des Dienstes.
pub struct Server {
    inner: plattform::Server,
}

impl Server {
    /// Endpunkt unter `adresse` öffnen.
    pub fn binden(adresse: &str) -> Result<Self, BindFehler> {
        plattform::Server::binden(adresse).map(|inner| Self { inner })
    }

    /// Wie [`Server::binden`]; hat ein **anderer Benutzer** die Adresse besetzt, wird auf eine
    /// zufällige Ausweichadresse gewichen (sie steht ohnehin in der Schlüsseldatei; Review R10 M2).
    /// Eine eigene andere Instanz bleibt `Belegt` (Plan B.3.4).
    pub fn binden_mit_ausweich(adresse: &str) -> Result<Self, BindFehler> {
        let mut fehler = match Self::binden(adresse) {
            Err(BindFehler::Fremd(text)) => BindFehler::Fremd(text),
            andere => return andere,
        };
        for _ in 0..5 {
            let ausweich = plattform::ausweich_adresse(adresse).map_err(BindFehler::Io)?;
            match Self::binden(&ausweich) {
                Ok(server) => return Ok(server),
                Err(neu @ (BindFehler::Fremd(_) | BindFehler::Belegt)) => fehler = neu,
                Err(andere) => return Err(andere),
            }
        }
        Err(fehler)
    }

    /// Nächste Verbindung annehmen; `Ok(None)` nach [`Server::stopper`].
    pub fn annehmen(&self) -> io::Result<Option<Verbindung>> {
        self.inner.annehmen()
    }

    /// Beendet ein laufendes [`Server::annehmen`] (aus einem anderen Thread).
    pub fn stopper(&self) -> Trenner {
        self.inner.stopper()
    }

    pub fn adresse(&self) -> &str {
        self.inner.adresse()
    }
}

/// Mit dem Dienst verbinden; `frist` begrenzt das Warten auf eine freie Instanz (Review R10 N20).
pub fn verbinden(adresse: &str, frist: std::time::Duration) -> Result<Verbindung, VerbindFehler> {
    plattform::verbinden(adresse, frist)
}

/// Standard-Adresse für diesen Benutzer (Windows: aus der SID; Unix: Socket-Pfad, siehe oben).
/// Eine gültige [`UMGEBUNG`]-Angabe hat Vorrang – **nur in Debug-Builds** (Tests, Entwicklung;
/// Review R10 N13), ausgelieferte Programme ignorieren sie.
pub fn standard_adresse(daten: &Path) -> io::Result<String> {
    if let (true, Ok(wert)) = (cfg!(debug_assertions), std::env::var(UMGEBUNG)) {
        if adresse_erlaubt(&wert) {
            return Ok(wert);
        }
    }
    plattform::standard_adresse(daten)
}

/// Erlaubte Form einer Adresse aus der Umgebung oder der Schlüsseldatei: Windows nur Pipes mit
/// dem Präfix `\\.\pipe\visutex-mcp-`, Unix nur absolute Pfade auf `.sock` (die Ordnerprüfung
/// greift trotzdem).
pub fn adresse_erlaubt(adresse: &str) -> bool {
    if adresse.len() > 200 || adresse.contains('\0') {
        return false;
    }
    if cfg!(windows) {
        adresse
            .strip_prefix(r"\\.\pipe\visutex-mcp-")
            .is_some_and(|rest| {
                !rest.is_empty()
                    && rest
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            })
    } else {
        adresse.starts_with('/') && adresse.ends_with(".sock") && !adresse.contains("/../")
    }
}

/// Prüfung eines Socket-Ordners (rein, auf allen Plattformen testbar): muss ein echter Ordner sein
/// (keine Verknüpfung), dem eigenen Benutzer gehören und für Gruppe/Andere gesperrt sein.
pub fn ordner_pruefen(
    ist_ordner: bool,
    eigentuemer: u32,
    modus: u32,
    uid: u32,
) -> Result<(), String> {
    if !ist_ordner {
        return Err("ist kein Ordner (oder eine Verknüpfung)".into());
    }
    if eigentuemer != uid {
        return Err(format!(
            "gehört einem anderen Benutzer (uid {eigentuemer} statt {uid})"
        ));
    }
    if modus & 0o077 != 0 {
        return Err(format!(
            "ist für andere Benutzer zugänglich (Rechte {:o})",
            modus & 0o777
        ));
    }
    Ok(())
}

/// Darf die Gegenseite mit dieser uid sprechen? (SO_PEERCRED)
pub fn peer_erlaubt(peer_uid: u32, eigene_uid: u32) -> bool {
    peer_uid == eigene_uid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordnerpruefung() {
        assert!(ordner_pruefen(true, 1000, 0o40700, 1000).is_ok());
        assert!(ordner_pruefen(false, 1000, 0o700, 1000).is_err());
        assert!(ordner_pruefen(true, 0, 0o700, 1000)
            .unwrap_err()
            .contains("anderen Benutzer"));
        assert!(ordner_pruefen(true, 1000, 0o750, 1000).is_err());
        assert!(ordner_pruefen(true, 1000, 0o701, 1000).is_err());
    }

    #[test]
    fn fremde_uid_wird_abgelehnt() {
        assert!(peer_erlaubt(1000, 1000));
        assert!(!peer_erlaubt(0, 1000));
        assert!(!peer_erlaubt(1001, 1000));
    }

    #[test]
    fn adressen_aus_der_umgebung() {
        if cfg!(windows) {
            assert!(adresse_erlaubt(r"\\.\pipe\visutex-mcp-test-1"));
            assert!(!adresse_erlaubt(r"\\.\pipe\anderes"));
            assert!(!adresse_erlaubt(r"\\server\pipe\visutex-mcp-x"));
            assert!(!adresse_erlaubt(r"\\.\pipe\visutex-mcp-a\b"));
            assert!(!adresse_erlaubt(r"\\.\pipe\visutex-mcp-"));
        } else {
            assert!(adresse_erlaubt("/run/user/1000/visutex/mcp.sock"));
            assert!(!adresse_erlaubt("relativ/mcp.sock"));
            assert!(!adresse_erlaubt("/tmp/x/../y.sock"));
            assert!(!adresse_erlaubt("/tmp/datei"));
        }
    }
}
