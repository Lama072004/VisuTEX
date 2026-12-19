//! Beispiel-Add-on „Rust-Hallo“: fügt das heutige Datum an der Schreibmarke ein.
//!
//! Zeigt ein Add-on mit dem Mini-SDK `visutex-addon`: ein Befehl (`datum`), `document.insertText`,
//! `ui.notify` und sauberes Beenden (`shutdown`). Das Datum wird ohne weitere Bibliotheken aus der
//! Systemzeit berechnet (UTC; für ein echtes Add-on wäre die Ortszeit besser – das ist hier absichtlich
//! einfach gehalten).

use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use visutex_addon::host::{self, Addon, Host};
use visutex_addon::rpc::{codes, RpcError};

struct Hallo;

impl Addon for Hallo {
    fn command(&self, host: &Arc<Host>, params: &Value) -> Result<Value, RpcError> {
        match params.get("command").and_then(Value::as_str) {
            Some("datum") => {
                let text = heute();
                let mut anfrage = json!({ "text": text });
                if let Some(fenster) = params.get("window").and_then(Value::as_str) {
                    anfrage["window"] = json!(fenster);
                }
                host.call("document.insertText", anfrage)?;
                host.notify_user("info", &format!("Datum eingefügt: {text}"))?;
                Ok(json!({ "inserted": text }))
            }
            _ => Err(RpcError::new(codes::NOT_FOUND, "Unbekannter Befehl.")),
        }
    }

    fn shutdown(&self, _host: &Arc<Host>) {
        // Hier würde man Dateien schließen oder Zwischenstände sichern (Frist 3 s, keine Host-API).
    }
}

/// Datum als `TT.MM.JJJJ` (UTC).
fn heute() -> String {
    let tage = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|dauer| (dauer.as_secs() / 86_400) as i64)
        .unwrap_or(0);
    let (jahr, monat, tag) = datum_aus_tagen(tage);
    format!("{tag:02}.{monat:02}.{jahr}")
}

/// Tage seit 1970-01-01 → (Jahr, Monat, Tag), Verfahren von Howard Hinnant (gregorianisch).
fn datum_aus_tagen(tage: i64) -> (i64, i64, i64) {
    let z = tage + 719_468;
    let era = z.div_euclid(146_097);
    let tag_der_era = z.rem_euclid(146_097);
    let jahr_der_era =
        (tag_der_era - tag_der_era / 1_460 + tag_der_era / 36_524 - tag_der_era / 146_096) / 365;
    let tag_im_jahr = tag_der_era - (365 * jahr_der_era + jahr_der_era / 4 - jahr_der_era / 100);
    let mp = (5 * tag_im_jahr + 2) / 153;
    let tag = tag_im_jahr - (153 * mp + 2) / 5 + 1;
    let monat = if mp < 10 { mp + 3 } else { mp - 9 };
    let jahr = jahr_der_era + era * 400 + i64::from(monat <= 2);
    (jahr, monat, tag)
}

fn main() {
    // stdout gehört dem Protokoll – Meldungen für Menschen gehen nach stderr (eprintln!).
    if let Err(fehler) = host::run(Arc::new(Hallo)) {
        eprintln!("rust-hallo: {fehler}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bekannte_tage() {
        assert_eq!(datum_aus_tagen(0), (1970, 1, 1));
        assert_eq!(datum_aus_tagen(19_782), (2024, 2, 29));
        assert_eq!(datum_aus_tagen(20_414), (2025, 11, 22));
    }
}
