//! JSON-RPC 2.0: Nachrichten bauen und erkennen, Fehler mit den Codes der Host-API v1.

use serde_json::{json, Map, Value};
use std::fmt;

/// Fehlercodes der Host-API v1 (eingefroren; Programme werten nur Code und `data` aus).
pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
    pub const CANCELLED: i64 = -32800;
    pub const NOT_INITIALIZED: i64 = -32002;
    pub const NO_DOCUMENT_WINDOW: i64 = -32010;
    pub const WINDOW_CLOSED: i64 = -32011;
    pub const REVISION_CONFLICT: i64 = -32012;
    pub const WRONG_MODE: i64 = -32013;
    pub const NOT_FOUND: i64 = -32014;
    pub const AMBIGUOUS: i64 = -32015;
    pub const SPANS_BLOCKS: i64 = -32016;
    pub const PATH_NOT_ALLOWED: i64 = -32017;
    pub const FILE_IS_OPEN_DOCUMENT: i64 = -32018;
    pub const TOO_LARGE: i64 = -32019;
    pub const BUSY: i64 = -32020;
    pub const TIMEOUT: i64 = -32021;
    pub const USER_DECLINED: i64 = -32022;
    pub const UNSUPPORTED: i64 = -32023;
    pub const IMPORT_FAILED: i64 = -32024;

    /// Bezeichner eines Codes (wie in der Protokoll-Doku); unbekannt → `"Unknown"`.
    pub fn name(code: i64) -> &'static str {
        match code {
            PARSE_ERROR => "ParseError",
            INVALID_REQUEST => "InvalidRequest",
            METHOD_NOT_FOUND => "MethodNotFound",
            INVALID_PARAMS => "InvalidParams",
            INTERNAL_ERROR => "InternalError",
            CANCELLED => "Cancelled",
            NOT_INITIALIZED => "NotInitialized",
            NO_DOCUMENT_WINDOW => "NoDocumentWindow",
            WINDOW_CLOSED => "WindowClosed",
            REVISION_CONFLICT => "RevisionConflict",
            WRONG_MODE => "WrongMode",
            NOT_FOUND => "NotFound",
            AMBIGUOUS => "Ambiguous",
            SPANS_BLOCKS => "SpansBlocks",
            PATH_NOT_ALLOWED => "PathNotAllowed",
            FILE_IS_OPEN_DOCUMENT => "FileIsOpenDocument",
            TOO_LARGE => "TooLarge",
            BUSY => "Busy",
            TIMEOUT => "Timeout",
            USER_DECLINED => "UserDeclined",
            UNSUPPORTED => "Unsupported",
            IMPORT_FAILED => "ImportFailed",
            _ => "Unknown",
        }
    }
}

/// Fehlerobjekt einer Antwort.
#[derive(Clone, Debug, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    /// Bezeichner des Codes (z. B. `RevisionConflict`).
    pub fn name(&self) -> &'static str {
        codes::name(self.code)
    }

    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        object.insert("code".into(), json!(self.code));
        object.insert("message".into(), json!(self.message));
        if let Some(data) = &self.data {
            object.insert("data".into(), data.clone());
        }
        Value::Object(object)
    }

    /// Aus dem `error`-Feld einer Antwort (fehlerhafte Formen werden zu `InternalError`).
    pub fn from_json(value: &Value) -> Self {
        let code = value
            .get("code")
            .and_then(Value::as_i64)
            .unwrap_or(codes::INTERNAL_ERROR);
        let message = value
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Unbekannter Fehler")
            .to_string();
        Self {
            code,
            message,
            data: value.get("data").cloned(),
        }
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}): {}", self.name(), self.code, self.message)
    }
}

impl std::error::Error for RpcError {}

/// Eine eingelesene Nachricht.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: Value,
        outcome: Result<Value, RpcError>,
    },
    /// Keine gültige JSON-RPC-Nachricht; Text für das Protokoll und – falls erkennbar – die ID.
    Invalid {
        reason: String,
        id: Option<Value>,
    },
}

fn valid_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

/// Erkennt eine Zeile als Anfrage, Benachrichtigung oder Antwort.
pub fn parse(line: &str) -> Incoming {
    let value: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(error) => {
            return Incoming::Invalid {
                reason: format!("kein JSON: {error}"),
                id: None,
            }
        }
    };
    parse_value(value)
}

/// Wie [`parse`], aber für bereits gelesenes JSON.
pub fn parse_value(value: Value) -> Incoming {
    let Value::Object(mut object) = value else {
        return Incoming::Invalid {
            reason: "Nachricht ist kein JSON-Objekt (Batches werden nicht unterstützt)".into(),
            id: None,
        };
    };
    let id = object.remove("id").filter(|id| !id.is_null());
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Incoming::Invalid {
            reason: "„jsonrpc“ muss \"2.0\" sein".into(),
            id,
        };
    }
    if let Some(method) = object.get("method").and_then(Value::as_str) {
        let method = method.to_string();
        let params = match object.remove("params") {
            None | Some(Value::Null) => json!({}),
            Some(params) => params,
        };
        return match id {
            Some(id) if valid_id(&id) => Incoming::Request { id, method, params },
            Some(id) => Incoming::Invalid {
                reason: "ungültige ID".into(),
                id: Some(id),
            },
            None => Incoming::Notification { method, params },
        };
    }
    let Some(id) = id else {
        return Incoming::Invalid {
            reason: "Antwort ohne ID".into(),
            id: None,
        };
    };
    if let Some(error) = object.get("error") {
        return Incoming::Response {
            id,
            outcome: Err(RpcError::from_json(error)),
        };
    }
    match object.remove("result") {
        Some(result) => Incoming::Response {
            id,
            outcome: Ok(result),
        },
        None => Incoming::Invalid {
            reason: "Antwort ohne „result“ und ohne „error“".into(),
            id: Some(id),
        },
    }
}

pub fn request(id: &Value, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

pub fn notification(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

pub fn response(id: &Value, outcome: Result<Value, RpcError>) -> Value {
    match outcome {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error.to_json() }),
    }
}

/// Schlüssel einer ID für Zuordnungstabellen (`1` und `"1"` bleiben verschieden).
pub fn id_key(id: &Value) -> String {
    id.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erkennt_alle_nachrichtenarten() {
        assert!(matches!(
            parse(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#),
            Incoming::Request { method, params, .. } if method == "ping" && params == json!({})
        ));
        assert!(matches!(
            parse(r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#),
            Incoming::Notification { .. }
        ));
        assert!(matches!(
            parse(r#"{"jsonrpc":"2.0","id":"a","result":{"x":1}}"#),
            Incoming::Response { outcome: Ok(_), .. }
        ));
        match parse(
            r#"{"jsonrpc":"2.0","id":3,"error":{"code":-32012,"message":"x","data":{"revision":9}}}"#,
        ) {
            Incoming::Response {
                outcome: Err(error),
                ..
            } => {
                assert_eq!(error.name(), "RevisionConflict");
                assert_eq!(error.data, Some(json!({"revision": 9})));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(parse("[1,2]"), Incoming::Invalid { .. }));
        assert!(matches!(parse("Hallo"), Incoming::Invalid { .. }));
        assert!(matches!(
            parse(r#"{"jsonrpc":"1.0","id":1,"method":"x"}"#),
            Incoming::Invalid { id: Some(_), .. }
        ));
    }

    #[test]
    fn baut_antworten() {
        assert_eq!(
            response(&json!(1), Err(RpcError::new(codes::BUSY, "x"))),
            json!({"jsonrpc":"2.0","id":1,"error":{"code":-32020,"message":"x"}})
        );
        assert_ne!(id_key(&json!(1)), id_key(&json!("1")));
    }
}
