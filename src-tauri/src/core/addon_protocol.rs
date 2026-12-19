//! Protokoll zwischen VisuTeX und Add-ons mit Code (Plan R1, A.3): JSON-RPC 2.0, eine Nachricht je
//! Zeile (NDJSON) über stdin/stdout des Add-on-Prozesses.
//!
//! Rein und ohne Tauri; alles ist panikfrei (keine `unwrap`/Indizierung auf Eingaben). Enthalten sind
//! der Zeilenrahmen ([`LineFramer`]), die Nachrichtentypen ([`Message`]), die Fehlercodes
//! ([`ErrorCode`], für v1 eingefroren) und die Methodentabelle ([`METHODS`]) mit Parameterprüfern.
//! Prozessführung, Fristen und Fenster-Brücke liegen in `addon_runtime` (AD-3/4/7).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::addon::{api_compatible, parse_api_version, API_VERSION};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// Höchstlänge einer Zeile (ohne Zeilenende): 32 MB. Darüber gilt das Add-on als „flutend“.
pub const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;
/// Nach so vielen Müllzeilen erscheint einmal der Hinweis „bitte stderr verwenden“.
pub const GARBAGE_HINT_AFTER: usize = 100;
/// Längste Methodenbezeichnung.
const MAX_METHOD_LEN: usize = 100;
/// Längste Vorschau einer Müllzeile im Protokoll.
const PREVIEW_CHARS: usize = 200;

// ------------------------------------------------------------------ Fehlercodes

/// Fehlercodes (A.3.4, eingefroren für v1; neue Codes nur additiv ab -32025).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    ParseError,
    InvalidRequest,
    MethodNotFound,
    InvalidParams,
    InternalError,
    Cancelled,
    NotInitialized,
    NoDocumentWindow,
    WindowClosed,
    RevisionConflict,
    WrongMode,
    NotFound,
    Ambiguous,
    SpansBlocks,
    PathNotAllowed,
    FileIsOpenDocument,
    TooLarge,
    Busy,
    Timeout,
    UserDeclined,
    Unsupported,
    ImportFailed,
}

impl ErrorCode {
    pub const ALL: &'static [ErrorCode] = &[
        ErrorCode::ParseError,
        ErrorCode::InvalidRequest,
        ErrorCode::MethodNotFound,
        ErrorCode::InvalidParams,
        ErrorCode::InternalError,
        ErrorCode::Cancelled,
        ErrorCode::NotInitialized,
        ErrorCode::NoDocumentWindow,
        ErrorCode::WindowClosed,
        ErrorCode::RevisionConflict,
        ErrorCode::WrongMode,
        ErrorCode::NotFound,
        ErrorCode::Ambiguous,
        ErrorCode::SpansBlocks,
        ErrorCode::PathNotAllowed,
        ErrorCode::FileIsOpenDocument,
        ErrorCode::TooLarge,
        ErrorCode::Busy,
        ErrorCode::Timeout,
        ErrorCode::UserDeclined,
        ErrorCode::Unsupported,
        ErrorCode::ImportFailed,
    ];

    pub fn code(self) -> i32 {
        match self {
            ErrorCode::ParseError => -32700,
            ErrorCode::InvalidRequest => -32600,
            ErrorCode::MethodNotFound => -32601,
            ErrorCode::InvalidParams => -32602,
            ErrorCode::InternalError => -32603,
            ErrorCode::Cancelled => -32800,
            ErrorCode::NotInitialized => -32002,
            ErrorCode::NoDocumentWindow => -32010,
            ErrorCode::WindowClosed => -32011,
            ErrorCode::RevisionConflict => -32012,
            ErrorCode::WrongMode => -32013,
            ErrorCode::NotFound => -32014,
            ErrorCode::Ambiguous => -32015,
            ErrorCode::SpansBlocks => -32016,
            ErrorCode::PathNotAllowed => -32017,
            ErrorCode::FileIsOpenDocument => -32018,
            ErrorCode::TooLarge => -32019,
            ErrorCode::Busy => -32020,
            ErrorCode::Timeout => -32021,
            ErrorCode::UserDeclined => -32022,
            ErrorCode::Unsupported => -32023,
            ErrorCode::ImportFailed => -32024,
        }
    }

    /// Englischer Bezeichner (wie in der Doku; Programme werten Code und Name aus, nie die Meldung).
    pub fn name(self) -> &'static str {
        match self {
            ErrorCode::ParseError => "ParseError",
            ErrorCode::InvalidRequest => "InvalidRequest",
            ErrorCode::MethodNotFound => "MethodNotFound",
            ErrorCode::InvalidParams => "InvalidParams",
            ErrorCode::InternalError => "InternalError",
            ErrorCode::Cancelled => "Cancelled",
            ErrorCode::NotInitialized => "NotInitialized",
            ErrorCode::NoDocumentWindow => "NoDocumentWindow",
            ErrorCode::WindowClosed => "WindowClosed",
            ErrorCode::RevisionConflict => "RevisionConflict",
            ErrorCode::WrongMode => "WrongMode",
            ErrorCode::NotFound => "NotFound",
            ErrorCode::Ambiguous => "Ambiguous",
            ErrorCode::SpansBlocks => "SpansBlocks",
            ErrorCode::PathNotAllowed => "PathNotAllowed",
            ErrorCode::FileIsOpenDocument => "FileIsOpenDocument",
            ErrorCode::TooLarge => "TooLarge",
            ErrorCode::Busy => "Busy",
            ErrorCode::Timeout => "Timeout",
            ErrorCode::UserDeclined => "UserDeclined",
            ErrorCode::Unsupported => "Unsupported",
            ErrorCode::ImportFailed => "ImportFailed",
        }
    }

    pub fn from_code(code: i64) -> Option<ErrorCode> {
        Self::ALL
            .iter()
            .copied()
            .find(|candidate| i64::from(candidate.code()) == code)
    }
}

/// Fehlerobjekt einer Antwort: `message` ist Klartext für Menschen, `data` optional strukturiert.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code: i64::from(code.code()),
            message: message.into(),
            data: None,
        }
    }

    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    /// Bekannter Code (`None` bei fremden Codes, die ein Add-on selbst vergeben hat).
    pub fn known_code(&self) -> Option<ErrorCode> {
        ErrorCode::from_code(self.code)
    }
}

// ------------------------------------------------------------------ Nachrichten

/// Anfrage-ID: Zahl oder Text (jede Seite vergibt ihre eigenen; eindeutig unter ihren offenen Anfragen).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Id {
    Num(i64),
    Str(String),
}

/// Eine Nachricht des Protokolls. `params` ist immer ein JSON-Objekt (nie eine Liste).
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Request {
        id: Id,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: Id,
        result: Value,
    },
    /// Fehlerantwort; `id` ist `None`, wenn die Anfrage nicht lesbar war (JSON-RPC: `"id": null`).
    Error {
        id: Option<Id>,
        error: RpcError,
    },
}

/// Fehler beim Lesen einer Nachricht samt der ID, auf die geantwortet werden kann.
/// Für Benachrichtigungen (ohne `id`) wird nur protokolliert, nie geantwortet.
#[derive(Clone, Debug, PartialEq)]
pub struct ProtocolError {
    pub id: Option<Id>,
    pub error: RpcError,
}

impl ProtocolError {
    fn new(id: Option<Id>, code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            id,
            error: RpcError::new(code, message),
        }
    }

    /// Die Fehlerantwort, die zurückgeschickt wird.
    pub fn to_message(&self) -> Message {
        Message::Error {
            id: self.id.clone(),
            error: self.error.clone(),
        }
    }
}

impl Message {
    pub fn request(id: Id, method: &str, params: Value) -> Message {
        Message::Request {
            id,
            method: method.to_string(),
            params: object_or_empty(params),
        }
    }

    pub fn notification(method: &str, params: Value) -> Message {
        Message::Notification {
            method: method.to_string(),
            params: object_or_empty(params),
        }
    }

    pub fn response(id: Id, result: Value) -> Message {
        Message::Response { id, result }
    }

    pub fn error(id: Option<Id>, error: RpcError) -> Message {
        Message::Error { id, error }
    }

    /// JSON-RPC-Objekt der Nachricht.
    pub fn to_value(&self) -> Value {
        match self {
            Message::Request { id, method, params } => {
                json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
            }
            Message::Notification { method, params } => {
                json!({ "jsonrpc": "2.0", "method": method, "params": params })
            }
            Message::Response { id, result } => {
                json!({ "jsonrpc": "2.0", "id": id, "result": result })
            }
            Message::Error { id, error } => {
                json!({ "jsonrpc": "2.0", "id": id, "error": error })
            }
        }
    }

    /// Eine Zeile samt `\n` (Serialisierung erzeugt nie Zeilenumbrüche im JSON; Text wird maskiert).
    pub fn to_line(&self) -> String {
        let mut line = serde_json::to_string(&self.to_value()).unwrap_or_else(|_| {
            // Nicht erreichbar (Value ist stets serialisierbar); sicherer Rückfall statt Panik.
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32603,"message":"Serialisierung fehlgeschlagen"}}"#
                .to_string()
        });
        line.push('\n');
        line
    }
}

fn object_or_empty(params: Value) -> Value {
    match params {
        Value::Object(_) => params,
        _ => Value::Object(Map::new()),
    }
}

/// ID aus einem JSON-Wert: ganze Zahl oder Text (≤ 256 Zeichen); `null`, Kommazahlen u. Ä. → `None`.
fn read_id(value: &Value) -> Option<Id> {
    match value {
        Value::Number(number) => number.as_i64().map(Id::Num),
        Value::String(text) if text.chars().count() <= 256 => Some(Id::Str(text.clone())),
        _ => None,
    }
}

/// Eine Zeile (ohne Zeilenende) als Nachricht lesen. Fehler tragen die ID, soweit lesbar.
/// Batch-Anfragen (JSON-Listen) werden nicht unterstützt (`InvalidRequest`).
pub fn parse_message(line: &str) -> Result<Message, ProtocolError> {
    let value: Value = serde_json::from_str(line.trim()).map_err(|error| {
        ProtocolError::new(
            None,
            ErrorCode::ParseError,
            format!("Kein gültiges JSON: {error}"),
        )
    })?;
    let object = match value {
        Value::Object(object) => object,
        Value::Array(_) => {
            return Err(ProtocolError::new(
                None,
                ErrorCode::InvalidRequest,
                "Batch-Anfragen (JSON-Listen) werden nicht unterstützt.",
            ))
        }
        _ => {
            return Err(ProtocolError::new(
                None,
                ErrorCode::InvalidRequest,
                "Eine Nachricht muss ein JSON-Objekt sein.",
            ))
        }
    };
    let id_value = object.get("id");
    let id = id_value.and_then(read_id);
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(ProtocolError::new(
            id,
            ErrorCode::InvalidRequest,
            "Das Feld „jsonrpc“ muss \"2.0\" sein.",
        ));
    }

    if let Some(method) = object.get("method") {
        let Some(method) = method
            .as_str()
            .filter(|name| !name.is_empty() && name.len() <= MAX_METHOD_LEN)
        else {
            return Err(ProtocolError::new(
                id,
                ErrorCode::InvalidRequest,
                "„method“ muss ein nichtleerer Text sein.",
            ));
        };
        let params = match object.get("params") {
            None | Some(Value::Null) => Value::Object(Map::new()),
            Some(params @ Value::Object(_)) => params.clone(),
            Some(_) => {
                return Err(ProtocolError::new(
                    id,
                    ErrorCode::InvalidParams,
                    "„params“ muss ein Objekt sein (keine Liste).",
                ))
            }
        };
        return match id_value {
            None => Ok(Message::Notification {
                method: method.to_string(),
                params,
            }),
            Some(_) => match id {
                Some(id) => Ok(Message::Request {
                    id,
                    method: method.to_string(),
                    params,
                }),
                None => Err(ProtocolError::new(
                    None,
                    ErrorCode::InvalidRequest,
                    "„id“ muss eine ganze Zahl oder ein Text sein.",
                )),
            },
        };
    }

    match (object.get("result"), object.get("error")) {
        (Some(_), Some(_)) => Err(ProtocolError::new(
            id,
            ErrorCode::InvalidRequest,
            "Eine Antwort enthält entweder „result“ oder „error“, nicht beides.",
        )),
        (Some(result), None) => match id {
            Some(id) => Ok(Message::Response {
                id,
                result: result.clone(),
            }),
            None => Err(ProtocolError::new(
                None,
                ErrorCode::InvalidRequest,
                "Eine Antwort braucht eine „id“ (ganze Zahl oder Text).",
            )),
        },
        (None, Some(error)) => {
            let error: RpcError = serde_json::from_value(error.clone()).map_err(|_| {
                ProtocolError::new(
                    id.clone(),
                    ErrorCode::InvalidRequest,
                    "„error“ braucht „code“ (ganze Zahl) und „message“ (Text).",
                )
            })?;
            if id_value.is_some_and(|value| !value.is_null()) && id.is_none() {
                return Err(ProtocolError::new(
                    None,
                    ErrorCode::InvalidRequest,
                    "„id“ muss eine ganze Zahl, ein Text oder null sein.",
                ));
            }
            Ok(Message::Error { id, error })
        }
        (None, None) => Err(ProtocolError::new(
            id,
            ErrorCode::InvalidRequest,
            "Weder „method“ noch „result“ noch „error“ vorhanden.",
        )),
    }
}

// ------------------------------------------------------------------ Zeilenrahmen

/// Ergebnis des Zeilenrahmens.
#[derive(Clone, Debug, PartialEq)]
pub enum Frame {
    /// Zeile, die nach JSON-Objekt/-Liste aussieht → an [`parse_message`] geben.
    Line(String),
    /// Zeile, die kein JSON-RPC sein kann (z. B. `print()` zum Debuggen), oder ungültiges UTF-8:
    /// ins Add-on-Protokoll schreiben und ignorieren. Enthält eine gekürzte Vorschau.
    Garbage(String),
    /// Zeile länger als [`MAX_LINE_BYTES`]: das Add-on gilt als „flutend“ und wird beendet. Danach
    /// liefert der Rahmen nichts mehr.
    Overflow,
}

/// Zerlegt einen Bytestrom in Zeilen (A.3.1): Trenner `\n` (ein `\r` davor wird entfernt), UTF-8 ohne BOM
/// (ein BOM am Strombeginn wird toleriert), leere Zeilen werden ignoriert, Höchstlänge
/// [`MAX_LINE_BYTES`] je Zeile. Beliebige Aufteilung der Eingabe in Stücke liefert dasselbe Ergebnis.
#[derive(Debug)]
pub struct LineFramer {
    buffer: Vec<u8>,
    first_line: bool,
    overflowed: bool,
    max_line: usize,
}

impl Default for LineFramer {
    fn default() -> Self {
        Self::new()
    }
}

impl LineFramer {
    pub fn new() -> Self {
        Self::with_limit(MAX_LINE_BYTES)
    }

    /// Mit eigener Höchstlänge (Tests).
    pub fn with_limit(max_line: usize) -> Self {
        Self {
            buffer: Vec::new(),
            first_line: true,
            overflowed: false,
            max_line,
        }
    }

    /// Nach einem `Overflow` verwirft der Rahmen alles weitere.
    pub fn is_poisoned(&self) -> bool {
        self.overflowed
    }

    /// Nimmt ein Stück Bytes entgegen und liefert die dadurch vollständig gewordenen Zeilen.
    pub fn push(&mut self, data: &[u8]) -> Vec<Frame> {
        let mut frames = Vec::new();
        if self.overflowed {
            return frames;
        }
        let mut rest = data;
        while !rest.is_empty() {
            match rest.iter().position(|byte| *byte == b'\n') {
                Some(end) => {
                    let (head, tail) = rest.split_at(end);
                    rest = tail.get(1..).unwrap_or(&[]);
                    if self.buffer.len().saturating_add(head.len())
                        > self.max_line.saturating_add(1)
                    {
                        return self.overflow(frames);
                    }
                    self.buffer.extend_from_slice(head);
                    let line = std::mem::take(&mut self.buffer);
                    if let Some(frame) = self.complete(line) {
                        let poisoned = frame == Frame::Overflow;
                        frames.push(frame);
                        if poisoned {
                            self.overflowed = true;
                            return frames;
                        }
                    }
                }
                None => {
                    // Noch kein Zeilenende: puffern (ein nachfolgendes `\r` zählt nicht zur Zeile).
                    if self.buffer.len().saturating_add(rest.len())
                        > self.max_line.saturating_add(1)
                    {
                        return self.overflow(frames);
                    }
                    self.buffer.extend_from_slice(rest);
                    rest = &[];
                }
            }
        }
        frames
    }

    /// Ende des Stroms: eine unterbrochene letzte Zeile (ohne `\n`) wird wie eine vollständige behandelt.
    pub fn finish(&mut self) -> Vec<Frame> {
        if self.overflowed {
            return Vec::new();
        }
        let line = std::mem::take(&mut self.buffer);
        self.complete(line).into_iter().collect()
    }

    fn overflow(&mut self, mut frames: Vec<Frame>) -> Vec<Frame> {
        self.overflowed = true;
        self.buffer = Vec::new();
        frames.push(Frame::Overflow);
        frames
    }

    fn complete(&mut self, mut line: Vec<u8>) -> Option<Frame> {
        if self.first_line {
            self.first_line = false;
            if line.starts_with(&[0xEF, 0xBB, 0xBF]) {
                line.drain(..3);
            }
        }
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        if line.len() > self.max_line {
            return Some(Frame::Overflow);
        }
        let Ok(text) = std::str::from_utf8(&line) else {
            return Some(Frame::Garbage(preview(&String::from_utf8_lossy(&line))));
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.starts_with('{') || trimmed.starts_with('[') {
            Some(Frame::Line(trimmed.to_string()))
        } else {
            Some(Frame::Garbage(preview(trimmed)))
        }
    }
}

fn preview(text: &str) -> String {
    let mut short: String = text.chars().take(PREVIEW_CHARS).collect();
    if text.chars().count() > PREVIEW_CHARS {
        short.push('…');
    }
    short
}

/// Zählt Müllzeilen; `note` liefert genau einmal `true`, wenn der Hinweis fällig ist (A.3.1).
#[derive(Debug, Default)]
pub struct GarbageCounter {
    count: usize,
    hinted: bool,
}

impl GarbageCounter {
    pub fn note(&mut self) -> bool {
        self.count = self.count.saturating_add(1);
        if self.count >= GARBAGE_HINT_AFTER && !self.hinted {
            self.hinted = true;
            return true;
        }
        false
    }

    pub fn count(&self) -> usize {
        self.count
    }
}

// ------------------------------------------------------------------ Parametertypen

/// Angaben zur App in `initialize`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDescription {
    pub version: String,
    pub os: String,
    pub arch: String,
    pub locale: String,
    pub theme: String,
}

/// Angaben zum Add-on in `initialize`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonDescription {
    pub id: String,
    pub version: String,
    pub addon_dir: String,
    pub data_dir: String,
}

/// Fenster wie in `window.list` (A.4.3).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowInfo {
    pub window: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_root: Option<String>,
    /// `visual` | `code`
    pub mode: String,
    pub dirty: bool,
    pub active: bool,
    pub slides_open: bool,
}

/// `initialize` (Host → Add-on).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    pub api_version: String,
    pub app: AppDescription,
    pub addon: AddonDescription,
    #[serde(default)]
    pub settings: Map<String, Value>,
    #[serde(default)]
    pub windows: Vec<WindowInfo>,
}

/// Ergebnis von `initialize`: die vom Add-on genutzte API-Version, optional dynamische Befehle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    pub api_version: String,
    #[serde(default)]
    pub ready: Option<bool>,
    #[serde(default)]
    pub commands: Vec<Value>,
}

impl InitializeResult {
    /// Prüft die vom Add-on gemeldete Version gegen die des Hosts (A.4.8). `Err` = Meldung für das Protokoll.
    pub fn negotiated_version(&self) -> Result<(u32, u32), String> {
        let version = parse_api_version(&self.api_version).ok_or_else(|| {
            format!(
                "„apiVersion“ im Ergebnis von initialize ist ungültig: „{}“",
                preview(&self.api_version)
            )
        })?;
        if api_compatible(version, API_VERSION) {
            Ok(version)
        } else {
            Err(format!(
                "Das Add-on verlangt API {}.{}, diese VisuTeX-Version bietet {}.{}.",
                version.0, version.1, API_VERSION.0, API_VERSION.1
            ))
        }
    }
}

/// `command.execute` (Host → Add-on).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandExecuteParams {
    pub command: String,
    #[serde(default)]
    pub window: Option<String>,
    #[serde(default)]
    pub args: Map<String, Value>,
}

/// `$/cancelRequest` (beide Richtungen).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CancelParams {
    pub id: Id,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

/// `$/log` (Add-on → Host).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogParams {
    pub level: LogLevel,
    pub message: String,
}

/// Ergebnis von `app.info` (A.4.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub api_version: String,
    pub os: String,
    pub arch: String,
    pub locale: String,
    pub theme: String,
}

impl AppInfo {
    /// Aus den Angaben der App; `api_version` ist immer die des Hosts.
    pub fn new(version: &str, os: &str, arch: &str, locale: &str, theme: &str) -> Self {
        Self {
            version: version.to_string(),
            api_version: format!("{}.{}", API_VERSION.0, API_VERSION.1),
            os: os.to_string(),
            arch: arch.to_string(),
            locale: locale.to_string(),
            theme: theme.to_string(),
        }
    }
}

// ------------------------------------------------------------------ Parameter der Dokument-Methoden

/// Höchstzahl der Treffer, die `document.find` liefern darf (A.4.3).
pub const MAX_FIND_RESULTS: usize = 1000;

/// Nur das Zielfenster (`document.info`, `document.save`, `selection.get`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowParams {
    pub window: Option<String>,
}

/// Format von `document.get`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GetFormat {
    #[default]
    Blocks,
    Latex,
    Text,
    Internal,
}

/// `document.get`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DocumentGetParams {
    pub window: Option<String>,
    pub format: GetFormat,
    pub from_block: Option<usize>,
    pub to_block: Option<usize>,
}

/// `document.find`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FindParams {
    pub window: Option<String>,
    pub query: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub limit: Option<usize>,
}

/// Position für Auswahl/Schreibmarke (A.4.3): visuell `{block, offset}` (UTF-16 im Klartext des
/// Blocks), Code-Ansicht `{line, column}` (1-basiert).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Position {
    Block { block: usize, offset: usize },
    Line { line: u32, column: u32 },
}

/// `selection.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionSetParams {
    #[serde(default)]
    pub window: Option<String>,
    pub from: Position,
    #[serde(default)]
    pub to: Option<Position>,
}

/// Art eines eingefügten LaTeX-Stücks (wie `insertSnippet`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InsertKind {
    #[default]
    Inline,
    Block,
    Math,
    InlineMath,
    Tikz,
}

/// `document.insertText`, `selection.replace`: genau eines von `text` und `latex`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InsertTextParams {
    pub window: Option<String>,
    pub revision: Option<u64>,
    pub text: Option<String>,
    pub latex: Option<String>,
    pub kind: InsertKind,
    /// `selection` aus `selection.get` (nur `selection.replace`): Abweichung → `RevisionConflict`.
    pub selection: Option<String>,
}

/// `document.replaceBlocks` (Blöcke `fromBlock..=toBlock`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceBlocksParams {
    #[serde(default)]
    pub window: Option<String>,
    #[serde(default)]
    pub revision: Option<u64>,
    pub from_block: usize,
    pub to_block: usize,
    pub latex: String,
}

/// Einfügestelle von `document.insertBlocks`: Index, `"end"` oder `"cursor"`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum InsertBefore {
    Index(usize),
    Place(InsertPlace),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InsertPlace {
    End,
    Cursor,
}

/// `document.insertBlocks`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsertBlocksParams {
    #[serde(default)]
    pub window: Option<String>,
    #[serde(default)]
    pub revision: Option<u64>,
    pub before: InsertBefore,
    pub latex: String,
}

/// `document.deleteBlocks`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteBlocksParams {
    #[serde(default)]
    pub window: Option<String>,
    #[serde(default)]
    pub revision: Option<u64>,
    pub from_block: usize,
    pub to_block: usize,
}

/// `document.editLatex`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditLatexParams {
    #[serde(default)]
    pub window: Option<String>,
    #[serde(default)]
    pub revision: Option<u64>,
    pub old_text: String,
    pub new_text: String,
}

/// `document.replaceText`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReplaceTextParams {
    pub window: Option<String>,
    pub revision: Option<u64>,
    pub query: String,
    pub replacement: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub all: bool,
    pub preview: Option<bool>,
}

fn check_find(params: &Value) -> Result<(), String> {
    let parsed: FindParams = serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    if parsed.query.is_empty() {
        return Err("„query“ ist leer.".into());
    }
    if parsed.limit.is_some_and(|limit| limit > MAX_FIND_RESULTS) {
        return Err(format!("„limit“ ist höchstens {MAX_FIND_RESULTS}."));
    }
    Ok(())
}

fn check_get(params: &Value) -> Result<(), String> {
    let parsed: DocumentGetParams =
        serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    if let (Some(from), Some(to)) = (parsed.from_block, parsed.to_block) {
        if from > to {
            return Err("„fromBlock“ ist größer als „toBlock“.".into());
        }
    }
    Ok(())
}

fn check_position(position: &Position) -> Result<(), String> {
    match position {
        Position::Line { line, column } if *line == 0 || *column == 0 => {
            Err("„line“ und „column“ zählen ab 1.".into())
        }
        _ => Ok(()),
    }
}

fn check_selection_set(params: &Value) -> Result<(), String> {
    let parsed: SelectionSetParams =
        serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    check_position(&parsed.from)?;
    if let Some(to) = &parsed.to {
        check_position(to)?;
        let same_kind = matches!(
            (&parsed.from, to),
            (Position::Block { .. }, Position::Block { .. })
                | (Position::Line { .. }, Position::Line { .. })
        );
        if !same_kind {
            return Err("„from“ und „to“ müssen dieselbe Art Position sein.".into());
        }
    }
    Ok(())
}

fn check_insert_text(params: &Value) -> Result<(), String> {
    let parsed: InsertTextParams =
        serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    match (&parsed.text, &parsed.latex) {
        (Some(_), None) | (None, Some(_)) => Ok(()),
        _ => Err("Genau eines von „text“ und „latex“ angeben.".into()),
    }
}

fn check_block_range(from: usize, to: usize) -> Result<(), String> {
    if from > to {
        Err("„fromBlock“ ist größer als „toBlock“.".into())
    } else {
        Ok(())
    }
}

fn check_replace_blocks(params: &Value) -> Result<(), String> {
    let parsed: ReplaceBlocksParams =
        serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    check_block_range(parsed.from_block, parsed.to_block)
}

fn check_delete_blocks(params: &Value) -> Result<(), String> {
    let parsed: DeleteBlocksParams =
        serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    check_block_range(parsed.from_block, parsed.to_block)
}

fn check_edit_latex(params: &Value) -> Result<(), String> {
    let parsed: EditLatexParams =
        serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    if parsed.old_text.is_empty() {
        return Err("„oldText“ ist leer.".into());
    }
    Ok(())
}

fn check_replace_text(params: &Value) -> Result<(), String> {
    let parsed: ReplaceTextParams =
        serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    if parsed.query.is_empty() {
        return Err("„query“ ist leer.".into());
    }
    Ok(())
}

// ------------------------------------------------------------------ Kompilieren, Projekt, Oberfläche, Einstellungen

/// Grenzen der Oberflächen-Methoden (A.4.7).
pub const MAX_NOTIFY_CHARS: usize = 500;
pub const MAX_DIALOG_TEXT_CHARS: usize = 20_000;
pub const MAX_TITLE_CHARS: usize = 120;
pub const MAX_BUTTONS: usize = 3;
pub const MAX_BUTTON_CHARS: usize = 40;
pub const MAX_INPUT_FIELDS: usize = 20;
pub const MAX_STATUS_TEXT_CHARS: usize = 40;
pub const MAX_TOOLTIP_CHARS: usize = 200;
pub const MAX_PROGRESS_TEXT_CHARS: usize = 200;
/// Höchstzahl der Dateien in `project.list` (A.4.7).
pub const MAX_LIST_FILES: usize = 5000;
/// Höchstgröße je `project.read`/`project.write` (A.4.7).
pub const MAX_PROJECT_BYTES: usize = 16 * 1024 * 1024;

/// `compile.run`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CompileRunParams {
    pub window: Option<String>,
    /// Auf das Ende warten (Vorgabe `true`); `false` = nur starten.
    pub wait: bool,
}

impl Default for CompileRunParams {
    fn default() -> Self {
        Self {
            window: None,
            wait: true,
        }
    }
}

/// Kodierung für `project.read`/`project.write`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileEncoding {
    #[default]
    Utf8,
    Base64,
}

/// `project.list`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectListParams {
    pub window: Option<String>,
    pub dir: Option<String>,
    pub glob: Option<String>,
    pub limit: Option<usize>,
}

/// `project.read`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectReadParams {
    #[serde(default)]
    pub window: Option<String>,
    pub path: String,
    #[serde(default)]
    pub encoding: FileEncoding,
    #[serde(default)]
    pub offset: Option<u64>,
    #[serde(default)]
    pub length: Option<u64>,
}

/// `project.write`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectWriteParams {
    #[serde(default)]
    pub window: Option<String>,
    pub path: String,
    pub content: String,
    #[serde(default)]
    pub encoding: FileEncoding,
    #[serde(default)]
    pub create_dirs: bool,
}

/// `project.rename`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRenameParams {
    #[serde(default)]
    pub window: Option<String>,
    pub from: String,
    pub to: String,
    /// Fehlende Ordner des Ziels anlegen (sonst `NotFound`)
    #[serde(default)]
    pub create_dirs: bool,
}

/// Stufe eines Hinweises bzw. Statuszeilen-Eintrags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiLevel {
    #[default]
    Info,
    Warning,
    Error,
}

/// `ui.notify`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiNotifyParams {
    #[serde(default)]
    pub window: Option<String>,
    #[serde(default)]
    pub level: UiLevel,
    pub text: String,
}

/// `ui.message`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiMessageParams {
    #[serde(default)]
    pub window: Option<String>,
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub buttons: Vec<String>,
    #[serde(default)]
    pub copyable: bool,
}

/// `ui.input` (Felder wie die `settings` im Manifest).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiInputParams {
    #[serde(default)]
    pub window: Option<String>,
    pub title: String,
    #[serde(default)]
    pub text: Option<String>,
    pub fields: Vec<crate::core::addon::SettingSpec>,
}

/// `ui.confirm`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiConfirmParams {
    #[serde(default)]
    pub window: Option<String>,
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub confirm: Option<String>,
    #[serde(default)]
    pub cancel: Option<String>,
}

/// `ui.statusItem`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiStatusItemParams {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub tooltip: Option<String>,
    #[serde(default)]
    pub level: UiLevel,
    #[serde(default)]
    pub command: Option<String>,
}

/// `ui.removeStatusItem`, `commands.unregister`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IdParams {
    pub id: String,
}

/// `ui.progress`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiProgressParams {
    #[serde(default)]
    pub window: Option<String>,
    pub id: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

/// `settings.get`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsGetParams {
    pub key: Option<String>,
}

/// `settings.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsSetParams {
    pub values: Map<String, Value>,
}

/// Kennung für Statuszeilen-Einträge und Fortschritt: 1–64 Zeichen `a-z A-Z 0-9 . _ -`.
pub fn is_valid_item_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn too_long(name: &str, text: &str, max: usize) -> Result<(), String> {
    if text.chars().count() > max {
        Err(format!("„{name}“ ist länger als {max} Zeichen."))
    } else {
        Ok(())
    }
}

fn not_blank(name: &str, text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        Err(format!("„{name}“ ist leer."))
    } else {
        Ok(())
    }
}

fn parsed<T: DeserializeOwned>(params: &Value) -> Result<T, String> {
    serde_json::from_value(params.clone()).map_err(|error| error.to_string())
}

fn check_project_list(params: &Value) -> Result<(), String> {
    let parsed: ProjectListParams = parsed(params)?;
    if parsed.limit.is_some_and(|limit| limit > MAX_LIST_FILES) {
        return Err(format!("„limit“ ist höchstens {MAX_LIST_FILES}."));
    }
    if let Some(glob) = &parsed.glob {
        too_long("glob", glob, 200)?;
    }
    Ok(())
}

fn check_project_read(params: &Value) -> Result<(), String> {
    let parsed: ProjectReadParams = parsed(params)?;
    not_blank("path", &parsed.path)?;
    if parsed
        .length
        .is_some_and(|length| length > MAX_PROJECT_BYTES as u64)
    {
        return Err(format!(
            "„length“ ist höchstens {} MB.",
            MAX_PROJECT_BYTES / (1024 * 1024)
        ));
    }
    Ok(())
}

fn check_project_write(params: &Value) -> Result<(), String> {
    let parsed: ProjectWriteParams = parsed(params)?;
    not_blank("path", &parsed.path)
}

fn check_project_rename(params: &Value) -> Result<(), String> {
    let parsed: ProjectRenameParams = parsed(params)?;
    not_blank("from", &parsed.from)?;
    not_blank("to", &parsed.to)
}

fn check_ui_notify(params: &Value) -> Result<(), String> {
    let parsed: UiNotifyParams = parsed(params)?;
    not_blank("text", &parsed.text)?;
    too_long("text", &parsed.text, MAX_NOTIFY_CHARS)
}

fn check_title(title: &str) -> Result<(), String> {
    not_blank("title", title)?;
    too_long("title", title, MAX_TITLE_CHARS)
}

fn check_ui_message(params: &Value) -> Result<(), String> {
    let parsed: UiMessageParams = parsed(params)?;
    check_title(&parsed.title)?;
    too_long("text", &parsed.text, MAX_DIALOG_TEXT_CHARS)?;
    if parsed.buttons.len() > MAX_BUTTONS {
        return Err(format!("Höchstens {MAX_BUTTONS} Knöpfe."));
    }
    for button in &parsed.buttons {
        not_blank("buttons", button)?;
        too_long("buttons", button, MAX_BUTTON_CHARS)?;
    }
    Ok(())
}

fn check_ui_input(params: &Value) -> Result<(), String> {
    let parsed: UiInputParams = parsed(params)?;
    check_title(&parsed.title)?;
    if let Some(text) = &parsed.text {
        too_long("text", text, MAX_DIALOG_TEXT_CHARS)?;
    }
    if parsed.fields.is_empty() || parsed.fields.len() > MAX_INPUT_FIELDS {
        return Err(format!("„fields“ braucht 1–{MAX_INPUT_FIELDS} Felder."));
    }
    let mut keys = Vec::new();
    for field in &parsed.fields {
        let mut field = field.clone();
        crate::core::addon::validate_setting(&mut field)?;
        if keys.contains(&field.key) {
            return Err(format!("Doppeltes Feld „{}“.", field.key));
        }
        keys.push(field.key);
    }
    Ok(())
}

fn check_ui_confirm(params: &Value) -> Result<(), String> {
    let parsed: UiConfirmParams = parsed(params)?;
    check_title(&parsed.title)?;
    too_long("text", &parsed.text, MAX_DIALOG_TEXT_CHARS)?;
    for label in [&parsed.confirm, &parsed.cancel].into_iter().flatten() {
        not_blank("confirm/cancel", label)?;
        too_long("confirm/cancel", label, MAX_BUTTON_CHARS)?;
    }
    Ok(())
}

fn check_item_id(id: &str) -> Result<(), String> {
    if is_valid_item_id(id) {
        Ok(())
    } else {
        Err("„id“ braucht 1–64 Zeichen aus a–z, A–Z, 0–9, „.“, „_“, „-“.".into())
    }
}

fn check_status_item(params: &Value) -> Result<(), String> {
    let parsed: UiStatusItemParams = parsed(params)?;
    check_item_id(&parsed.id)?;
    not_blank("text", &parsed.text)?;
    too_long("text", &parsed.text, MAX_STATUS_TEXT_CHARS)?;
    if let Some(tooltip) = &parsed.tooltip {
        too_long("tooltip", tooltip, MAX_TOOLTIP_CHARS)?;
    }
    if let Some(command) = &parsed.command {
        if !crate::core::addon::is_valid_id(command) {
            return Err("„command“ ist keine gültige Befehls-ID.".into());
        }
    }
    Ok(())
}

fn check_id_param(params: &Value) -> Result<(), String> {
    let parsed: IdParams = parsed(params)?;
    check_item_id(&parsed.id)
}

fn check_progress(params: &Value) -> Result<(), String> {
    let parsed: UiProgressParams = parsed(params)?;
    check_item_id(&parsed.id)?;
    if !parsed.done {
        not_blank("text", &parsed.text)?;
    }
    too_long("text", &parsed.text, MAX_PROGRESS_TEXT_CHARS)
}

fn check_command_register(params: &Value) -> Result<(), String> {
    let mut command: crate::core::addon::CommandSpec = parsed(params)?;
    crate::core::addon::normalize_command(&mut command, "", false)
}

fn check_command_unregister(params: &Value) -> Result<(), String> {
    let parsed: IdParams = parsed(params)?;
    if crate::core::addon::is_valid_id(&parsed.id) {
        Ok(())
    } else {
        Err("„id“ ist keine gültige Befehls-ID.".into())
    }
}

// ------------------------------------------------------------------ Methodentabelle

/// Wer darf die Methode senden?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    HostToAddon,
    AddonToHost,
    Both,
}

/// Anfrage (mit Antwort) oder Benachrichtigung (ohne).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MethodKind {
    Request,
    Notification,
}

/// Eintrag der Methodentabelle (A.4.1): Name, API-Minor ab dem es sie gibt, Richtung, Art, ob ein
/// Fenster gebraucht wird, ob sie das Dokument ändert, ob vorher `initialized` nötig ist, Doku und
/// Parameterprüfer (`Err` = Text für `InvalidParams`).
#[derive(Debug)]
pub struct MethodSpec {
    pub name: &'static str,
    pub minor: u32,
    pub direction: Direction,
    pub kind: MethodKind,
    pub needs_window: bool,
    pub mutates: bool,
    pub needs_init: bool,
    /// Kurzbeschreibung (Deutsch); Gleichlauf mit `docs/ADDONS-PROTOKOLL.md` (DOC-3).
    pub doc: &'static str,
    /// Gültiges Beispiel für `params` (JSON), für Tests und Doku.
    pub example: &'static str,
    pub check: fn(&Value) -> Result<(), String>,
}

fn check_any(_: &Value) -> Result<(), String> {
    Ok(())
}

fn check_typed<T: DeserializeOwned>(params: &Value) -> Result<(), String> {
    serde_json::from_value::<T>(params.clone())
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Alle Methoden von API 1.0 (bisher: Lebenszyklus, `app.info`, `window.list`).
pub const METHODS: &[MethodSpec] = &[
    MethodSpec {
        name: "initialize",
        minor: 0,
        direction: Direction::HostToAddon,
        kind: MethodKind::Request,
        needs_window: false,
        mutates: false,
        needs_init: false,
        doc: "Startet das Add-on: Host-API-Version, App, Add-on, Einstellungen und Fenster.",
        example: r#"{"apiVersion":"1.0","app":{"version":"0.2.1","os":"windows","arch":"x64","locale":"de","theme":"light"},"addon":{"id":"x","version":"1.0.0","addonDir":"/a","dataDir":"/d"},"settings":{},"windows":[]}"#,
        check: check_typed::<InitializeParams>,
    },
    MethodSpec {
        name: "initialized",
        minor: 0,
        direction: Direction::HostToAddon,
        kind: MethodKind::Notification,
        needs_window: false,
        mutates: false,
        needs_init: false,
        doc: "Die Initialisierung ist abgeschlossen; ab jetzt sind Host-API-Anfragen erlaubt.",
        example: "{}",
        check: check_any,
    },
    MethodSpec {
        name: "shutdown",
        minor: 0,
        direction: Direction::HostToAddon,
        kind: MethodKind::Request,
        needs_window: false,
        mutates: false,
        needs_init: false,
        doc: "Bittet das Add-on, sich zu beenden (Frist 3 s); Antwort `null`.",
        example: "{}",
        check: check_any,
    },
    MethodSpec {
        name: "exit",
        minor: 0,
        direction: Direction::HostToAddon,
        kind: MethodKind::Notification,
        needs_window: false,
        mutates: false,
        needs_init: false,
        doc: "Letzte Nachricht vor dem Schließen von stdin; danach wird der Prozess beendet.",
        example: "{}",
        check: check_any,
    },
    MethodSpec {
        name: "command.execute",
        minor: 0,
        direction: Direction::HostToAddon,
        kind: MethodKind::Request,
        needs_window: false,
        mutates: false,
        needs_init: false,
        doc: "Führt einen Befehl des Add-ons aus (Menüband, Befehlspalette); `window` ist das auslösende Fenster.",
        example: r#"{"command":"zaehlen","window":"main","args":{}}"#,
        check: check_typed::<CommandExecuteParams>,
    },
    MethodSpec {
        name: "$/cancelRequest",
        minor: 0,
        direction: Direction::Both,
        kind: MethodKind::Notification,
        needs_window: false,
        mutates: false,
        needs_init: false,
        doc: "Bricht eine laufende Anfrage ab; sie endet mit Fehler -32800.",
        example: r#"{"id":7}"#,
        check: check_typed::<CancelParams>,
    },
    MethodSpec {
        name: "$/log",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Notification,
        needs_window: false,
        mutates: false,
        needs_init: false,
        doc: "Schreibt eine Zeile ins Add-on-Protokoll (Stufe debug, info, warn oder error).",
        example: r#"{"level":"info","message":"bereit"}"#,
        check: check_typed::<LogParams>,
    },
    MethodSpec {
        name: "ping",
        minor: 0,
        direction: Direction::Both,
        kind: MethodKind::Request,
        needs_window: false,
        mutates: false,
        needs_init: false,
        doc: "Lebenszeichen; Ergebnis `{}`.",
        example: "{}",
        check: check_any,
    },
    MethodSpec {
        name: "app.info",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: false,
        mutates: false,
        needs_init: true,
        doc: "Version, API-Version, Betriebssystem, Architektur, Sprache und Farbschema der App.",
        example: "{}",
        check: check_any,
    },
    MethodSpec {
        name: "window.list",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: false,
        mutates: false,
        needs_init: true,
        doc: "Alle Dokumentfenster mit Titel, Pfad, Ansicht und Zustand.",
        example: "{}",
        check: check_any,
    },
    // --- Dokument (A.4.3/A.4.4, Ausführung über die Fenster-Brücke `addon_runtime::bridge`)
    MethodSpec {
        name: "document.info",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Revision, Ansicht, Pfad, Sprache, Dokumentklasse, Blockzahl, Wortzahl und Gliederung des Dokuments.",
        example: r#"{"window":"main"}"#,
        check: check_typed::<WindowParams>,
    },
    MethodSpec {
        name: "document.get",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Dokumentinhalt als Blockliste (Vorgabe), LaTeX, Klartext oder internes JSON; optional ein Blockbereich.",
        example: r#"{"format":"blocks","fromBlock":0,"toBlock":3}"#,
        check: check_get,
    },
    MethodSpec {
        name: "document.find",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Sucht wie die Suchleiste (visuell im Klartext der Blöcke, Code-Ansicht im Quelltext); höchstens 1000 Treffer.",
        example: r#"{"query":"Einleitung","caseSensitive":false,"limit":10}"#,
        check: check_find,
    },
    MethodSpec {
        name: "selection.get",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Markierung bzw. Schreibmarke: Klartext, LaTeX, Positionen und Kennung der Auswahl.",
        example: "{}",
        check: check_typed::<WindowParams>,
    },
    MethodSpec {
        name: "selection.set",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Setzt Auswahl/Schreibmarke und scrollt hin (keine Änderung, kein Undo-Schritt).",
        example: r#"{"from":{"block":2,"offset":0},"to":{"block":2,"offset":5}}"#,
        check: check_selection_set,
    },
    MethodSpec {
        name: "selection.replace",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: true,
        needs_init: true,
        doc: "Ersetzt die Markierung durch Text oder LaTeX (ein Undo-Schritt); geänderte Markierung → RevisionConflict.",
        example: r#"{"text":"neu","selection":"s-3"}"#,
        check: check_insert_text,
    },
    MethodSpec {
        name: "document.insertText",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: true,
        needs_init: true,
        doc: "Fügt Text oder LaTeX (inline, block, math, inlineMath, tikz) an der Schreibmarke ein (ein Undo-Schritt).",
        example: r#"{"latex":"\\textbf{fett}","kind":"inline"}"#,
        check: check_insert_text,
    },
    MethodSpec {
        name: "document.insertBlocks",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: true,
        needs_init: true,
        doc: "Fügt Blöcke aus LaTeX vor einem Block, am Ende oder an der Schreibmarke ein (nur visuelle Ansicht).",
        example: r#"{"before":"end","latex":"\\section{Neu}\n"}"#,
        check: check_typed::<InsertBlocksParams>,
    },
    MethodSpec {
        name: "document.replaceBlocks",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: true,
        needs_init: true,
        doc: "Ersetzt die Blöcke fromBlock bis toBlock durch den Fragment-Import des LaTeX (nur visuelle Ansicht).",
        example: r#"{"fromBlock":1,"toBlock":1,"latex":"Neuer Absatz.\n","revision":4}"#,
        check: check_replace_blocks,
    },
    MethodSpec {
        name: "document.deleteBlocks",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: true,
        needs_init: true,
        doc: "Löscht die Blöcke fromBlock bis toBlock (nur visuelle Ansicht, ein Undo-Schritt).",
        example: r#"{"fromBlock":2,"toBlock":3}"#,
        check: check_delete_blocks,
    },
    MethodSpec {
        name: "document.editLatex",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: true,
        needs_init: true,
        doc: "Ersetzt eine genau einmal vorkommende Stelle im LaTeX (beide Ansichten; visuell innerhalb eines Blocks).",
        example: r#"{"oldText":"Hallo","newText":"Guten Tag"}"#,
        check: check_edit_latex,
    },
    MethodSpec {
        name: "document.replaceText",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: true,
        needs_init: true,
        doc: "Suchen und Ersetzen wie die Suchleiste (ein Undo-Schritt); bei vielen Treffern mit Vorschau zum Bestätigen.",
        example: r#"{"query":"Fehler","replacement":"Hinweis","all":true}"#,
        check: check_replace_text,
    },
    MethodSpec {
        name: "document.save",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Speichert wie Strg+S; bei unbenanntem Dokument entscheidet der Nutzer im Dialog „Speichern unter“.",
        example: "{}",
        check: check_typed::<WindowParams>,
    },
    // --- Kompilieren (A.4.7)
    MethodSpec {
        name: "compile.run",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Kompiliert wie der Knopf (PDF-Vorschau aktualisiert sich); läuft schon eines → Busy. Kein Shell-Escape, Online-Nachladen wie vom Nutzer eingestellt.",
        example: r#"{"wait":true}"#,
        check: check_typed::<CompileRunParams>,
    },
    MethodSpec {
        name: "compile.messages",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Meldungen des letzten Kompilierlaufs (Schwere, Art, Text, Alltagstext, Datei, Zeile, Spalte).",
        example: "{}",
        check: check_typed::<WindowParams>,
    },
    // --- Projektdateien (A.4.7; Pfade relativ zum Projektordner, `core::addon_api::project_path`)
    MethodSpec {
        name: "project.root",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Projektordner des Dokuments oder null (ungespeichertes Dokument).",
        example: "{}",
        check: check_typed::<WindowParams>,
    },
    MethodSpec {
        name: "project.list",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Dateien relativ zum Projektordner (ohne versteckte, ohne Verknüpfungen nach außen); höchstens 5000.",
        example: r#"{"glob":"**/*.tex","limit":100}"#,
        check: check_project_list,
    },
    MethodSpec {
        name: "project.read",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Liest eine Projektdatei als Text (BOM, UTF-16, Windows-1252-Rückfall) oder Base64; höchstens 16 MB je Aufruf.",
        example: r#"{"path":"kapitel/einleitung.tex"}"#,
        check: check_project_read,
    },
    MethodSpec {
        name: "project.write",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: true,
        needs_init: true,
        doc: "Schreibt eine Projektdatei atomar (höchstens 16 MB); das geöffnete Hauptdokument → FileIsOpenDocument.",
        example: r#"{"path":"daten/werte.csv","content":"a;b\n1;2\n","createDirs":true}"#,
        check: check_project_write,
    },
    MethodSpec {
        name: "project.rename",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: true,
        needs_init: true,
        doc: "Benennt eine Datei im Projektordner um; das Ziel darf nicht existieren.",
        example: r#"{"from":"alt.bib","to":"neu.bib"}"#,
        check: check_project_rename,
    },
    // --- Oberfläche (A.4.7; Dialoge zeigen immer Name und Symbol des Add-ons, nur Text)
    MethodSpec {
        name: "ui.notify",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Hinweiszeile mit dem Namen des Add-ons (info, warning, error; höchstens 500 Zeichen).",
        example: r#"{"level":"info","text":"Fertig."}"#,
        check: check_ui_notify,
    },
    MethodSpec {
        name: "ui.message",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Meldungsdialog (nur Text, höchstens 3 Knöpfe, optional Kopieren); Ergebnis {button: Index oder null}.",
        example: r#"{"title":"Ergebnis","text":"123 Wörter","buttons":["OK"],"copyable":false}"#,
        check: check_ui_message,
    },
    MethodSpec {
        name: "ui.input",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Eingabedialog mit Feldern wie die Einstellungen (höchstens 20); Ergebnis {values} oder UserDeclined.",
        example: r#"{"title":"Suchen","fields":[{"key":"wort","type":"string","label":"Wort"}]}"#,
        check: check_ui_input,
    },
    MethodSpec {
        name: "ui.confirm",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Ja/Nein-Rückfrage; Ergebnis {confirmed}.",
        example: r#"{"title":"Ersetzen?","text":"Alle Stellen ersetzen?","confirm":"Ersetzen","cancel":"Abbrechen"}"#,
        check: check_ui_confirm,
    },
    MethodSpec {
        name: "ui.statusItem",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: false,
        mutates: false,
        needs_init: true,
        doc: "Eintrag in der Statuszeile (höchstens 40 Zeichen, höchstens 3 je Add-on); Klick führt optional einen Befehl aus.",
        example: r#"{"id":"verbindung","text":"MCP: verbunden","level":"info","command":"verbindungen"}"#,
        check: check_status_item,
    },
    MethodSpec {
        name: "ui.removeStatusItem",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: false,
        mutates: false,
        needs_init: true,
        doc: "Entfernt einen eigenen Eintrag der Statuszeile.",
        example: r#"{"id":"verbindung"}"#,
        check: check_id_param,
    },
    MethodSpec {
        name: "ui.progress",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: true,
        mutates: false,
        needs_init: true,
        doc: "Fortschrittstext in der Statuszeile; `done: true` entfernt ihn.",
        example: r#"{"id":"zaehlen","text":"Zähle Wörter …"}"#,
        check: check_progress,
    },
    // --- Einstellungen und Befehle des Add-ons
    MethodSpec {
        name: "settings.get",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: false,
        mutates: false,
        needs_init: true,
        doc: "Eigene Einstellungen (Vorgaben aus dem Manifest, überschrieben durch gespeicherte Werte).",
        example: r#"{"key":"grenze"}"#,
        check: check_typed::<SettingsGetParams>,
    },
    MethodSpec {
        name: "settings.set",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: false,
        mutates: false,
        needs_init: true,
        doc: "Speichert eigene Einstellungen (nur Schlüssel aus dem Manifest, Typ passend, sonst -32602).",
        example: r#"{"values":{"grenze":5}}"#,
        check: check_typed::<SettingsSetParams>,
    },
    MethodSpec {
        name: "commands.register",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: false,
        mutates: false,
        needs_init: true,
        doc: "Meldet einen Befehl zur Laufzeit an (Textsymbol; höchstens 100; verschwindet beim Prozessende).",
        example: r#"{"id":"zaehlen","title":"Wörter zählen","group":"Text","icon":"Σ","places":["ribbon","palette"],"mode":"any"}"#,
        check: check_command_register,
    },
    MethodSpec {
        name: "commands.unregister",
        minor: 0,
        direction: Direction::AddonToHost,
        kind: MethodKind::Request,
        needs_window: false,
        mutates: false,
        needs_init: true,
        doc: "Entfernt einen zur Laufzeit angemeldeten Befehl.",
        example: r#"{"id":"zaehlen"}"#,
        check: check_command_unregister,
    },
];

/// Methoden, die über die Fenster-Brücke laufen (Dokument und Auswahl).
pub fn is_document_method(name: &str) -> bool {
    name.starts_with("document.") || name.starts_with("selection.")
}

/// Eintrag zu einem Methodennamen.
pub fn lookup(name: &str) -> Option<&'static MethodSpec> {
    METHODS.iter().find(|spec| spec.name == name)
}

/// Auf welcher Seite wird geprüft?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Receiver {
    Host,
    Addon,
}

/// Prüft eine eingehende Anfrage/Benachrichtigung gegen die Methodentabelle: bekannt, Richtung, Art
/// (Anfrage/Benachrichtigung), `initialized` und Parameter. `initialized` gilt nur für den Host als
/// Empfänger (A.3.3: vor `initialized` keine Host-API-Anfragen → `-32002`). Antworten/Fehlerantworten
/// werden hier nicht geprüft (`Ok(None)`); sie ordnet die Prozessführung ihren Anfragen zu.
pub fn validate_incoming(
    receiver: Receiver,
    message: &Message,
    initialized: bool,
) -> Result<Option<&'static MethodSpec>, ProtocolError> {
    let (id, method, params, is_request) = match message {
        Message::Request { id, method, params } => (Some(id.clone()), method, params, true),
        Message::Notification { method, params } => (None, method, params, false),
        Message::Response { .. } | Message::Error { .. } => return Ok(None),
    };
    let unknown = || {
        ProtocolError::new(
            id.clone(),
            ErrorCode::MethodNotFound,
            format!("Unbekannte Methode „{}“.", preview(method)),
        )
    };
    let spec = lookup(method).ok_or_else(unknown)?;
    let allowed = match (receiver, spec.direction) {
        (_, Direction::Both) => true,
        (Receiver::Host, Direction::AddonToHost) => true,
        (Receiver::Addon, Direction::HostToAddon) => true,
        _ => false,
    };
    if !allowed {
        return Err(unknown());
    }
    if is_request != (spec.kind == MethodKind::Request) {
        let wanted = if spec.kind == MethodKind::Request {
            "eine Anfrage (mit „id“)"
        } else {
            "eine Benachrichtigung (ohne „id“)"
        };
        return Err(ProtocolError::new(
            id,
            ErrorCode::InvalidRequest,
            format!("„{}“ ist {wanted}.", spec.name),
        ));
    }
    if receiver == Receiver::Host && spec.needs_init && !initialized {
        return Err(ProtocolError::new(
            id,
            ErrorCode::NotInitialized,
            "Host-API-Anfragen sind erst nach „initialized“ erlaubt.",
        ));
    }
    (spec.check)(params).map_err(|reason| {
        ProtocolError::new(
            id,
            ErrorCode::InvalidParams,
            format!("Ungültige Parameter für „{}“: {reason}", spec.name),
        )
    })?;
    Ok(Some(spec))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn lines(frames: &[Frame]) -> Vec<String> {
        frames
            .iter()
            .map(|frame| match frame {
                Frame::Line(text) => format!("L:{text}"),
                Frame::Garbage(text) => format!("G:{text}"),
                Frame::Overflow => "O".to_string(),
            })
            .collect()
    }

    #[test]
    fn framer_splits_lines_and_handles_crlf_bom_and_blank_lines() {
        let mut framer = LineFramer::new();
        let frames = framer.push(b"\xEF\xBB\xBF{\"a\":1}\r\n\n\r\n  \n{\"b\":2}\n");
        assert_eq!(lines(&frames), ["L:{\"a\":1}", "L:{\"b\":2}"]);
        // BOM nur am Strombeginn
        let frames = framer.push(b"\xEF\xBB\xBF{\"c\":3}\n");
        assert_eq!(lines(&frames).len(), 1);
        assert!(lines(&frames)[0].starts_with("G:"));
    }

    #[test]
    fn framer_result_does_not_depend_on_chunking() {
        let input: &[u8] = "\u{feff}{\"a\":\"ä\"}\r\nHallo Welt\n{\"b\":[1,2]}\n\n[1]\n".as_bytes();
        let mut whole = LineFramer::new();
        let expected = whole.push(input);
        assert_eq!(expected.len(), 4);
        for size in 1..=7 {
            let mut framer = LineFramer::new();
            let mut frames = Vec::new();
            for chunk in input.chunks(size) {
                frames.extend(framer.push(chunk));
            }
            assert_eq!(frames, expected, "Stückgröße {size}");
        }
    }

    #[test]
    fn framer_classifies_garbage_and_invalid_utf8() {
        let mut framer = LineFramer::new();
        let frames = framer.push(b"Debug: x\n{\"ok\":true}\n\xFF\xFE{\n");
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0], Frame::Garbage("Debug: x".into()));
        assert_eq!(frames[1], Frame::Line("{\"ok\":true}".into()));
        assert!(matches!(frames[2], Frame::Garbage(_)));
        // lange Müllzeile wird für das Protokoll gekürzt
        let long = format!("{}\n", "x".repeat(1000));
        match framer.push(long.as_bytes()).first() {
            Some(Frame::Garbage(text)) => assert_eq!(text.chars().count(), PREVIEW_CHARS + 1),
            other => panic!("erwartet Müllzeile: {other:?}"),
        }
    }

    #[test]
    fn framer_limit_is_exact() {
        // genau an der Grenze: gültig (auch mit \r\n); eine Byte mehr: Überlauf
        let limit = 64;
        let body = format!("{{{}}}", "a".repeat(limit - 2));
        assert_eq!(body.len(), limit);
        for ending in ["\n", "\r\n"] {
            let mut framer = LineFramer::with_limit(limit);
            let frames = framer.push(format!("{body}{ending}").as_bytes());
            assert_eq!(frames, vec![Frame::Line(body.clone())], "{ending:?}");
        }
        let mut framer = LineFramer::with_limit(limit);
        let frames = framer.push(format!("{body}x\n").as_bytes());
        assert_eq!(frames, vec![Frame::Overflow]);
        assert!(framer.is_poisoned());
        assert!(framer.push(b"{}\n").is_empty());
        assert!(framer.finish().is_empty());
        // Überlauf auch ohne Zeilenende erkannt (kein unbegrenzter Puffer)
        let mut framer = LineFramer::with_limit(limit);
        assert!(framer.push(&vec![b'a'; limit]).is_empty());
        assert_eq!(framer.push(b"aaaa"), vec![Frame::Overflow]);
    }

    #[test]
    fn framer_finish_flushes_last_line() {
        let mut framer = LineFramer::new();
        assert!(framer.push(b"{\"a\":1}").is_empty());
        assert_eq!(framer.finish(), vec![Frame::Line("{\"a\":1}".into())]);
        assert!(framer.finish().is_empty());
    }

    #[test]
    fn garbage_hint_fires_once_after_100_lines() {
        let mut counter = GarbageCounter::default();
        let fired: Vec<bool> = (0..250).map(|_| counter.note()).collect();
        assert_eq!(fired.iter().filter(|fired| **fired).count(), 1);
        assert!(fired.get(GARBAGE_HINT_AFTER - 1).copied().unwrap_or(false));
        assert_eq!(counter.count(), 250);
    }

    #[test]
    fn parses_all_message_kinds() {
        let request = parse_message(r#"{"jsonrpc":"2.0","id":1,"method":"app.info"}"#).unwrap();
        assert_eq!(
            request,
            Message::Request {
                id: Id::Num(1),
                method: "app.info".into(),
                params: json!({})
            }
        );
        let text_id =
            parse_message(r#"{"jsonrpc":"2.0","id":"a-1","method":"ping","params":null}"#).unwrap();
        assert!(matches!(text_id, Message::Request { id: Id::Str(_), .. }));
        let note = parse_message(
            r#"{"jsonrpc":"2.0","method":"$/log","params":{"level":"info","message":"x"}}"#,
        )
        .unwrap();
        assert!(matches!(note, Message::Notification { .. }));
        let response = parse_message(r#"{"jsonrpc":"2.0","id":2,"result":null}"#).unwrap();
        assert_eq!(
            response,
            Message::Response {
                id: Id::Num(2),
                result: Value::Null
            }
        );
        let error = parse_message(
            r#"{"jsonrpc":"2.0","id":3,"error":{"code":-32014,"message":"weg","data":{"x":1}}}"#,
        )
        .unwrap();
        match error {
            Message::Error { id, error } => {
                assert_eq!(id, Some(Id::Num(3)));
                assert_eq!(error.known_code(), Some(ErrorCode::NotFound));
                assert_eq!(error.data, Some(json!({"x":1})));
            }
            other => panic!("{other:?}"),
        }
        let null_id =
            parse_message(r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"m"}}"#)
                .unwrap();
        assert!(matches!(null_id, Message::Error { id: None, .. }));
    }

    #[test]
    fn rejects_malformed_messages_with_the_right_codes() {
        let code = |line: &str| parse_message(line).unwrap_err().error.code;
        assert_eq!(code("{kaputt"), -32700);
        assert_eq!(code(""), -32700);
        assert_eq!(code("[]"), -32600);
        assert_eq!(
            code(r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#),
            -32600
        );
        assert_eq!(code("42"), -32600);
        assert_eq!(code(r#"{"id":1,"method":"ping"}"#), -32600);
        assert_eq!(code(r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#), -32600);
        assert_eq!(code(r#"{"jsonrpc":"2.0","id":1,"method":""}"#), -32600);
        assert_eq!(code(r#"{"jsonrpc":"2.0","id":1,"method":5}"#), -32600);
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#),
            -32600
        );
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#),
            -32600
        );
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":[1]}"#),
            -32602
        );
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":"x"}"#),
            -32602
        );
        assert_eq!(code(r#"{"jsonrpc":"2.0","id":1}"#), -32600);
        assert_eq!(code(r#"{"jsonrpc":"2.0","result":1}"#), -32600);
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":1,"result":1,"error":{"code":1,"message":"m"}}"#),
            -32600
        );
        assert_eq!(
            code(r#"{"jsonrpc":"2.0","id":1,"error":{"code":"x"}}"#),
            -32600
        );
        // die ID wird für die Antwort mitgegeben, wenn lesbar
        let failure =
            parse_message(r#"{"jsonrpc":"2.0","id":9,"method":"ping","params":[]}"#).unwrap_err();
        assert_eq!(failure.id, Some(Id::Num(9)));
        let reply = failure.to_message();
        assert!(matches!(
            &reply,
            Message::Error {
                id: Some(Id::Num(9)),
                ..
            }
        ));
        let line = reply.to_line();
        assert!(line.ends_with('\n') && !line[..line.len() - 1].contains('\n'));
    }

    #[test]
    fn serialization_round_trips_and_stays_on_one_line() {
        let messages = [
            Message::request(
                Id::Num(5),
                "command.execute",
                json!({"command":"a\nb","window":"main"}),
            ),
            Message::notification("initialized", json!({})),
            Message::notification("x", json!([1, 2])),
            Message::response(
                Id::Str("z".into()),
                json!({"text":"Zeile1\nZeile2 ä \u{2028}"}),
            ),
            Message::error(None, RpcError::new(ErrorCode::ParseError, "m")),
            Message::error(
                Some(Id::Num(1)),
                RpcError::new(ErrorCode::RevisionConflict, "alt").with_data(json!({"revision": 4})),
            ),
        ];
        for message in messages {
            let line = message.to_line();
            assert_eq!(line.matches('\n').count(), 1, "{line}");
            let parsed = parse_message(&line).unwrap();
            // Benachrichtigung mit Liste wird zum leeren Objekt normalisiert
            let expected = match &message {
                Message::Notification { method, params } if !params.is_object() => {
                    Message::notification(method, json!({}))
                }
                other => other.clone(),
            };
            assert_eq!(parsed, expected);
        }
    }

    #[test]
    fn error_codes_are_frozen() {
        let table: [(ErrorCode, i32, &str); 22] = [
            (ErrorCode::ParseError, -32700, "ParseError"),
            (ErrorCode::InvalidRequest, -32600, "InvalidRequest"),
            (ErrorCode::MethodNotFound, -32601, "MethodNotFound"),
            (ErrorCode::InvalidParams, -32602, "InvalidParams"),
            (ErrorCode::InternalError, -32603, "InternalError"),
            (ErrorCode::Cancelled, -32800, "Cancelled"),
            (ErrorCode::NotInitialized, -32002, "NotInitialized"),
            (ErrorCode::NoDocumentWindow, -32010, "NoDocumentWindow"),
            (ErrorCode::WindowClosed, -32011, "WindowClosed"),
            (ErrorCode::RevisionConflict, -32012, "RevisionConflict"),
            (ErrorCode::WrongMode, -32013, "WrongMode"),
            (ErrorCode::NotFound, -32014, "NotFound"),
            (ErrorCode::Ambiguous, -32015, "Ambiguous"),
            (ErrorCode::SpansBlocks, -32016, "SpansBlocks"),
            (ErrorCode::PathNotAllowed, -32017, "PathNotAllowed"),
            (ErrorCode::FileIsOpenDocument, -32018, "FileIsOpenDocument"),
            (ErrorCode::TooLarge, -32019, "TooLarge"),
            (ErrorCode::Busy, -32020, "Busy"),
            (ErrorCode::Timeout, -32021, "Timeout"),
            (ErrorCode::UserDeclined, -32022, "UserDeclined"),
            (ErrorCode::Unsupported, -32023, "Unsupported"),
            (ErrorCode::ImportFailed, -32024, "ImportFailed"),
        ];
        assert_eq!(table.len(), ErrorCode::ALL.len());
        for (code, number, name) in table {
            assert_eq!((code.code(), code.name()), (number, name));
            assert_eq!(ErrorCode::from_code(i64::from(number)), Some(code));
        }
        assert_eq!(ErrorCode::from_code(-1), None);
    }

    #[test]
    fn method_table_is_complete_and_consistent() {
        let mut names = std::collections::BTreeSet::new();
        for spec in METHODS {
            assert!(names.insert(spec.name), "doppelt: {}", spec.name);
            assert!(!spec.doc.trim().is_empty(), "Doku fehlt: {}", spec.name);
            assert!(spec.minor <= API_VERSION.1, "{}", spec.name);
            let params: Value = serde_json::from_str(spec.example)
                .unwrap_or_else(|error| panic!("Beispiel {}: {error}", spec.name));
            assert!(
                (spec.check)(&params).is_ok(),
                "Beispiel prüft nicht: {}",
                spec.name
            );
            assert_eq!(lookup(spec.name).map(|found| found.name), Some(spec.name));
        }
        for required in [
            "initialize",
            "initialized",
            "shutdown",
            "exit",
            "command.execute",
            "$/cancelRequest",
            "$/log",
            "ping",
            "app.info",
            "window.list",
        ] {
            assert!(names.contains(required), "fehlt: {required}");
        }
        assert!(lookup("nix").is_none());
    }

    #[test]
    fn document_method_params_are_checked() {
        let check = |method: &str, params: Value| (lookup(method).unwrap().check)(&params);
        assert!(check("document.get", json!({"format": "latex"})).is_ok());
        assert!(check("document.get", json!({"format": "pdf"})).is_err());
        assert!(check("document.get", json!({"fromBlock": 3, "toBlock": 1})).is_err());
        assert!(check("document.find", json!({"query": ""})).is_err());
        assert!(check("document.find", json!({"query": "a", "limit": 1001})).is_err());
        assert!(check("selection.set", json!({"from": {"line": 0, "column": 1}})).is_err());
        assert!(check(
            "selection.set",
            json!({"from": {"block": 0, "offset": 0}, "to": {"line": 1, "column": 1}})
        )
        .is_err());
        assert!(check("selection.set", json!({"from": {"line": 2, "column": 3}})).is_ok());
        assert!(check("document.insertText", json!({"text": "a", "latex": "b"})).is_err());
        assert!(check("document.insertText", json!({})).is_err());
        assert!(check("document.insertText", json!({"latex": "x", "kind": "tikz"})).is_ok());
        assert!(check("document.insertText", json!({"latex": "x", "kind": "html"})).is_err());
        assert!(check(
            "document.insertBlocks",
            json!({"before": "cursor", "latex": ""})
        )
        .is_ok());
        assert!(check("document.insertBlocks", json!({"before": 2, "latex": ""})).is_ok());
        assert!(check(
            "document.insertBlocks",
            json!({"before": "mitte", "latex": ""})
        )
        .is_err());
        assert!(check(
            "document.replaceBlocks",
            json!({"fromBlock": 2, "toBlock": 1, "latex": ""})
        )
        .is_err());
        assert!(check("document.deleteBlocks", json!({"fromBlock": 1})).is_err());
        assert!(check("document.editLatex", json!({"oldText": "", "newText": "x"})).is_err());
        assert!(check(
            "document.replaceText",
            json!({"query": "", "replacement": "x"})
        )
        .is_err());
        // unbekannte Felder werden ignoriert (A.4.8)
        assert!(check("document.save", json!({"window": "main", "zukunft": 1})).is_ok());
        assert!(is_document_method("selection.get") && !is_document_method("app.info"));
        for spec in METHODS.iter().filter(|spec| is_document_method(spec.name)) {
            assert!(spec.needs_window && spec.needs_init, "{}", spec.name);
            assert_eq!(spec.direction, Direction::AddonToHost, "{}", spec.name);
        }
    }

    #[test]
    fn host_service_params_are_checked() {
        let check = |method: &str, params: Value| (lookup(method).unwrap().check)(&params);
        // Kompilieren: wait als Wahrheitswert
        assert!(check("compile.run", json!({})).is_ok());
        assert!(check("compile.run", json!({"wait": "ja"})).is_err());
        // Projekt
        assert!(check("project.list", json!({"limit": 5001})).is_err());
        assert!(check("project.read", json!({"path": ""})).is_err());
        assert!(check(
            "project.read",
            json!({"path": "a.tex", "encoding": "latin1"})
        )
        .is_err());
        assert!(check(
            "project.read",
            json!({"path": "a.bin", "encoding": "base64", "length": 17 * 1024 * 1024})
        )
        .is_err());
        assert!(check("project.write", json!({"path": "a.tex"})).is_err());
        assert!(check("project.rename", json!({"from": "a", "to": " "})).is_err());
        // Oberfläche: Längen, Knöpfe, Felder
        assert!(check("ui.notify", json!({"text": "x".repeat(501)})).is_err());
        assert!(check("ui.notify", json!({"text": "ok", "level": "laut"})).is_err());
        assert!(check(
            "ui.message",
            json!({"title": "T", "text": "x", "buttons": ["a", "b", "c", "d"]})
        )
        .is_err());
        assert!(check(
            "ui.message",
            json!({"title": "T", "text": "x".repeat(20_001)})
        )
        .is_err());
        assert!(check("ui.message", json!({"title": " ", "text": "x"})).is_err());
        assert!(check("ui.input", json!({"title": "T", "fields": []})).is_err());
        assert!(check(
            "ui.input",
            json!({"title": "T", "fields": [{"key": "a", "type": "farbe"}]})
        )
        .is_err());
        assert!(check(
            "ui.input",
            json!({"title": "T", "fields": [{"key": "a", "type": "string"}, {"key": "a", "type": "number"}]})
        )
        .is_err());
        assert!(check("ui.statusItem", json!({"id": "a b", "text": "x"})).is_err());
        assert!(check("ui.statusItem", json!({"id": "a", "text": "x".repeat(41)})).is_err());
        assert!(check(
            "ui.statusItem",
            json!({"id": "a", "text": "x", "command": "Böse"})
        )
        .is_err());
        assert!(check("ui.progress", json!({"id": "p", "done": true})).is_ok());
        assert!(check("ui.progress", json!({"id": "p"})).is_err());
        // Einstellungen, Befehle
        assert!(check("settings.set", json!({"values": [1]})).is_err());
        assert!(check("commands.register", json!({"id": "a", "icon": "x.svg"})).is_err());
        assert!(check("commands.register", json!({"id": "A"})).is_err());
        assert!(check("commands.unregister", json!({"id": "a"})).is_ok());
    }

    #[test]
    fn validate_incoming_checks_direction_kind_init_and_params() {
        let request = |method: &str, params: Value| Message::request(Id::Num(1), method, params);
        // Add-on → Host
        let ok = validate_incoming(Receiver::Host, &request("app.info", json!({})), true);
        assert_eq!(ok.unwrap().map(|spec| spec.name), Some("app.info"));
        let early = validate_incoming(Receiver::Host, &request("window.list", json!({})), false)
            .unwrap_err();
        assert_eq!(early.error.code, -32002);
        assert_eq!(early.id, Some(Id::Num(1)));
        // ping/log/cancel vor initialized erlaubt
        assert!(validate_incoming(Receiver::Host, &request("ping", json!({})), false).is_ok());
        let log = Message::notification("$/log", json!({"level":"warn","message":"m"}));
        assert!(validate_incoming(Receiver::Host, &log, false).is_ok());
        let bad_log = Message::notification("$/log", json!({"level":"laut","message":"m"}));
        assert_eq!(
            validate_incoming(Receiver::Host, &bad_log, true)
                .unwrap_err()
                .error
                .code,
            -32602
        );
        // falsche Richtung = unbekannt
        let wrong =
            validate_incoming(Receiver::Host, &request("initialize", json!({})), true).unwrap_err();
        assert_eq!(wrong.error.code, -32601);
        let wrong =
            validate_incoming(Receiver::Addon, &request("app.info", json!({})), true).unwrap_err();
        assert_eq!(wrong.error.code, -32601);
        // Art: Anfrage vs. Benachrichtigung
        let kind = validate_incoming(
            Receiver::Host,
            &Message::notification("app.info", json!({})),
            true,
        )
        .unwrap_err();
        assert_eq!(kind.error.code, -32600);
        let kind = validate_incoming(Receiver::Addon, &request("initialized", json!({})), true)
            .unwrap_err();
        assert_eq!(kind.error.code, -32600);
        // unbekannt
        let unknown = validate_incoming(
            Receiver::Host,
            &request("document.gibtsnicht", json!({})),
            true,
        )
        .unwrap_err();
        assert_eq!(unknown.error.code, -32601);
        // Host → Add-on: initialize mit Parametern
        let init = request(
            "initialize",
            serde_json::from_str(lookup("initialize").unwrap().example).unwrap(),
        );
        assert!(validate_incoming(Receiver::Addon, &init, false).is_ok());
        let broken = request("initialize", json!({"apiVersion": 1}));
        assert_eq!(
            validate_incoming(Receiver::Addon, &broken, false)
                .unwrap_err()
                .error
                .code,
            -32602
        );
        let cancel = Message::notification("$/cancelRequest", json!({"id": "abc"}));
        assert!(validate_incoming(Receiver::Host, &cancel, false).is_ok());
        assert!(validate_incoming(Receiver::Addon, &cancel, true).is_ok());
        let bad_cancel = Message::notification("$/cancelRequest", json!({"id": 1.5}));
        assert!(validate_incoming(Receiver::Addon, &bad_cancel, true).is_err());
        // Antworten werden nicht geprüft
        let response = Message::response(Id::Num(1), Value::Null);
        assert_eq!(
            validate_incoming(Receiver::Host, &response, false)
                .unwrap()
                .map(|s| s.name),
            None
        );
    }

    #[test]
    fn initialize_result_negotiates_version() {
        let result = |version: &str| InitializeResult {
            api_version: version.into(),
            ready: None,
            commands: vec![],
        };
        assert_eq!(result("1.0").negotiated_version(), Ok((1, 0)));
        assert!(result("1.1").negotiated_version().is_err());
        assert!(result("2.0").negotiated_version().is_err());
        assert!(result("x").negotiated_version().is_err());
        let parsed: InitializeResult = serde_json::from_value(
            json!({"apiVersion": "1.0", "ready": true, "commands": [], "extra": 1}),
        )
        .unwrap();
        assert_eq!(parsed.ready, Some(true));
    }

    #[test]
    fn app_info_and_window_info_serialize_as_documented() {
        let info =
            serde_json::to_value(AppInfo::new("0.2.1", "linux", "x64", "de", "dark")).unwrap();
        assert_eq!(info["apiVersion"], "1.0");
        assert_eq!(info["os"], "linux");
        let window = serde_json::to_value(WindowInfo {
            window: "main".into(),
            mode: "visual".into(),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(window["slidesOpen"], false);
        assert!(window.get("path").is_none());
    }

    /// DOC-3: `docs/ADDONS-PROTOKOLL.md` nennt genau die Methoden, Ereignisse und Fehlercodes des Codes.
    #[test]
    fn protokoll_doku_ist_im_gleichlauf() {
        let doc = include_str!("../../../docs/ADDONS-PROTOKOLL.md");
        let headings: std::collections::BTreeSet<String> = doc
            .lines()
            .filter_map(|line| line.strip_prefix("### `"))
            .filter_map(|rest| rest.split('`').next())
            .map(str::to_string)
            .collect();
        let mut expected: std::collections::BTreeSet<String> =
            METHODS.iter().map(|m| m.name.to_string()).collect();
        for event in crate::core::addon::EVENT_NAMES {
            expected.insert(format!("event.{event}"));
        }
        let missing: Vec<_> = expected.difference(&headings).collect();
        let extra: Vec<_> = headings.difference(&expected).collect();
        assert!(missing.is_empty(), "in der Doku fehlen: {missing:?}");
        assert!(extra.is_empty(), "nur in der Doku: {extra:?}");
        for code in ErrorCode::ALL {
            let row = format!("| {} | `{:?}` |", code.code(), code);
            assert!(doc.contains(&row), "Fehlercode fehlt in der Doku: {row}");
        }
    }
}
