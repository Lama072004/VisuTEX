//! Schlanker MCP-Server (Plan B.2/B.4): nur `tools`. Unterstützt `initialize` mit
//! Versionsaushandlung, `notifications/initialized`, `ping`, `tools/list`, `tools/call` und
//! `notifications/cancelled`. Rein (ohne E/A): [`Sitzung::verarbeiten`] bekommt eine Zeile vom
//! Client und liefert, was zu tun ist ([`Ausgang`]); das Ergebnis eines Werkzeugaufrufs geht über
//! [`Sitzung::ergebnis`] zurück (abgebrochene Aufrufe werden nicht beantwortet).

use crate::werkzeuge;
use serde_json::{json, Value};
use std::collections::HashMap;
use visutex_addon::rpc::{self, codes, Incoming, RpcError};

/// Unterstützte MCP-Protokollversionen (älteste zuerst).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Protokollversion {
    V2024_11_05,
    V2025_03_26,
    V2025_06_18,
    V2025_11_25,
}

impl Protokollversion {
    /// Neueste zuerst.
    pub const ALLE: [Protokollversion; 4] = [
        Protokollversion::V2025_11_25,
        Protokollversion::V2025_06_18,
        Protokollversion::V2025_03_26,
        Protokollversion::V2024_11_05,
    ];

    pub fn text(self) -> &'static str {
        match self {
            Protokollversion::V2024_11_05 => "2024-11-05",
            Protokollversion::V2025_03_26 => "2025-03-26",
            Protokollversion::V2025_06_18 => "2025-06-18",
            Protokollversion::V2025_11_25 => "2025-11-25",
        }
    }

    pub fn aus_text(text: &str) -> Option<Self> {
        Self::ALLE
            .into_iter()
            .find(|version| version.text() == text)
    }

    /// Version, die der Server auf den Wunsch des Clients antwortet: die gewünschte, wenn
    /// unterstützt, sonst die neueste (der Client entscheidet dann, ob er trennt).
    pub fn aushandeln(gewuenscht: Option<&str>) -> Self {
        gewuenscht.and_then(Self::aus_text).unwrap_or(Self::ALLE[0])
    }

    /// `title` an Werkzeugen und `serverInfo` (ab 2025-06-18).
    pub fn hat_titel(self) -> bool {
        self >= Protokollversion::V2025_06_18
    }

    /// Werkzeug-Anmerkungen und `instructions` (ab 2025-03-26).
    pub fn hat_anmerkungen(self) -> bool {
        self >= Protokollversion::V2025_03_26
    }

    /// `structuredContent` in Werkzeugergebnissen (ab 2025-06-18).
    pub fn hat_strukturiert(self) -> bool {
        self >= Protokollversion::V2025_06_18
    }
}

/// Hinweise für das Modell (`instructions` in `initialize`).
pub const ANLEITUNG: &str = "VisuTeX ist ein LaTeX-Editor. Beginne mit visutex_get_document (format=outline): Das Dokument besteht aus nummerierten Blöcken, und jedes ändernde Werkzeug braucht die zuletzt gelesene revision. Gezielte Änderungen am besten mit visutex_edit_latex (exakter, eindeutiger Ausschnitt). Jede Änderung ist für den Nutzer ein eigener Undo-Schritt (Strg+Z). Der Nutzer muss den Zugriff in VisuTeX freigeben („Erlauben“ oder „Nur lesen“). / VisuTeX is a LaTeX editor. Start with visutex_get_document (format=outline); the document is a list of numbered blocks and every editing tool needs the latest revision. Prefer visutex_edit_latex for targeted edits. Each change is one undo step for the user. The user must approve access in VisuTeX.";

/// Was nach einer Zeile vom Client zu tun ist.
#[derive(Clone, Debug, PartialEq)]
pub enum Ausgang {
    /// Diese Nachricht an den Client senden.
    Senden(Value),
    /// Werkzeug aufrufen; das Ergebnis später mit [`Sitzung::ergebnis`] zurückgeben.
    Aufruf {
        schluessel: String,
        name: String,
        arguments: Value,
    },
    /// Laufenden Aufruf abbrechen (der Client hat `notifications/cancelled` gesendet).
    Abbruch { schluessel: String },
    /// Nach `initialize`: Verbindung zum Dienst aufbauen (im Hintergrund).
    Verbinden,
}

struct Laufend {
    id: Value,
    abgebrochen: bool,
}

/// Zustand einer MCP-Sitzung (eine je Brücke).
#[derive(Default)]
pub struct Sitzung {
    version: Option<Protokollversion>,
    client_name: String,
    client_version: String,
    laufend: HashMap<String, Laufend>,
}

fn fehler(id: &Value, code: i64, message: impl Into<String>) -> Ausgang {
    Ausgang::Senden(rpc::response(id, Err(RpcError::new(code, message))))
}

impl Sitzung {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ausgehandelte Version (nach `initialize`).
    pub fn version(&self) -> Option<Protokollversion> {
        self.version
    }

    /// Name und Version des Clients aus `clientInfo` (unvertraut, bereinigt).
    pub fn client(&self) -> (&str, &str) {
        (&self.client_name, &self.client_version)
    }

    /// Anzahl laufender Werkzeugaufrufe.
    pub fn laufende(&self) -> usize {
        self.laufend.len()
    }

    /// Eine Zeile vom Client verarbeiten.
    pub fn verarbeiten(&mut self, zeile: &str) -> Vec<Ausgang> {
        let value: Value = match serde_json::from_str(zeile) {
            Ok(value) => value,
            Err(_) => {
                return vec![fehler(
                    &Value::Null,
                    codes::PARSE_ERROR,
                    "Ungültiges JSON. / Parse error.",
                )]
            }
        };
        if value.is_array() {
            return vec![fehler(
                &Value::Null,
                codes::INVALID_REQUEST,
                "Batch-Anfragen werden nicht unterstützt. / Batches are not supported.",
            )];
        }
        match rpc::parse_value(value) {
            Incoming::Request { id, method, params } => self.anfrage(id, &method, &params),
            Incoming::Notification { method, params } => self.benachrichtigung(&method, &params),
            Incoming::Response { .. } => Vec::new(),
            Incoming::Invalid { reason, id } => vec![fehler(
                &id.unwrap_or(Value::Null),
                codes::INVALID_REQUEST,
                reason,
            )],
        }
    }

    fn anfrage(&mut self, id: Value, method: &str, params: &Value) -> Vec<Ausgang> {
        match method {
            "initialize" => {
                let version = Protokollversion::aushandeln(
                    params.get("protocolVersion").and_then(Value::as_str),
                );
                self.version = Some(version);
                let info = params.get("clientInfo");
                self.client_name = crate::einzeilig(
                    info.and_then(|info| info.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    60,
                );
                self.client_version = crate::einzeilig(
                    info.and_then(|info| info.get("version"))
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    30,
                );
                let mut server = json!({ "name": "visutex-mcp", "version": crate::VERSION });
                if version.hat_titel() {
                    crate::setzen(&mut server, "title", json!("VisuTeX"));
                }
                let mut result = json!({
                    "protocolVersion": version.text(),
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": server,
                });
                if version.hat_anmerkungen() {
                    crate::setzen(&mut result, "instructions", json!(ANLEITUNG));
                }
                vec![
                    Ausgang::Senden(rpc::response(&id, Ok(result))),
                    Ausgang::Verbinden,
                ]
            }
            "ping" => vec![Ausgang::Senden(rpc::response(&id, Ok(json!({}))))],
            _ if self.version.is_none() => vec![fehler(
                &id,
                codes::INVALID_REQUEST,
                "Zuerst „initialize“ senden. / Send initialize first.",
            )],
            "tools/list" => {
                let version = self.version.unwrap_or(Protokollversion::ALLE[0]);
                vec![Ausgang::Senden(rpc::response(
                    &id,
                    Ok(werkzeuge::liste(version)),
                ))]
            }
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return vec![fehler(
                        &id,
                        codes::INVALID_PARAMS,
                        "„name“ fehlt. / Missing tool name.",
                    )];
                };
                if werkzeuge::finden(name).is_none() {
                    return vec![fehler(
                        &id,
                        codes::INVALID_PARAMS,
                        format!(
                            "Unbekanntes Werkzeug „{}“. / Unknown tool.",
                            crate::einzeilig(name, 60)
                        ),
                    )];
                }
                let schluessel = rpc::id_key(&id);
                if self.laufend.contains_key(&schluessel) {
                    return vec![fehler(
                        &id,
                        codes::INVALID_REQUEST,
                        "Diese Anfrage-ID ist schon in Arbeit. / Request id already in use.",
                    )];
                }
                self.laufend.insert(
                    schluessel.clone(),
                    Laufend {
                        id,
                        abgebrochen: false,
                    },
                );
                vec![Ausgang::Aufruf {
                    schluessel,
                    name: name.to_string(),
                    arguments: params.get("arguments").cloned().unwrap_or(json!({})),
                }]
            }
            _ => vec![fehler(
                &id,
                codes::METHOD_NOT_FOUND,
                format!(
                    "Methode „{}“ wird nicht unterstützt. / Method not found.",
                    crate::einzeilig(method, 60)
                ),
            )],
        }
    }

    fn benachrichtigung(&mut self, method: &str, params: &Value) -> Vec<Ausgang> {
        if method != "notifications/cancelled" {
            return Vec::new();
        }
        let Some(request) = params.get("requestId") else {
            return Vec::new();
        };
        let schluessel = rpc::id_key(request);
        match self.laufend.get_mut(&schluessel) {
            Some(laufend) if !laufend.abgebrochen => {
                laufend.abgebrochen = true;
                vec![Ausgang::Abbruch { schluessel }]
            }
            _ => Vec::new(),
        }
    }

    /// Ergebnis eines Werkzeugaufrufs (ein `CallToolResult`). Liefert die Antwort an den Client
    /// oder `None`, wenn der Aufruf abgebrochen wurde oder unbekannt ist.
    pub fn ergebnis(&mut self, schluessel: &str, mut result: Value) -> Option<Value> {
        let laufend = self.laufend.remove(schluessel)?;
        if laufend.abgebrochen {
            return None;
        }
        let strukturiert = self.version.is_some_and(Protokollversion::hat_strukturiert);
        if !strukturiert {
            if let Some(object) = result.as_object_mut() {
                object.remove("structuredContent");
            }
        }
        Some(rpc::response(&laufend.id, Ok(result)))
    }
}

/// Ergebnis eines Werkzeugs mit Text (und strukturiertem Inhalt).
pub fn werkzeug_ergebnis(text: String, strukturiert: Option<Value>, fehler: bool) -> Value {
    let mut result = json!({
        "content": [ { "type": "text", "text": text } ],
        "isError": fehler,
    });
    if let Some(strukturiert) = strukturiert.filter(Value::is_object) {
        crate::setzen(&mut result, "structuredContent", strukturiert);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aushandeln() {
        assert_eq!(
            Protokollversion::aushandeln(Some("2025-03-26")),
            Protokollversion::V2025_03_26
        );
        assert_eq!(
            Protokollversion::aushandeln(Some("2099-01-01")),
            Protokollversion::V2025_11_25
        );
        assert_eq!(
            Protokollversion::aushandeln(None),
            Protokollversion::V2025_11_25
        );
    }

    #[test]
    fn abgebrochener_aufruf_wird_nicht_beantwortet() {
        let mut sitzung = Sitzung::new();
        sitzung.verarbeiten(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#);
        let out = sitzung.verarbeiten(r#"{"jsonrpc":"2.0","id":"a","method":"tools/call","params":{"name":"visutex_list_windows"}}"#);
        let Ausgang::Aufruf { schluessel, .. } = &out[0] else {
            panic!("{out:?}")
        };
        let cancel = sitzung.verarbeiten(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"a","reason":"x"}}"#);
        assert_eq!(
            cancel,
            vec![Ausgang::Abbruch {
                schluessel: schluessel.clone()
            }]
        );
        assert!(sitzung.ergebnis(schluessel, json!({})).is_none());
        assert_eq!(sitzung.laufende(), 0);
    }

    #[test]
    fn strukturierter_inhalt_nur_ab_2025_06_18() {
        for (version, erwartet) in [("2025-03-26", false), ("2025-06-18", true)] {
            let mut sitzung = Sitzung::new();
            sitzung.verarbeiten(&format!(r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"{version}"}}}}"#));
            sitzung.verarbeiten(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"visutex_list_windows"}}"#);
            let antwort = sitzung
                .ergebnis(
                    "2",
                    werkzeug_ergebnis("x".into(), Some(json!({"a": 1})), false),
                )
                .unwrap();
            assert_eq!(
                antwort["result"].get("structuredContent").is_some(),
                erwartet
            );
        }
    }
}
