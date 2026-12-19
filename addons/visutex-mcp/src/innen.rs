//! Nachrichten zwischen Brücke und Dienst über den lokalen Endpunkt (Plan B.3.2): NDJSON wie das
//! Add-on-Protokoll, aber eigene, kleine Formen (kein JSON-RPC).
//!
//! Ablauf je Verbindung:
//! ```text
//! Brücke                                         Dienst
//!   {"hello":1,"nonce":nb} ─────────────────────▶   (nichts über den Client)
//!   ◀─────── {"hello":1,"nonce":nd,"proof":Pd}    (oder {"fehler":{..}} und Ende)
//!   {"proof":Pb,"client":{..}} ─────────────────▶   (erst nach geprüftem Pd)
//!   ◀─────── {"bereit":true,"zugriff":"pending"}  (oder {"fehler":{..}} und Ende)
//!   {"id":1,"tool":"…","arguments":{..}} ───────▶
//!   {"cancel":1} ───────────────────────────────▶
//!   ◀─────── {"id":1,"result":{CallToolResult}}
//!   ◀─────── {"zugriff":"allowed"|"readonly"|"denied"}   (Freigabe geändert)
//!   ◀─────── {"fehler":{..}}                       (z. B. „getrennt“, danach Ende)
//! ```

use serde_json::{json, Value};

/// Höchstlänge einer Zeile auf dem Endpunkt (wie im Add-on-Protokoll).
pub const MAX_ZEILE: usize = 32 * 1024 * 1024;
/// Version des inneren Protokolls (`hello`).
pub const VERSION: u64 = 1;

/// Nachricht Brücke → Dienst.
#[derive(Clone, Debug, PartialEq)]
pub enum AnDienst {
    Hallo {
        nonce: String,
    },
    Beweis {
        beweis: String,
        client_name: String,
        client_version: String,
    },
    Aufruf {
        id: u64,
        tool: String,
        arguments: Value,
    },
    Abbruch(u64),
}

/// Nachricht Dienst → Brücke.
#[derive(Clone, Debug, PartialEq)]
pub enum AnBruecke {
    Hallo { nonce: String, beweis: String },
    Bereit { zugriff: String },
    Ergebnis { id: u64, result: Value },
    Zugriff(String),
    Fehler { code: String, text: String },
}

impl AnDienst {
    pub fn als_json(&self) -> Value {
        match self {
            AnDienst::Hallo { nonce } => json!({ "hello": VERSION, "nonce": nonce }),
            AnDienst::Beweis {
                beweis,
                client_name,
                client_version,
            } => json!({
                "proof": beweis,
                "client": { "name": client_name, "version": client_version },
            }),
            AnDienst::Aufruf {
                id,
                tool,
                arguments,
            } => json!({ "id": id, "tool": tool, "arguments": arguments }),
            AnDienst::Abbruch(id) => json!({ "cancel": id }),
        }
    }

    pub fn aus_zeile(zeile: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(zeile).ok()?;
        let object = value.as_object()?;
        if let Some(version) = object.get("hello") {
            if version.as_u64() != Some(VERSION) {
                return None;
            }
            return Some(AnDienst::Hallo {
                nonce: object.get("nonce")?.as_str()?.to_string(),
            });
        }
        if let Some(beweis) = object.get("proof") {
            let client = object.get("client");
            let text = |key: &str| {
                client
                    .and_then(|client| client.get(key))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            return Some(AnDienst::Beweis {
                beweis: beweis.as_str()?.to_string(),
                client_name: text("name"),
                client_version: text("version"),
            });
        }
        if let Some(id) = object.get("cancel") {
            return Some(AnDienst::Abbruch(id.as_u64()?));
        }
        let id = object.get("id")?.as_u64()?;
        let tool = object.get("tool")?.as_str()?.to_string();
        let arguments = object.get("arguments").cloned().unwrap_or(json!({}));
        Some(AnDienst::Aufruf {
            id,
            tool,
            arguments,
        })
    }
}

impl AnBruecke {
    pub fn als_json(&self) -> Value {
        match self {
            AnBruecke::Hallo { nonce, beweis } => {
                json!({ "hello": VERSION, "nonce": nonce, "proof": beweis })
            }
            AnBruecke::Bereit { zugriff } => json!({ "bereit": true, "zugriff": zugriff }),
            AnBruecke::Ergebnis { id, result } => json!({ "id": id, "result": result }),
            AnBruecke::Zugriff(zugriff) => json!({ "zugriff": zugriff }),
            AnBruecke::Fehler { code, text } => {
                json!({ "fehler": { "code": code, "text": text } })
            }
        }
    }

    pub fn aus_zeile(zeile: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(zeile).ok()?;
        let object = value.as_object()?;
        if let Some(fehler) = object.get("fehler") {
            let text = |key: &str| {
                fehler
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            return Some(AnBruecke::Fehler {
                code: text("code"),
                text: text("text"),
            });
        }
        if let Some(version) = object.get("hello") {
            if version.as_u64() != Some(VERSION) {
                return None;
            }
            return Some(AnBruecke::Hallo {
                nonce: object.get("nonce")?.as_str()?.to_string(),
                beweis: object.get("proof")?.as_str()?.to_string(),
            });
        }
        if object.get("bereit").and_then(Value::as_bool) == Some(true) {
            return Some(AnBruecke::Bereit {
                zugriff: object
                    .get("zugriff")
                    .and_then(Value::as_str)
                    .unwrap_or("pending")
                    .to_string(),
            });
        }
        if let Some(id) = object.get("id") {
            return Some(AnBruecke::Ergebnis {
                id: id.as_u64()?,
                result: object.get("result")?.clone(),
            });
        }
        object
            .get("zugriff")
            .and_then(Value::as_str)
            .map(|zugriff| AnBruecke::Zugriff(zugriff.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hin_und_zurueck_dienst(nachricht: AnDienst) {
        let zeile = serde_json::to_string(&nachricht.als_json()).unwrap();
        assert_eq!(AnDienst::aus_zeile(&zeile), Some(nachricht));
    }

    fn hin_und_zurueck_bruecke(nachricht: AnBruecke) {
        let zeile = serde_json::to_string(&nachricht.als_json()).unwrap();
        assert_eq!(AnBruecke::aus_zeile(&zeile), Some(nachricht));
    }

    #[test]
    fn alle_nachrichten_hin_und_zurueck() {
        hin_und_zurueck_dienst(AnDienst::Hallo { nonce: "ab".into() });
        hin_und_zurueck_dienst(AnDienst::Beweis {
            beweis: "cd".into(),
            client_name: "Client".into(),
            client_version: "1.0".into(),
        });
        hin_und_zurueck_dienst(AnDienst::Aufruf {
            id: 7,
            tool: "visutex_list_windows".into(),
            arguments: json!({"a": 1}),
        });
        hin_und_zurueck_dienst(AnDienst::Abbruch(7));
        hin_und_zurueck_bruecke(AnBruecke::Hallo {
            nonce: "ab".into(),
            beweis: "cd".into(),
        });
        hin_und_zurueck_bruecke(AnBruecke::Bereit {
            zugriff: "pending".into(),
        });
        hin_und_zurueck_bruecke(AnBruecke::Ergebnis {
            id: 3,
            result: json!({"content": []}),
        });
        hin_und_zurueck_bruecke(AnBruecke::Zugriff("readonly".into()));
        hin_und_zurueck_bruecke(AnBruecke::Fehler {
            code: "Getrennt".into(),
            text: "x".into(),
        });
    }

    #[test]
    fn unbekanntes_wird_abgelehnt() {
        assert_eq!(AnDienst::aus_zeile("kein json"), None);
        assert_eq!(AnDienst::aus_zeile(r#"{"hello":2,"nonce":"a"}"#), None);
        assert_eq!(AnDienst::aus_zeile(r#"{"id":-1,"tool":"x"}"#), None);
        assert_eq!(AnDienst::aus_zeile(r#"[1]"#), None);
        assert_eq!(AnBruecke::aus_zeile(r#"{"x":1}"#), None);
    }
}
