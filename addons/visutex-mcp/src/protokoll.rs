//! Protokoll der Werkzeugaufrufe (Plan B.6): `${dataDir}/mcp.log`, eine Zeile je Aufruf mit Zeit,
//! Client, Werkzeug, Fenster, Ergebnis-Code und Dauer – **ohne Inhalte** (keine Argumente, keine
//! Antworten). Rollierend: ab 1 MB wird die Datei zu `mcp.log.1` (eine ältere wird ersetzt).

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Größe, ab der rolliert wird.
pub const MAX_BYTES: u64 = 1024 * 1024;
pub const DATEINAME: &str = "mcp.log";

/// Ein Eintrag (nur Kennungen, keine Inhalte).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Eintrag<'a> {
    pub client: &'a str,
    pub werkzeug: &'a str,
    pub fenster: Option<&'a str>,
    pub code: &'a str,
    pub dauer: Duration,
}

/// Zeit als `JJJJ-MM-TTThh:mm:ssZ` (UTC) ohne Abhängigkeiten.
pub fn zeit_text(zeit: SystemTime) -> String {
    let sekunden = zeit
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let tage = i64::try_from(sekunden / 86_400).unwrap_or(0);
    let rest = sekunden % 86_400;
    // Kalender aus Tagen (H. Hinnant, „civil_from_days“)
    let z = tage + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let tag = doy - (153 * mp + 2) / 5 + 1;
    let monat = if mp < 10 { mp + 3 } else { mp - 9 };
    let jahr = yoe + era * 400 + i64::from(monat <= 2);
    format!(
        "{jahr:04}-{monat:02}-{tag:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

/// Feld für die Zeile: keine Tabs/Zeilenumbrüche, gekürzt.
fn feld(text: &str) -> String {
    let text = crate::einzeilig(text, 80);
    if text.is_empty() {
        "-".into()
    } else {
        text.replace('\t', " ")
    }
}

impl Eintrag<'_> {
    /// Zeile ohne Zeilenende (Tab-getrennt).
    pub fn zeile(&self, zeit: SystemTime) -> String {
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}ms",
            zeit_text(zeit),
            feld(self.client),
            feld(self.werkzeug),
            feld(self.fenster.unwrap_or("")),
            feld(self.code),
            self.dauer.as_millis()
        )
    }
}

/// Protokolldatei (thread-sicher).
pub struct Protokoll {
    pfad: Option<PathBuf>,
    sperre: Mutex<()>,
}

impl Protokoll {
    pub fn new(daten: &Path) -> Self {
        Self {
            pfad: Some(daten.join(DATEINAME)),
            sperre: Mutex::new(()),
        }
    }

    /// Protokoll, das nichts schreibt (ohne Daten-Ordner).
    pub fn aus() -> Self {
        Self {
            pfad: None,
            sperre: Mutex::new(()),
        }
    }

    /// Eintrag anhängen; Fehler werden zurückgegeben, der Aufrufer darf sie ignorieren.
    pub fn schreiben(&self, eintrag: &Eintrag<'_>) -> io::Result<String> {
        let zeile = eintrag.zeile(SystemTime::now());
        let Some(pfad) = &self.pfad else {
            return Ok(zeile);
        };
        let _sperre = self
            .sperre
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if fs::metadata(pfad).map(|m| m.len()).unwrap_or(0) >= MAX_BYTES {
            let alt = pfad.with_extension("log.1");
            let _ = fs::remove_file(&alt);
            if fs::rename(pfad, &alt).is_err() {
                // Profil lehnt Umbenennen ab → neu beginnen statt endlos zu wachsen
                let _ = fs::remove_file(pfad);
            }
        }
        if let Some(ordner) = pfad.parent() {
            fs::create_dir_all(ordner)?;
        }
        let mut datei = OpenOptions::new().create(true).append(true).open(pfad)?;
        datei.write_all(format!("{zeile}\n").as_bytes())?;
        Ok(zeile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeit_als_text() {
        assert_eq!(zeit_text(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        assert_eq!(
            zeit_text(UNIX_EPOCH + Duration::from_secs(1_795_000_000)),
            "2026-11-18T11:06:40Z"
        );
        assert_eq!(
            zeit_text(UNIX_EPOCH + Duration::from_secs(951_782_400)),
            "2000-02-29T00:00:00Z"
        );
    }

    #[test]
    fn zeile_ohne_inhalte_und_steuerzeichen() {
        let eintrag = Eintrag {
            client: "Böser\tClient\nmit Zeilen",
            werkzeug: "visutex_edit_latex",
            fenster: None,
            code: "ok",
            dauer: Duration::from_millis(12),
        };
        let zeile = eintrag.zeile(UNIX_EPOCH);
        assert_eq!(
            zeile,
            "1970-01-01T00:00:00Z\tBöser Client mit Zeilen\tvisutex_edit_latex\t-\tok\t12ms"
        );
        assert_eq!(zeile.matches('\t').count(), 5);
    }

    #[test]
    fn rolliert_ab_einem_megabyte() {
        let ordner = std::env::temp_dir().join(format!("vtx-mcp-log-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ordner);
        fs::create_dir_all(&ordner).unwrap();
        fs::write(ordner.join(DATEINAME), vec![b'x'; MAX_BYTES as usize]).unwrap();
        let protokoll = Protokoll::new(&ordner);
        let eintrag = Eintrag {
            client: "c",
            werkzeug: "w",
            fenster: Some("main"),
            code: "ok",
            dauer: Duration::ZERO,
        };
        protokoll.schreiben(&eintrag).unwrap();
        assert!(ordner.join("mcp.log.1").exists());
        let neu = fs::read_to_string(ordner.join(DATEINAME)).unwrap();
        assert_eq!(neu.lines().count(), 1);
        assert!(neu.contains("\tmain\t"));
        let _ = fs::remove_dir_all(&ordner);
    }
}
