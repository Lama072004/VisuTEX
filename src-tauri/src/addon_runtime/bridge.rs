//! Brücke Rust ↔ Fenster für die Host-API der Code-Add-ons (Plan R1, A.4.2 und Vertrag A.4.2b).
//!
//! Die Dokument-Wahrheit liegt im WebView (Tiptap bzw. Monaco). Jede Dokument-Methode eines Add-ons
//! ist deshalb ein Rundweg: Rust holt eine Momentaufnahme (`snapshot`) aus **genau einem** Fenster,
//! rechnet alles Rechenbare im Kern (`core::addon_api`: Blockliste, Fragment-Import, Treffer-Zuordnung)
//! und schickt dem Fenster nur noch ein ausführbares Primitiv (`applyBlocks`, `insertContent`,
//! `editCode`, `replaceRanges`, `select`, `save`). Das Fenster prüft Revision und Frist und wendet
//! als **ein** Undo-Schritt an (`src/addons/hostBridge.ts`).
//!
//! Öffentliche API für den Supervisor (AD-4):
//! - [`global`] – die eine Brücke der App; [`TauriPort`] verbindet sie mit den Fenstern.
//! - [`handle_document_method`] – Add-on-Methode `document.*`/`selection.*` ausführen (blockiert den
//!   aufrufenden Thread bis zur Antwort/Frist; nie im Haupt-Thread aufrufen).
//! - [`Bridge::begin`]/[`Bridge::wait`]/[`Bridge::request_to`] – einzelne Fenster-Anfrage, z. B. für
//!   Dialoge (`ui.*`, AD-10); [`Bridge::cancel`] für `$/cancelRequest`, [`Bridge::cancel_addon`] beim
//!   Prozessende.
//! - Tauri-Befehle [`addon_respond`], [`addon_cancel`], [`addon_host_ready`] (und in Debug-Builds
//!   [`addon_dev_request`] zum Auslösen ohne Add-on), Aufräumen über [`window_closed`].
//!
//! Testbar ohne Tauri über das Trait [`WindowPort`]. Panikfrei (Release: `panic = "abort"`).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use crate::core::addon_api::{
    block_texts, blocks_view, find_in_blocks, find_in_code, find_ranges, find_unique,
    inherit_leading_gap, latex_to_blocks, locate_latex_edit, replacement_texts, BlockList,
    FindOptions, MAX_CHANGE_BYTES, MAX_FIND_LIMIT,
};
use crate::core::addon_protocol::{
    DeleteBlocksParams, DocumentGetParams, EditLatexParams, ErrorCode, FindParams, GetFormat, Id,
    InsertBefore, InsertBlocksParams, InsertKind, InsertPlace, InsertTextParams,
    ReplaceBlocksParams, ReplaceTextParams, RpcError, SelectionSetParams, WindowParams,
};
use crate::core::analysis::analyze;
use crate::core::export::{children, export_document, ExportOptions};
use crate::core::import::import_latex;
use crate::core::settings::DocumentSettings;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// So lange wartet Rust auf ein Fenster (lesende und ändernde Primitive, A.4.2).
pub const WINDOW_TIMEOUT: Duration = Duration::from_secs(15);
/// Sicherheitsabstand: das Fenster wendet nur bis `deadline` = Frist − Abstand an, damit eine knapp
/// rechtzeitige Änderung nie nach einem `Timeout` in Rust geschieht.
pub const DEADLINE_MARGIN: Duration = Duration::from_secs(1);
/// Höchstzahl offener Fenster-Anfragen je Add-on (darüber `Busy`, A.4.1).
pub const MAX_PENDING_PER_ADDON: usize = 64;
/// Ereignis an das Fenster: neue Anfrage.
pub const REQUEST_EVENT: &str = "addon-request";
/// Ereignis an das Fenster: Anfrage abgebrochen (Dialog schließen, nichts mehr anwenden).
pub const CANCEL_EVENT: &str = "addon-cancel";
/// Vorgabe für `document.replaceText`: Vorschau bei „alle“ und mehr als so vielen Treffern.
pub const PREVIEW_ABOVE: usize = 20;

// ------------------------------------------------------------------ Fensterzugang

/// Ein Fenster aus Sicht der Brücke (Label und Aktivierungszähler aus `fenster::Registry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowCandidate {
    pub label: String,
    pub last_focus: u64,
}

/// Zugang zu den Fenstern – in der App [`TauriPort`], im Test eine Attrappe.
pub trait WindowPort: Send + Sync {
    /// Offene Dokumentfenster.
    fn windows(&self) -> Vec<WindowCandidate>;
    /// Ereignis [`REQUEST_EVENT`] an genau dieses Fenster senden.
    fn emit_request(&self, label: &str, envelope: &Value) -> Result<(), String>;
    /// Ereignis [`CANCEL_EVENT`] an das Fenster senden (Fehler sind egal).
    fn emit_cancel(&self, label: &str, request_id: &str);
    /// Präambelzeilen aktiver Add-ons (für Export und Fragment-Import wie beim Kompilieren).
    fn addon_preamble(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Wer fragt: Add-on-ID und Anzeigename (für den Hinweis im Fenster), dazu die ID der Add-on-Anfrage,
/// zu der die Fenster-Anfragen gehören (`$/cancelRequest` → [`Bridge::cancel_origin`]).
#[derive(Clone, Copy, Debug)]
pub struct Caller<'a> {
    pub addon_id: &'a str,
    pub addon_name: &'a str,
    pub origin: Option<&'a Id>,
}

/// Schlüssel einer Add-on-Anfrage: (Add-on-ID, Anfrage-ID des Add-ons).
type OriginKey = (String, Id);

type Outcome = Result<Value, RpcError>;

struct Pending {
    label: String,
    addon_id: String,
    origin: Option<OriginKey>,
    sender: SyncSender<Outcome>,
}

#[derive(Default)]
struct State {
    pending: HashMap<String, Pending>,
    /// Fenster, in denen `useAddonHost` läuft (`addon_host_ready`).
    ready: HashSet<String>,
    /// Laufende Add-on-Anfragen (Zähler je Schlüssel, [`Bridge::enter_origin`]).
    active_origins: HashMap<OriginKey, usize>,
    /// Abgebrochene laufende Add-on-Anfragen: weitere Fenster-Anfragen dazu enden sofort mit `Cancelled`.
    cancelled_origins: HashSet<OriginKey>,
}

/// Solange es lebt, gilt die Add-on-Anfrage als laufend (für `$/cancelRequest` zwischen zwei
/// Fenster-Anfragen, z. B. nach der Momentaufnahme und vor dem Anwenden).
pub struct OriginGuard<'a> {
    bridge: &'a Bridge,
    key: OriginKey,
}

impl Drop for OriginGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.bridge.lock();
        let left = match state.active_origins.get_mut(&self.key) {
            Some(count) => {
                *count = count.saturating_sub(1);
                *count
            }
            None => 0,
        };
        if left == 0 {
            state.active_origins.remove(&self.key);
            state.cancelled_origins.remove(&self.key);
        }
    }
}

/// Laufende Fenster-Anfrage (von [`Bridge::begin`]), auf die mit [`Bridge::wait`] gewartet wird.
pub struct Ticket {
    pub id: String,
    pub label: String,
    receiver: Receiver<Outcome>,
    timed: bool,
}

/// Offene Fenster-Anfragen und bereite Fenster. Keine Sperre wird über ein Senden oder Warten gehalten.
pub struct Bridge {
    state: Mutex<State>,
    next_id: AtomicU64,
    timeout: Duration,
}

impl Default for Bridge {
    fn default() -> Self {
        Self::new()
    }
}

fn no_window(retry: bool, message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::NoDocumentWindow, message).with_data(json!({ "retry": retry }))
}

fn internal(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::InternalError, message)
}

fn epoch_ms(after: Duration) -> u64 {
    SystemTime::now()
        .checked_add(after)
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

fn short(text: &str) -> String {
    text.chars().take(80).collect()
}

/// Antwort des Fensters (`{ok, result}` bzw. `{ok: false, error: {code, message, data}}`) auswerten.
fn parse_payload(payload: &Value) -> Outcome {
    match payload.get("ok").and_then(Value::as_bool) {
        Some(true) => Ok(payload.get("result").cloned().unwrap_or(Value::Null)),
        Some(false) => {
            let error = payload.get("error");
            let code = match error.and_then(|error| error.get("code")) {
                Some(Value::String(name)) => ErrorCode::ALL
                    .iter()
                    .copied()
                    .find(|candidate| candidate.name() == name),
                Some(number) => number.as_i64().and_then(ErrorCode::from_code),
                None => None,
            }
            .unwrap_or(ErrorCode::InternalError);
            let message: String = error
                .and_then(|error| error.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("Das Fenster meldet einen Fehler.")
                .chars()
                .take(2000)
                .collect();
            let mut rpc = RpcError::new(code, message);
            if let Some(data) = error
                .and_then(|error| error.get("data"))
                .filter(|data| !data.is_null())
            {
                rpc = rpc.with_data(data.clone());
            }
            Err(rpc)
        }
        None => Err(internal(
            "Ungültige Antwort des Fensters (Feld „ok“ fehlt).",
        )),
    }
}

impl Bridge {
    pub fn new() -> Self {
        Self::with_timeout(WINDOW_TIMEOUT)
    }

    /// Mit eigener Frist (Tests).
    pub fn with_timeout(timeout: Duration) -> Self {
        Self {
            state: Mutex::new(State::default()),
            next_id: AtomicU64::new(0),
            timeout,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Zeit, die das Fenster zum Anwenden hat (Frist minus Sicherheitsabstand).
    fn apply_window(&self) -> Duration {
        let margin = DEADLINE_MARGIN.min(self.timeout / 4);
        self.timeout.saturating_sub(margin)
    }

    /// Alle offenen Anfragen an `label` mit `error` beenden.
    fn end_pending_for(&self, label: &str, error: &RpcError) -> usize {
        let ended: Vec<Pending> = {
            let mut state = self.lock();
            let ids: Vec<String> = state
                .pending
                .iter()
                .filter(|(_, pending)| pending.label == label)
                .map(|(id, _)| id.clone())
                .collect();
            ids.iter()
                .filter_map(|id| state.pending.remove(id))
                .collect()
        };
        for pending in &ended {
            let _ = pending.sender.try_send(Err(error.clone()));
        }
        ended.len()
    }

    /// `useAddonHost` meldet sich an (`true`, auch nach Neuladen) oder ab (`false`). Beide Fälle
    /// beenden noch offene Anfragen an das Fenster: die Seite, an die sie gingen, gibt es nicht mehr.
    pub fn set_ready(&self, label: &str, ready: bool) {
        self.end_pending_for(
            label,
            &no_window(
                true,
                "Das Fenster wurde neu geladen; bitte erneut versuchen.",
            ),
        );
        let mut state = self.lock();
        if ready {
            state.ready.insert(label.to_string());
        } else {
            state.ready.remove(label);
        }
    }

    /// Fenster geschlossen: offene Anfragen enden mit `WindowClosed`.
    pub fn window_closed(&self, label: &str) -> usize {
        self.lock().ready.remove(label);
        self.end_pending_for(
            label,
            &RpcError::new(
                ErrorCode::WindowClosed,
                "Das Fenster wurde während der Anfrage geschlossen.",
            ),
        )
    }

    pub fn is_ready(&self, label: &str) -> bool {
        self.lock().ready.contains(label)
    }

    /// Offene Anfragen eines Add-ons.
    pub fn pending_count(&self, addon_id: &str) -> usize {
        self.lock()
            .pending
            .values()
            .filter(|pending| pending.addon_id == addon_id)
            .count()
    }

    /// Zielfenster (A.7): `requested` → sonst das bereite Fenster mit größtem `last_focus`.
    pub fn choose_window(
        &self,
        port: &dyn WindowPort,
        requested: Option<&str>,
    ) -> Result<String, RpcError> {
        let mut windows = port.windows();
        windows.sort_by(|a, b| a.label.cmp(&b.label));
        let ready = self.lock().ready.clone();
        if let Some(label) = requested {
            if !windows.iter().any(|window| window.label == label) {
                return Err(no_window(
                    false,
                    format!("Das Fenster „{}“ ist nicht geöffnet.", short(label)),
                ));
            }
            if !ready.contains(label) {
                return Err(no_window(
                    true,
                    format!("Das Fenster „{}“ ist noch nicht bereit.", short(label)),
                ));
            }
            return Ok(label.to_string());
        }
        windows
            .iter()
            .filter(|window| ready.contains(&window.label))
            .max_by_key(|window| window.last_focus)
            .map(|window| window.label.clone())
            .ok_or_else(|| {
                if windows.is_empty() {
                    no_window(false, "Es ist kein Dokumentfenster geöffnet.")
                } else {
                    no_window(true, "Das Dokumentfenster ist noch nicht bereit.")
                }
            })
    }

    /// Anfrage an `label` senden. `timed` = mit Frist ([`WINDOW_TIMEOUT`], `deadline` im Umschlag);
    /// ohne Frist nur für Primitive mit Nutzerdialog.
    pub fn begin(
        &self,
        port: &dyn WindowPort,
        caller: &Caller<'_>,
        label: &str,
        method: &str,
        params: Value,
        timed: bool,
    ) -> Result<Ticket, RpcError> {
        let origin = caller
            .origin
            .map(|id| (caller.addon_id.to_string(), id.clone()));
        let (id, receiver) = {
            let mut state = self.lock();
            if origin
                .as_ref()
                .is_some_and(|key| state.cancelled_origins.contains(key))
            {
                return Err(RpcError::new(
                    ErrorCode::Cancelled,
                    "Die Anfrage wurde abgebrochen.",
                ));
            }
            if !state.ready.contains(label) {
                return Err(no_window(true, "Das Dokumentfenster ist nicht bereit."));
            }
            let open = state
                .pending
                .values()
                .filter(|pending| pending.addon_id == caller.addon_id)
                .count();
            if open >= MAX_PENDING_PER_ADDON {
                return Err(RpcError::new(
                    ErrorCode::Busy,
                    "Zu viele offene Anfragen an die Fenster (höchstens 64 je Add-on).",
                )
                .with_data(json!({ "limit": MAX_PENDING_PER_ADDON })));
            }
            let id = format!(
                "w-{}",
                self.next_id
                    .fetch_add(1, Ordering::Relaxed)
                    .saturating_add(1)
            );
            let (sender, receiver) = sync_channel(1);
            state.pending.insert(
                id.clone(),
                Pending {
                    label: label.to_string(),
                    addon_id: caller.addon_id.to_string(),
                    origin,
                    sender,
                },
            );
            (id, receiver)
        };
        let deadline = timed.then(|| epoch_ms(self.apply_window()));
        let envelope = json!({
            "requestId": id,
            "addonId": caller.addon_id,
            "addonName": caller.addon_name,
            "method": method,
            "params": params,
            "deadline": deadline,
        });
        if let Err(error) = port.emit_request(label, &envelope) {
            self.lock().pending.remove(&id);
            return Err(no_window(
                true,
                format!("Das Fenster ist nicht erreichbar: {}", short(&error)),
            ));
        }
        Ok(Ticket {
            id,
            label: label.to_string(),
            receiver,
            timed,
        })
    }

    /// Auf die Antwort warten (mit Frist nur bei `timed`). Blockiert den aufrufenden Thread.
    pub fn wait(&self, port: &dyn WindowPort, ticket: Ticket) -> Outcome {
        if !ticket.timed {
            return ticket
                .receiver
                .recv()
                .unwrap_or_else(|_| Err(internal("Die Fenster-Anfrage wurde verworfen.")));
        }
        match ticket.receiver.recv_timeout(self.timeout) {
            Ok(outcome) => outcome,
            Err(RecvTimeoutError::Timeout) => {
                let still_open = self.lock().pending.remove(&ticket.id).is_some();
                if still_open {
                    port.emit_cancel(&ticket.label, &ticket.id);
                } else if let Ok(outcome) = ticket.receiver.try_recv() {
                    // Antwort kam genau zwischen Frist und Sperre an
                    return outcome;
                }
                Err(RpcError::new(
                    ErrorCode::Timeout,
                    "Das Fenster hat nicht rechtzeitig geantwortet.",
                )
                .with_data(json!({ "timeoutMs": self.timeout.as_millis() })))
            }
            Err(RecvTimeoutError::Disconnected) => {
                Err(internal("Die Fenster-Anfrage wurde verworfen."))
            }
        }
    }

    /// [`begin`](Self::begin) und [`wait`](Self::wait) in einem.
    pub fn request_to(
        &self,
        port: &dyn WindowPort,
        caller: &Caller<'_>,
        label: &str,
        method: &str,
        params: Value,
        timed: bool,
    ) -> Outcome {
        let ticket = self.begin(port, caller, label, method, params, timed)?;
        self.wait(port, ticket)
    }

    /// Antwort eines Fensters (`addon_respond`). Nur das adressierte Fenster darf antworten; sonst
    /// bleibt die Anfrage offen und der Absender bekommt einen Fehler.
    pub fn respond(&self, label: &str, request_id: &str, payload: &Value) -> Result<(), String> {
        let pending = {
            let mut state = self.lock();
            match state.pending.get(request_id) {
                None => {
                    return Err(
                        "Die Anfrage ist nicht mehr offen (abgelaufen oder abgebrochen).".into(),
                    )
                }
                Some(pending) if pending.label != label => {
                    return Err("Die Antwort kommt nicht vom angefragten Fenster.".into())
                }
                Some(_) => state.pending.remove(request_id),
            }
        };
        if let Some(pending) = pending {
            let _ = pending.sender.try_send(parse_payload(payload));
        }
        Ok(())
    }

    /// Rust bricht eine Anfrage ab (`$/cancelRequest` des Add-ons): Ergebnis `Cancelled`, das Fenster
    /// bekommt [`CANCEL_EVENT`]. `false`, wenn sie nicht (mehr) offen war.
    pub fn cancel(&self, port: &dyn WindowPort, request_id: &str) -> bool {
        let Some(pending) = self.lock().pending.remove(request_id) else {
            return false;
        };
        port.emit_cancel(&pending.label, request_id);
        let _ = pending.sender.try_send(Err(RpcError::new(
            ErrorCode::Cancelled,
            "Die Anfrage wurde abgebrochen.",
        )));
        true
    }

    /// Das Fenster gibt eine eigene offene Anfrage auf (`addon_cancel`).
    pub fn cancel_from_window(&self, label: &str, request_id: &str) -> Result<(), String> {
        let pending = {
            let mut state = self.lock();
            match state.pending.get(request_id) {
                None => return Ok(()),
                Some(pending) if pending.label != label => {
                    return Err("Die Anfrage gehört zu einem anderen Fenster.".into())
                }
                Some(_) => state.pending.remove(request_id),
            }
        };
        if let Some(pending) = pending {
            let _ = pending.sender.try_send(Err(RpcError::new(
                ErrorCode::Cancelled,
                "Die Anfrage wurde im Fenster abgebrochen.",
            )));
        }
        Ok(())
    }

    /// Alle offenen Anfragen eines Add-ons abbrechen (Prozessende, Deaktivieren); laufende Add-on-
    /// Anfragen senden danach nichts mehr ans Fenster.
    pub fn cancel_addon(&self, port: &dyn WindowPort, addon_id: &str) -> usize {
        let ids: Vec<String> = {
            let mut state = self.lock();
            let active: Vec<OriginKey> = state
                .active_origins
                .keys()
                .filter(|(addon, _)| addon == addon_id)
                .cloned()
                .collect();
            state.cancelled_origins.extend(active);
            state
                .pending
                .iter()
                .filter(|(_, pending)| pending.addon_id == addon_id)
                .map(|(id, _)| id.clone())
                .collect()
        };
        ids.iter().filter(|id| self.cancel(port, id)).count()
    }

    /// Eine Add-on-Anfrage beginnt (Wächter beenden sie beim Verwerfen).
    pub fn enter_origin(&self, addon_id: &str, request_id: &Id) -> OriginGuard<'_> {
        let key = (addon_id.to_string(), request_id.clone());
        let mut state = self.lock();
        let count = state.active_origins.entry(key.clone()).or_insert(0);
        *count = count.saturating_add(1);
        OriginGuard { bridge: self, key }
    }

    /// `$/cancelRequest` des Add-ons: offene Fenster-Anfragen dieser Add-on-Anfrage enden mit
    /// `Cancelled` (das Fenster schließt einen offenen Dialog), weitere werden nicht mehr gesendet.
    /// `false`, wenn die Anfrage nicht (mehr) läuft.
    pub fn cancel_origin(&self, port: &dyn WindowPort, addon_id: &str, request_id: &Id) -> bool {
        let key = (addon_id.to_string(), request_id.clone());
        let ids: Vec<String> = {
            let mut state = self.lock();
            if !state.active_origins.contains_key(&key) {
                return false;
            }
            state.cancelled_origins.insert(key.clone());
            state
                .pending
                .iter()
                .filter(|(_, pending)| pending.origin.as_ref() == Some(&key))
                .map(|(id, _)| id.clone())
                .collect()
        };
        for id in &ids {
            self.cancel(port, id);
        }
        true
    }

    /// Wurde die Add-on-Anfrage abgebrochen?
    pub fn origin_cancelled(&self, addon_id: &str, request_id: &Id) -> bool {
        self.lock()
            .cancelled_origins
            .contains(&(addon_id.to_string(), request_id.clone()))
    }
}

static GLOBAL: OnceLock<Bridge> = OnceLock::new();

/// Die Brücke der App.
pub fn global() -> &'static Bridge {
    GLOBAL.get_or_init(Bridge::new)
}

/// Aus `lib.rs` beim Schließen eines Fensters (`WindowEvent::Destroyed`).
pub fn window_closed(label: &str) {
    global().window_closed(label);
}

// ------------------------------------------------------------------ Momentaufnahme

/// Ergebnis des Primitivs `snapshot` (A.4.2b).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Snapshot {
    pub revision: u64,
    pub mode: String,
    pub slides_open: bool,
    pub path: Option<String>,
    pub project_root: Option<String>,
    pub saved: bool,
    pub dirty: bool,
    pub settings: Value,
    pub custom_preamble: Option<String>,
    pub code: Option<String>,
    pub doc: Option<Value>,
    pub selection: Option<Value>,
}

impl Snapshot {
    fn is_code(&self) -> bool {
        self.mode == "code"
    }
}

/// Dokument aus Sicht von Rust: Knoten, angezeigtes LaTeX, Blockliste, Präambel für Fragmente.
struct DocView {
    doc: Value,
    latex: String,
    blocks: BlockList,
    preamble: String,
}

impl DocView {
    fn block_count(&self) -> usize {
        children(&self.doc).len()
    }

    fn block_lines(&self) -> Vec<[u32; 2]> {
        self.blocks
            .blocks
            .iter()
            .map(|block| block.lines.unwrap_or([0, 0]))
            .collect()
    }
}

/// Ein Aufruf eines Add-ons gegen ein festes Fenster (Momentaufnahme und Anwenden gehen an dasselbe).
struct Call<'a> {
    bridge: &'a Bridge,
    port: &'a dyn WindowPort,
    caller: &'a Caller<'a>,
    label: String,
    addon_preamble: OnceLock<Vec<String>>,
}

impl Call<'_> {
    fn send(&self, method: &str, params: Value, timed: bool) -> Outcome {
        self.bridge
            .request_to(self.port, self.caller, &self.label, method, params, timed)
    }

    fn snapshot(&self, doc: bool, selection: bool) -> Result<Snapshot, RpcError> {
        let value = self.send(
            "snapshot",
            json!({ "doc": doc, "selection": selection }),
            true,
        )?;
        let snapshot: Snapshot = serde_json::from_value(value)
            .map_err(|error| internal(format!("Ungültige Momentaufnahme des Fensters: {error}")))?;
        if snapshot.slides_open {
            return Err(RpcError::new(
                ErrorCode::Unsupported,
                "Im Fenster ist der Folien-Editor geöffnet; Dokument-Methoden sind dort nicht verfügbar.",
            ));
        }
        Ok(snapshot)
    }

    fn addon_preamble(&self) -> &[String] {
        self.addon_preamble
            .get_or_init(|| self.port.addon_preamble())
    }

    fn view(&self, snapshot: &Snapshot, settings: &DocumentSettings) -> Result<DocView, RpcError> {
        let options = ExportOptions {
            settings,
            custom_preamble: snapshot.custom_preamble.as_deref(),
            addon_preamble: self.addon_preamble(),
        };
        if snapshot.is_code() {
            let code = snapshot.code.clone().unwrap_or_default();
            let imported = import_latex(&code, settings);
            let blocks = blocks_view(&imported.doc, &options, Some(&code));
            let preamble = imported
                .preamble
                .clone()
                .or_else(|| snapshot.custom_preamble.clone())
                .unwrap_or_default();
            return Ok(DocView {
                doc: imported.doc,
                latex: code,
                blocks,
                preamble,
            });
        }
        let doc = snapshot
            .doc
            .clone()
            .ok_or_else(|| internal("Das Fenster hat kein Dokument geliefert."))?;
        let exported = export_document(&doc, &options);
        let latex = snapshot.code.clone().unwrap_or(exported.latex);
        let blocks = blocks_view(&doc, &options, Some(&latex));
        let preamble = snapshot
            .custom_preamble
            .clone()
            .unwrap_or(exported.preamble);
        Ok(DocView {
            doc,
            latex,
            blocks,
            preamble,
        })
    }

    /// Export-Körper eines Ausschnitts (`selection.get`).
    fn body_latex(
        &self,
        slice: &Value,
        snapshot: &Snapshot,
        settings: &DocumentSettings,
    ) -> String {
        let options = ExportOptions {
            settings,
            custom_preamble: snapshot.custom_preamble.as_deref(),
            addon_preamble: self.addon_preamble(),
        };
        export_document(slice, &options)
            .body
            .trim_matches('\n')
            .to_string()
    }
}

// ------------------------------------------------------------------ Hilfen

fn parse<T: DeserializeOwned>(method: &str, params: &Value) -> Result<T, RpcError> {
    serde_json::from_value(params.clone()).map_err(|error| {
        RpcError::new(
            ErrorCode::InvalidParams,
            format!("Ungültige Parameter für „{method}“: {error}"),
        )
    })
}

fn check_revision(expected: Option<u64>, snapshot: &Snapshot) -> Result<(), RpcError> {
    match expected {
        Some(revision) if revision != snapshot.revision => Err(RpcError::new(
            ErrorCode::RevisionConflict,
            "Das Dokument wurde inzwischen geändert.",
        )
        .with_data(json!({ "revision": snapshot.revision }))),
        _ => Ok(()),
    }
}

fn require_visual(snapshot: &Snapshot) -> Result<(), RpcError> {
    if snapshot.is_code() {
        return Err(RpcError::new(
            ErrorCode::WrongMode,
            "Blöcke lassen sich nur in der visuellen Ansicht ändern; in der Code-Ansicht „document.editLatex“ verwenden.",
        )
        .with_data(json!({ "mode": snapshot.mode })));
    }
    Ok(())
}

fn check_size(text: &str) -> Result<(), RpcError> {
    if text.len() > MAX_CHANGE_BYTES {
        return Err(
            RpcError::new(ErrorCode::TooLarge, "Der Text ist größer als 4 MB.")
                .with_data(json!({ "limit": MAX_CHANGE_BYTES })),
        );
    }
    Ok(())
}

fn block_range(from: usize, to: usize, count: usize) -> Result<(), RpcError> {
    if from > to || to >= count {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("Die Blöcke {from} bis {to} gibt es nicht (das Dokument hat {count} Blöcke)."),
        )
        .with_data(json!({ "blockCount": count })));
    }
    Ok(())
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Bearbeitungen für Monaco: Byte-Bereiche (aufsteigend) → UTF-16-Versätze, in einem Durchgang.
fn code_edits(text: &str, ranges: &[Range<usize>], replacements: &[String]) -> Vec<Value> {
    let mut edits = Vec::with_capacity(ranges.len());
    let mut byte = 0usize;
    let mut unit = 0usize;
    for (range, replacement) in ranges.iter().zip(replacements) {
        unit += text.get(byte..range.start).map_or(0, utf16_len);
        let length = text.get(range.clone()).map_or(0, utf16_len);
        edits.push(json!({ "from": unit, "to": unit + length, "text": replacement }));
        unit += length;
        byte = range.end;
    }
    edits
}

fn merge(mut value: Value, extra: Value) -> Value {
    if let (Some(object), Value::Object(extra)) = (value.as_object_mut(), extra) {
        object.extend(extra);
    }
    value
}

/// Neue Blöcke aus LaTeX (Fragment-Import mit Einstellungen, Präambel und Gesamt-LaTeX des Dokuments).
fn import_blocks(
    latex: &str,
    settings: &DocumentSettings,
    view: &DocView,
) -> Result<(Vec<Value>, Vec<String>), RpcError> {
    let imported = latex_to_blocks(
        latex,
        settings,
        Some(view.preamble.as_str()),
        Some(view.latex.as_str()),
    )?;
    Ok((imported.blocks, imported.warnings))
}

fn apply_blocks(
    call: &Call<'_>,
    snapshot: &Snapshot,
    from: usize,
    delete_count: usize,
    blocks: Vec<Value>,
    warnings: Vec<String>,
) -> Outcome {
    let result = call.send(
        "applyBlocks",
        json!({
            "expectRevision": snapshot.revision,
            "from": from,
            "deleteCount": delete_count,
            "blocks": blocks,
        }),
        true,
    )?;
    Ok(merge(result, json!({ "warnings": warnings })))
}

/// Inhalt für `insertContent` (visuell): Text bleibt Text; LaTeX wird wie `insertSnippet` zu Knoten.
fn insert_content(
    params: &InsertTextParams,
    snapshot: &Snapshot,
    call: &Call<'_>,
    settings: &DocumentSettings,
) -> Result<Value, RpcError> {
    let (text, latex) = match (&params.text, &params.latex) {
        (Some(text), None) => (Some(text.as_str()), None),
        (None, Some(latex)) => (None, Some(latex.as_str())),
        _ => {
            return Err(RpcError::new(
                ErrorCode::InvalidParams,
                "Genau eines von „text“ und „latex“ angeben.",
            ))
        }
    };
    if let Some(text) = text.or(latex) {
        check_size(text)?;
    }
    if snapshot.is_code() {
        return Ok(json!({ "text": text.or(latex).unwrap_or_default() }));
    }
    let Some(latex) = latex else {
        return Ok(json!({ "text": text.unwrap_or_default() }));
    };
    let content = match params.kind {
        InsertKind::Math => {
            json!([{ "type": "mathBlock", "attrs": { "latex": latex, "numbered": false } }])
        }
        InsertKind::InlineMath => json!([{ "type": "inlineMath", "attrs": { "latex": latex } }]),
        InsertKind::Tikz => {
            let environment = if latex.contains("to[") {
                "circuitikz"
            } else {
                "tikzpicture"
            };
            json!([{ "type": "tikzBlock", "attrs": { "code": latex, "environment": environment, "options": "" } }])
        }
        InsertKind::Block => {
            let view = call.view(snapshot, settings)?;
            let (blocks, _) = import_blocks(latex, settings, &view)?;
            Value::Array(blocks)
        }
        InsertKind::Inline => {
            let view = call.view(snapshot, settings)?;
            let raw = json!([{ "type": "rawLatexInline", "attrs": { "latex": latex } }]);
            match import_blocks(latex, settings, &view) {
                Ok((blocks, _)) => match blocks.as_slice() {
                    [single] if single.get("type").and_then(Value::as_str) == Some("paragraph") => {
                        single
                            .get("content")
                            .cloned()
                            .unwrap_or(Value::Array(Vec::new()))
                    }
                    _ => raw,
                },
                Err(_) => raw,
            }
        }
    };
    Ok(json!({ "content": content }))
}

// ------------------------------------------------------------------ Add-on-Methoden

/// Führt eine Add-on-Methode `document.*` bzw. `selection.*` aus (A.4.3/A.4.4). Die Parameter
/// sollten vorher mit `addon_protocol::validate_incoming` geprüft sein; hier werden sie noch einmal
/// typisiert gelesen. Blockiert bis zur Antwort des Fensters (Frist 15 s; mit Dialog ohne Frist).
pub fn handle_document_method(
    bridge: &Bridge,
    port: &dyn WindowPort,
    caller: &Caller<'_>,
    method: &str,
    params: &Value,
) -> Outcome {
    let requested = params
        .get("window")
        .and_then(Value::as_str)
        .map(str::to_string);
    let label = bridge.choose_window(port, requested.as_deref())?;
    let call = Call {
        bridge,
        port,
        caller,
        label,
        addon_preamble: OnceLock::new(),
    };
    match method {
        "document.info" => document_info(&call, &parse::<WindowParams>(method, params)?),
        "document.get" => document_get(&call, &parse::<DocumentGetParams>(method, params)?),
        "document.find" => document_find(&call, &parse::<FindParams>(method, params)?),
        "selection.get" => selection_get(&call),
        "selection.set" => {
            let parsed: SelectionSetParams = parse(method, params)?;
            call.send(
                "select",
                json!({ "from": parsed.from, "to": parsed.to }),
                true,
            )
        }
        "selection.replace" | "document.insertText" => {
            let parsed: InsertTextParams = parse(method, params)?;
            // Inline/Block-LaTeX wird importiert und braucht dafür das Dokument (Präambel, Abkürzungen)
            let needs_doc = parsed.latex.is_some()
                && matches!(parsed.kind, InsertKind::Inline | InsertKind::Block);
            let snapshot = call.snapshot(needs_doc, false)?;
            check_revision(parsed.revision, &snapshot)?;
            let settings = DocumentSettings::from_value(&snapshot.settings);
            let mut payload = insert_content(&parsed, &snapshot, &call, &settings)?;
            if let Some(object) = payload.as_object_mut() {
                object.insert("expectRevision".into(), json!(snapshot.revision));
                // Der Inhalt passt nur zu dieser Ansicht (Knoten bzw. Code-Text)
                object.insert("mode".into(), json!(snapshot.mode));
                if method == "selection.replace" {
                    if let Some(selection) = &parsed.selection {
                        object.insert("selectionId".into(), json!(selection));
                    }
                }
            }
            call.send("insertContent", payload, true)
        }
        "document.replaceBlocks" => {
            let parsed: ReplaceBlocksParams = parse(method, params)?;
            let (snapshot, settings, view) = visual_view(&call, parsed.revision, false)?;
            block_range(parsed.from_block, parsed.to_block, view.block_count())?;
            let (mut blocks, warnings) = import_blocks(&parsed.latex, &settings, &view)?;
            inherit_leading_gap(children(&view.doc).get(parsed.from_block), &mut blocks);
            apply_blocks(
                &call,
                &snapshot,
                parsed.from_block,
                parsed.to_block - parsed.from_block + 1,
                blocks,
                warnings,
            )
        }
        "document.insertBlocks" => {
            let parsed: InsertBlocksParams = parse(method, params)?;
            let at_cursor = parsed.before == InsertBefore::Place(InsertPlace::Cursor);
            let (snapshot, settings, view) = visual_view(&call, parsed.revision, at_cursor)?;
            let count = view.block_count();
            let before = match parsed.before {
                InsertBefore::Index(index) if index <= count => index,
                InsertBefore::Index(index) => {
                    return Err(RpcError::new(
                        ErrorCode::NotFound,
                        format!("Block {index} gibt es nicht (das Dokument hat {count} Blöcke)."),
                    )
                    .with_data(json!({ "blockCount": count })))
                }
                InsertBefore::Place(InsertPlace::End) => count,
                InsertBefore::Place(InsertPlace::Cursor) => cursor_insert_index(&snapshot, count),
            };
            let (blocks, warnings) = import_blocks(&parsed.latex, &settings, &view)?;
            apply_blocks(&call, &snapshot, before, 0, blocks, warnings)
        }
        "document.deleteBlocks" => {
            let parsed: DeleteBlocksParams = parse(method, params)?;
            let (snapshot, _, view) = visual_view(&call, parsed.revision, false)?;
            block_range(parsed.from_block, parsed.to_block, view.block_count())?;
            apply_blocks(
                &call,
                &snapshot,
                parsed.from_block,
                parsed.to_block - parsed.from_block + 1,
                Vec::new(),
                Vec::new(),
            )
        }
        "document.editLatex" => edit_latex(&call, &parse::<EditLatexParams>(method, params)?),
        "document.replaceText" => replace_text(&call, &parse::<ReplaceTextParams>(method, params)?),
        "document.save" => call.send("save", json!({}), false),
        _ => Err(RpcError::new(
            ErrorCode::MethodNotFound,
            format!("„{}“ ist keine Dokument-Methode.", short(method)),
        )),
    }
}

fn visual_view(
    call: &Call<'_>,
    revision: Option<u64>,
    selection: bool,
) -> Result<(Snapshot, DocumentSettings, DocView), RpcError> {
    let snapshot = call.snapshot(true, selection)?;
    check_revision(revision, &snapshot)?;
    require_visual(&snapshot)?;
    let settings = DocumentSettings::from_value(&snapshot.settings);
    let view = call.view(&snapshot, &settings)?;
    Ok((snapshot, settings, view))
}

/// `before: "cursor"`: hinter dem Block der Schreibmarke, am Blockanfang davor.
fn cursor_insert_index(snapshot: &Snapshot, count: usize) -> usize {
    let selection = snapshot.selection.as_ref();
    let block = selection
        .and_then(|selection| selection.get("cursorBlock"))
        .and_then(Value::as_u64)
        .and_then(|block| usize::try_from(block).ok());
    let at_start = selection
        .and_then(|selection| selection.get("cursorAtBlockStart"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    match block {
        Some(block) if at_start => block.min(count),
        Some(block) => block.saturating_add(1).min(count),
        None => count,
    }
}

fn document_info(call: &Call<'_>, _params: &WindowParams) -> Outcome {
    let snapshot = call.snapshot(true, false)?;
    let settings = DocumentSettings::from_value(&snapshot.settings);
    let view = call.view(&snapshot, &settings)?;
    let analysis = analyze(&view.doc);
    let outline: Vec<Value> = analysis
        .outline
        .iter()
        .map(|entry| json!({ "block": entry.block_index, "level": entry.level, "title": entry.title }))
        .collect();
    Ok(json!({
        "window": call.label,
        "revision": snapshot.revision,
        "mode": snapshot.mode,
        "path": snapshot.path,
        "projectRoot": snapshot.project_root,
        "saved": snapshot.saved,
        "dirty": snapshot.dirty,
        "language": snapshot.settings.get("language").cloned().unwrap_or(Value::Null),
        "documentClass": snapshot.settings.get("documentClass").cloned().unwrap_or(Value::Null),
        "blockCount": view.block_count(),
        "wordCount": analysis.words,
        "outline": outline,
    }))
}

fn document_get(call: &Call<'_>, params: &DocumentGetParams) -> Outcome {
    let snapshot = call.snapshot(true, false)?;
    let settings = DocumentSettings::from_value(&snapshot.settings);
    let view = call.view(&snapshot, &settings)?;
    let count = view.block_count();
    let from = params.from_block.unwrap_or(0);
    let to = params
        .to_block
        .unwrap_or(count.saturating_sub(1))
        .min(count.saturating_sub(1));
    let in_range = |index: usize| count > 0 && index >= from && index <= to;
    let base = json!({ "revision": snapshot.revision, "mode": snapshot.mode });
    let extra = match params.format {
        GetFormat::Blocks => {
            let blocks: Vec<&crate::core::addon_api::BlockView> = view
                .blocks
                .blocks
                .iter()
                .filter(|block| in_range(block.index))
                .collect();
            json!({
                "format": view.blocks.format,
                "blocks": blocks,
                "preambleEnd": view.blocks.preamble_end,
                "blockLinesLocated": view.blocks.block_lines_located,
            })
        }
        GetFormat::Latex => json!({
            "latex": view.latex,
            "preambleEnd": view.blocks.preamble_end,
            "blockLines": view.block_lines(),
        }),
        GetFormat::Text => {
            let text: Vec<&str> = view
                .blocks
                .blocks
                .iter()
                .filter(|block| in_range(block.index))
                .map(|block| block.text.as_str())
                .collect();
            json!({ "text": text.join("\n\n") })
        }
        GetFormat::Internal => json!({
            "internal": view.doc,
            "note": "Internes Format ohne Kompatibilitätszusage.",
        }),
    };
    Ok(merge(base, extra))
}

fn find_options(params: &FindParams) -> FindOptions {
    FindOptions {
        query: params.query.clone(),
        regex: params.regex,
        case_sensitive: params.case_sensitive,
        whole_word: params.whole_word,
        limit: params.limit.unwrap_or(0),
    }
}

fn document_find(call: &Call<'_>, params: &FindParams) -> Outcome {
    let snapshot = call.snapshot(true, false)?;
    let options = find_options(params);
    let matches = if snapshot.is_code() {
        let code = snapshot.code.clone().unwrap_or_default();
        serde_json::to_value(find_in_code(&code, &options)?)
    } else {
        let doc = snapshot
            .doc
            .clone()
            .ok_or_else(|| internal("Das Fenster hat kein Dokument geliefert."))?;
        serde_json::to_value(find_in_blocks(&block_texts(&doc), &options)?)
    }
    .map_err(|error| internal(error.to_string()))?;
    Ok(json!({ "revision": snapshot.revision, "matches": matches }))
}

fn selection_get(call: &Call<'_>) -> Outcome {
    let snapshot = call.snapshot(false, true)?;
    let selection = snapshot
        .selection
        .clone()
        .ok_or_else(|| internal("Das Fenster hat keine Auswahl geliefert."))?;
    let text = selection
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let latex = if snapshot.is_code() {
        text.clone()
    } else {
        let settings = DocumentSettings::from_value(&snapshot.settings);
        match selection.get("slice") {
            Some(slice) if !children(slice).is_empty() => {
                call.body_latex(slice, &snapshot, &settings)
            }
            _ => String::new(),
        }
    };
    Ok(json!({
        "revision": snapshot.revision,
        "empty": selection.get("empty").and_then(Value::as_bool).unwrap_or(true),
        "text": text,
        "latex": latex,
        "from": selection.get("from").cloned().unwrap_or(Value::Null),
        "to": selection.get("to").cloned().unwrap_or(Value::Null),
        "selection": selection.get("selectionId").cloned().unwrap_or(Value::Null),
    }))
}

fn edit_latex(call: &Call<'_>, params: &EditLatexParams) -> Outcome {
    check_size(&params.new_text)?;
    let snapshot = call.snapshot(true, false)?;
    check_revision(params.revision, &snapshot)?;
    if snapshot.is_code() {
        let code = snapshot.code.clone().unwrap_or_default();
        let found = find_unique(&code, &params.old_text).map_err(|error| error.to_rpc())?;
        let edits = code_edits(&code, &[found], std::slice::from_ref(&params.new_text));
        return call.send(
            "editCode",
            json!({ "expectRevision": snapshot.revision, "edits": edits }),
            true,
        );
    }
    let settings = DocumentSettings::from_value(&snapshot.settings);
    let view = call.view(&snapshot, &settings)?;
    let located = locate_latex_edit(&view.latex, &view.block_lines(), &params.old_text)
        .map_err(|error| error.to_rpc())?;
    let edited = located
        .edited_block(&view.latex, &params.new_text)
        .ok_or_else(|| internal("Die Änderung ließ sich dem Block nicht zuordnen."))?;
    let (mut blocks, warnings) = import_blocks(&edited, &settings, &view)?;
    inherit_leading_gap(children(&view.doc).get(located.block), &mut blocks);
    let result = apply_blocks(call, &snapshot, located.block, 1, blocks, warnings)?;
    Ok(merge(
        result,
        json!({ "block": located.block, "line": located.line }),
    ))
}

fn replace_text(call: &Call<'_>, params: &ReplaceTextParams) -> Outcome {
    check_size(&params.replacement)?;
    let snapshot = call.snapshot(true, false)?;
    check_revision(params.revision, &snapshot)?;
    let options = FindOptions {
        query: params.query.clone(),
        regex: params.regex,
        case_sensitive: params.case_sensitive,
        whole_word: params.whole_word,
        limit: 0,
    };
    let limit = if params.all { MAX_FIND_LIMIT } else { 1 };
    let invalid = |reason: String| RpcError::new(ErrorCode::InvalidParams, reason);
    let nothing = || json!({ "revision": snapshot.revision, "replaced": 0, "skipped": 0 });
    let preview_for = |count: usize| {
        params
            .preview
            .unwrap_or(params.all && count > PREVIEW_ABOVE)
    };
    if snapshot.is_code() {
        let code = snapshot.code.clone().unwrap_or_default();
        let ranges = find_ranges(&code, &options, limit).map_err(invalid)?;
        if ranges.is_empty() {
            return Ok(nothing());
        }
        let texts =
            replacement_texts(&code, &options, &ranges, &params.replacement).map_err(invalid)?;
        let preview = preview_for(ranges.len());
        let mut payload = json!({
            "expectRevision": snapshot.revision,
            "edits": code_edits(&code, &ranges, &texts),
        });
        if preview {
            payload = merge(payload, json!({ "preview": { "count": ranges.len() } }));
        }
        let result = call.send("editCode", payload, !preview)?;
        return Ok(merge(
            result,
            json!({ "replaced": ranges.len(), "skipped": 0 }),
        ));
    }
    let doc = snapshot
        .doc
        .clone()
        .ok_or_else(|| internal("Das Fenster hat kein Dokument geliefert."))?;
    let mut ranges_out: Vec<Value> = Vec::new();
    for (block, text) in block_texts(&doc).iter().enumerate() {
        let remaining = limit.saturating_sub(ranges_out.len());
        if remaining == 0 {
            break;
        }
        let ranges = find_ranges(text, &options, remaining).map_err(invalid)?;
        let texts =
            replacement_texts(text, &options, &ranges, &params.replacement).map_err(invalid)?;
        for (range, replacement) in ranges.iter().zip(texts) {
            ranges_out.push(json!({
                "block": block,
                "offset": text.get(..range.start).map_or(0, utf16_len),
                "length": text.get(range.clone()).map_or(0, utf16_len),
                "text": replacement,
            }));
        }
    }
    if ranges_out.is_empty() {
        return Ok(nothing());
    }
    let preview = preview_for(ranges_out.len());
    let mut payload = Map::new();
    payload.insert("expectRevision".into(), json!(snapshot.revision));
    if preview {
        payload.insert("preview".into(), json!({ "count": ranges_out.len() }));
    }
    payload.insert("ranges".into(), Value::Array(ranges_out));
    call.send("replaceRanges", Value::Object(payload), !preview)
}

// ------------------------------------------------------------------ Tauri

/// Verbindung zu den echten Fenstern.
pub struct TauriPort {
    app: tauri::AppHandle,
}

impl TauriPort {
    pub fn new(app: tauri::AppHandle) -> Self {
        Self { app }
    }
}

impl WindowPort for TauriPort {
    fn windows(&self) -> Vec<WindowCandidate> {
        use tauri::Manager;
        let registry = self.app.state::<crate::fenster::Registry>();
        self.app
            .webview_windows()
            .into_keys()
            .map(|label| WindowCandidate {
                last_focus: registry.focus_of(&label),
                label,
            })
            .collect()
    }

    fn emit_request(&self, label: &str, envelope: &Value) -> Result<(), String> {
        use tauri::Emitter;
        self.app
            .emit_to(label, REQUEST_EVENT, envelope)
            .map_err(|error| error.to_string())
    }

    fn emit_cancel(&self, label: &str, request_id: &str) {
        use tauri::Emitter;
        let _ = self
            .app
            .emit_to(label, CANCEL_EVENT, json!({ "requestId": request_id }));
    }

    fn addon_preamble(&self) -> Vec<String> {
        crate::addon_dirs(&self.app)
            .map(|dirs| dirs.preamble())
            .unwrap_or_default()
    }
}

/// Antwort des Fensters auf eine `addon-request` (nur vom adressierten Fenster angenommen).
#[tauri::command]
pub async fn addon_respond(
    window: tauri::WebviewWindow,
    request_id: String,
    payload: Value,
) -> Result<(), String> {
    global().respond(window.label(), &request_id, &payload)
}

/// Das Fenster gibt eine eigene offene Anfrage auf (Ergebnis `Cancelled`).
#[tauri::command]
pub async fn addon_cancel(window: tauri::WebviewWindow, request_id: String) -> Result<(), String> {
    global().cancel_from_window(window.label(), &request_id)
}

/// `useAddonHost` meldet sich an (`ready = true`, auch nach Neuladen) bzw. ab.
#[tauri::command]
pub async fn addon_host_ready(window: tauri::WebviewWindow, ready: bool) {
    global().set_ready(window.label(), ready);
    super::host::window_ready(window.label(), ready);
}

/// Nur Entwicklung: eine Add-on-Methode ohne Add-on gegen das aufrufende Fenster auslösen
/// (Fensterabnahme per WebView2-Debugging, solange der Supervisor fehlt). In Release-Builds wirkungslos.
#[tauri::command]
pub async fn addon_dev_request(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    method: String,
    params: Option<Value>,
) -> Result<Value, Value> {
    #[cfg(debug_assertions)]
    {
        let label = window.label().to_string();
        tauri::async_runtime::spawn_blocking(move || {
            let mut params = params.unwrap_or_else(|| json!({}));
            if let Some(object) = params.as_object_mut() {
                object.entry("window").or_insert_with(|| json!(label));
            }
            let port = TauriPort::new(app);
            dev_call(global(), &port, &method, &params)
        })
        .await
        .map_err(|error| json!({ "code": "InternalError", "message": error.to_string() }))?
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = (app, window, method, params);
        Err(json!({ "code": "Unsupported", "message": "Nur in Entwicklungsversionen verfügbar." }))
    }
}

/// Prüfen wie für ein echtes Add-on (Methodentabelle) und ausführen; Fehler als `{code, message, data}`.
#[cfg(debug_assertions)]
fn dev_call(
    bridge: &Bridge,
    port: &dyn WindowPort,
    method: &str,
    params: &Value,
) -> Result<Value, Value> {
    use crate::core::addon_protocol::{
        is_document_method, validate_incoming, Id, Message, Receiver,
    };
    let to_json = |error: RpcError| {
        json!({
            "code": error.known_code().map_or("InternalError", ErrorCode::name),
            "message": error.message,
            "data": error.data,
        })
    };
    if !is_document_method(method) {
        return Err(to_json(RpcError::new(
            ErrorCode::MethodNotFound,
            "Nur document.* und selection.* sind über die Brücke prüfbar.",
        )));
    }
    let message = Message::request(Id::Num(0), method, params.clone());
    validate_incoming(Receiver::Host, &message, true).map_err(|error| to_json(error.error))?;
    let caller = Caller {
        addon_id: "dev-test",
        addon_name: "Testaufruf",
        origin: None,
    };
    handle_document_method(bridge, port, &caller, method, params).map_err(to_json)
}

// ------------------------------------------------------------------ Tests

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use std::sync::{Arc, Weak};
    use std::thread;

    type Script = dyn Fn(&str, &str, &Value) -> Option<Value> + Send + Sync;

    /// Attrappe: Fenster, gesendete Anfragen, Abbrüche; `script` antwortet (Methode, Label, Parameter)
    /// → `Some(payload)` sofort aus einem eigenen Thread, `None` = schweigt.
    struct FakePort {
        bridge: Weak<Bridge>,
        windows: Mutex<Vec<WindowCandidate>>,
        sent: Mutex<Vec<(String, Value)>>,
        cancels: Mutex<Vec<String>>,
        script: Box<Script>,
    }

    impl FakePort {
        fn new(bridge: &Arc<Bridge>, labels: &[(&str, u64)], script: Box<Script>) -> Self {
            Self {
                bridge: Arc::downgrade(bridge),
                windows: Mutex::new(
                    labels
                        .iter()
                        .map(|(label, focus)| WindowCandidate {
                            label: label.to_string(),
                            last_focus: *focus,
                        })
                        .collect(),
                ),
                sent: Mutex::new(Vec::new()),
                cancels: Mutex::new(Vec::new()),
                script,
            }
        }

        fn sent_methods(&self) -> Vec<String> {
            self.sent
                .lock()
                .unwrap()
                .iter()
                .map(|(_, envelope)| envelope["method"].as_str().unwrap().to_string())
                .collect()
        }

        fn last(&self, method: &str) -> Value {
            self.sent
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|(_, envelope)| envelope["method"] == method)
                .map(|(_, envelope)| envelope.clone())
                .unwrap_or_else(|| panic!("{method} nicht gesendet"))
        }
    }

    impl WindowPort for FakePort {
        fn windows(&self) -> Vec<WindowCandidate> {
            self.windows.lock().unwrap().clone()
        }

        fn emit_request(&self, label: &str, envelope: &Value) -> Result<(), String> {
            self.sent
                .lock()
                .unwrap()
                .push((label.to_string(), envelope.clone()));
            let method = envelope["method"].as_str().unwrap_or_default().to_string();
            if let Some(payload) = (self.script)(&method, label, &envelope["params"]) {
                let bridge = self.bridge.upgrade().unwrap();
                let id = envelope["requestId"].as_str().unwrap().to_string();
                let label = label.to_string();
                thread::spawn(move || {
                    let _ = bridge.respond(&label, &id, &payload);
                });
            }
            Ok(())
        }

        fn emit_cancel(&self, _label: &str, request_id: &str) {
            self.cancels.lock().unwrap().push(request_id.to_string());
        }
    }

    const CALLER: Caller<'static> = Caller {
        addon_id: "test",
        addon_name: "Test-Add-on",
        origin: None,
    };

    fn silent() -> Box<Script> {
        Box::new(|_, _, _| None)
    }

    fn ok(result: Value) -> Option<Value> {
        Some(json!({ "ok": true, "result": result }))
    }

    fn bridge_with(timeout_ms: u64) -> Arc<Bridge> {
        Arc::new(Bridge::with_timeout(Duration::from_millis(timeout_ms)))
    }

    // ---------------------------------------------------------------- Brücke

    #[test]
    fn timeout_ends_request_and_sends_cancel() {
        let bridge = bridge_with(150);
        let port = FakePort::new(&bridge, &[("main", 1)], silent());
        bridge.set_ready("main", true);
        let started = std::time::Instant::now();
        let error = bridge
            .request_to(&port, &CALLER, "main", "snapshot", json!({}), true)
            .unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::Timeout));
        assert!(started.elapsed() >= Duration::from_millis(140));
        assert_eq!(bridge.pending_count("test"), 0);
        let envelope = port.last("snapshot");
        assert_eq!(
            port.cancels.lock().unwrap().as_slice(),
            [envelope["requestId"].as_str().unwrap()]
        );
        // Frist im Umschlag: vor dem Rust-Ende (Sicherheitsabstand)
        let deadline = envelope["deadline"].as_u64().unwrap();
        assert!(deadline > 0 && deadline <= epoch_ms(Duration::ZERO) + 150);
        // späte Antwort wird verworfen
        assert!(bridge
            .respond(
                "main",
                envelope["requestId"].as_str().unwrap(),
                &json!({"ok": true})
            )
            .is_err());
    }

    #[test]
    fn answer_only_from_addressed_window() {
        let bridge = bridge_with(2000);
        let port = FakePort::new(&bridge, &[("main", 1), ("dok-1", 2)], silent());
        bridge.set_ready("main", true);
        bridge.set_ready("dok-1", true);
        let ticket = bridge
            .begin(&port, &CALLER, "dok-1", "snapshot", json!({}), true)
            .unwrap();
        let id = ticket.id.clone();
        let wrong = bridge.respond("main", &id, &json!({"ok": true, "result": 1}));
        assert!(wrong.unwrap_err().contains("nicht vom angefragten Fenster"));
        assert_eq!(bridge.pending_count("test"), 1, "bleibt offen");
        bridge
            .respond("dok-1", &id, &json!({"ok": true, "result": 7}))
            .unwrap();
        assert_eq!(bridge.wait(&port, ticket).unwrap(), json!(7));
        // Abbruch durch ein fremdes Fenster ebenso abgelehnt
        let ticket = bridge
            .begin(&port, &CALLER, "dok-1", "snapshot", json!({}), true)
            .unwrap();
        assert!(bridge.cancel_from_window("main", &ticket.id).is_err());
        bridge.cancel_from_window("dok-1", &ticket.id).unwrap();
        assert_eq!(
            bridge.wait(&port, ticket).unwrap_err().known_code(),
            Some(ErrorCode::Cancelled)
        );
    }

    #[test]
    fn window_close_ends_open_requests() {
        let bridge = bridge_with(5000);
        let port = FakePort::new(&bridge, &[("main", 1), ("dok-1", 2)], silent());
        bridge.set_ready("main", true);
        bridge.set_ready("dok-1", true);
        let closing = bridge
            .begin(&port, &CALLER, "dok-1", "save", json!({}), false)
            .unwrap();
        let other = bridge
            .begin(&port, &CALLER, "main", "snapshot", json!({}), true)
            .unwrap();
        let waiter = {
            let bridge = Arc::clone(&bridge);
            let port = FakePort::new(&bridge, &[], silent());
            thread::spawn(move || bridge.wait(&port, closing))
        };
        thread::sleep(Duration::from_millis(30));
        assert_eq!(bridge.window_closed("dok-1"), 1);
        let error = waiter.join().unwrap().unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::WindowClosed));
        assert!(!bridge.is_ready("dok-1"));
        assert_eq!(bridge.pending_count("test"), 1, "Anfrage an main bleibt");
        bridge.cancel(&port, &other.id);
        // Danach: genanntes Fenster ist nicht mehr bereit
        port.windows.lock().unwrap().retain(|w| w.label != "dok-1");
        let error = bridge.choose_window(&port, Some("dok-1")).unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::NoDocumentWindow));
        assert_eq!(error.data.unwrap()["retry"], false);
    }

    #[test]
    fn reload_ends_requests_with_retry() {
        let bridge = bridge_with(5000);
        let port = FakePort::new(&bridge, &[("main", 1)], silent());
        bridge.set_ready("main", true);
        let ticket = bridge
            .begin(&port, &CALLER, "main", "snapshot", json!({}), true)
            .unwrap();
        bridge.set_ready("main", true); // Seite neu geladen
        let error = bridge.wait(&port, ticket).unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::NoDocumentWindow));
        assert_eq!(error.data.unwrap()["retry"], true);
        assert!(bridge.is_ready("main"));
    }

    #[test]
    fn busy_above_limit_without_sending() {
        let bridge = bridge_with(5000);
        let port = FakePort::new(&bridge, &[("main", 1)], silent());
        bridge.set_ready("main", true);
        let tickets: Vec<Ticket> = (0..MAX_PENDING_PER_ADDON)
            .map(|_| {
                bridge
                    .begin(&port, &CALLER, "main", "snapshot", json!({}), true)
                    .unwrap()
            })
            .collect();
        let error = bridge
            .begin(&port, &CALLER, "main", "snapshot", json!({}), true)
            .err()
            .unwrap();
        assert_eq!(error.known_code(), Some(ErrorCode::Busy));
        assert_eq!(port.sent.lock().unwrap().len(), MAX_PENDING_PER_ADDON);
        // anderes Add-on ist nicht betroffen
        let other = Caller {
            addon_id: "anderes",
            addon_name: "Anderes",
            origin: None,
        };
        assert!(bridge
            .begin(&port, &other, "main", "snapshot", json!({}), true)
            .is_ok());
        assert_eq!(bridge.cancel_addon(&port, "test"), MAX_PENDING_PER_ADDON);
        for ticket in tickets {
            assert_eq!(
                bridge.wait(&port, ticket).unwrap_err().known_code(),
                Some(ErrorCode::Cancelled)
            );
        }
    }

    #[test]
    fn cancel_request_of_the_addon_ends_its_window_requests_only() {
        let bridge = bridge_with(5000);
        let port = FakePort::new(&bridge, &[("main", 1)], silent());
        bridge.set_ready("main", true);
        let seven = Id::Num(7);
        let eight = Id::Str("acht".into());
        let caller = |id: &'static Id| Caller {
            addon_id: "test",
            addon_name: "Test",
            origin: Some(id),
        };
        let seven: &'static Id = Box::leak(Box::new(seven));
        let eight: &'static Id = Box::leak(Box::new(eight));
        // Nicht laufend → nichts zu tun
        assert!(!bridge.cancel_origin(&port, "test", seven));
        let guard7 = bridge.enter_origin("test", seven);
        let guard8 = bridge.enter_origin("test", eight);
        let dialog = bridge
            .begin(&port, &caller(seven), "main", "uiDialog", json!({}), false)
            .unwrap();
        let other = bridge
            .begin(&port, &caller(eight), "main", "snapshot", json!({}), true)
            .unwrap();
        let dialog_id = dialog.id.clone();
        assert!(bridge.cancel_origin(&port, "test", seven));
        assert_eq!(
            bridge.wait(&port, dialog).unwrap_err().known_code(),
            Some(ErrorCode::Cancelled)
        );
        // Das Fenster bekam „addon-cancel“ (Dialog schließt), die andere Anfrage läuft weiter
        assert_eq!(*port.cancels.lock().unwrap(), vec![dialog_id]);
        assert_eq!(bridge.pending_count("test"), 1);
        // Weitere Fenster-Anfragen derselben Add-on-Anfrage werden nicht mehr gesendet
        let sent = port.sent.lock().unwrap().len();
        let error = bridge
            .begin(
                &port,
                &caller(seven),
                "main",
                "applyBlocks",
                json!({}),
                true,
            )
            .err()
            .unwrap();
        assert_eq!(error.known_code(), Some(ErrorCode::Cancelled));
        assert_eq!(port.sent.lock().unwrap().len(), sent);
        assert!(bridge.origin_cancelled("test", seven));
        // Ende der Add-on-Anfrage räumt auf
        drop(guard7);
        assert!(!bridge.origin_cancelled("test", seven));
        bridge.cancel(&port, &other.id);
        drop(guard8);
        assert_eq!(bridge.pending_count("test"), 0);
    }

    #[test]
    fn window_choice_follows_focus_and_readiness() {
        let bridge = bridge_with(1000);
        let port = FakePort::new(
            &bridge,
            &[("main", 5), ("dok-1", 9), ("dok-2", 7)],
            silent(),
        );
        let error = bridge.choose_window(&port, None).unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::NoDocumentWindow));
        assert_eq!(
            error.data.unwrap()["retry"],
            true,
            "Fenster da, nicht bereit"
        );
        bridge.set_ready("main", true);
        bridge.set_ready("dok-2", true);
        assert_eq!(bridge.choose_window(&port, None).unwrap(), "dok-2");
        assert_eq!(bridge.choose_window(&port, Some("main")).unwrap(), "main");
        let error = bridge.choose_window(&port, Some("dok-1")).unwrap_err();
        assert_eq!(error.data.unwrap()["retry"], true);
        let empty = FakePort::new(&bridge, &[], silent());
        let error = bridge.choose_window(&empty, None).unwrap_err();
        assert_eq!(error.data.unwrap()["retry"], false);
    }

    #[test]
    fn payload_errors_map_to_codes() {
        let conflict = parse_payload(
            &json!({"ok": false, "error": {"code": "RevisionConflict", "message": "x", "data": {"revision": 9}}}),
        );
        let conflict = conflict.unwrap_err();
        assert_eq!(conflict.known_code(), Some(ErrorCode::RevisionConflict));
        assert_eq!(conflict.data.unwrap()["revision"], 9);
        let numeric = parse_payload(&json!({"ok": false, "error": {"code": -32021}})).unwrap_err();
        assert_eq!(numeric.known_code(), Some(ErrorCode::Timeout));
        let unknown =
            parse_payload(&json!({"ok": false, "error": {"code": "Quatsch"}})).unwrap_err();
        assert_eq!(unknown.known_code(), Some(ErrorCode::InternalError));
        assert!(parse_payload(&json!({"result": 1})).is_err());
        assert_eq!(parse_payload(&json!({"ok": true})).unwrap(), Value::Null);
    }

    // ---------------------------------------------------------------- Add-on-Methoden

    const SOURCE: &str = "\\documentclass{article}\n\\begin{document}\n\\section{Einleitung}\n\nHallo Welt, schöne Welt.\n\nZweiter Absatz mit 😀 Wort.\n\\end{document}\n";

    fn imported() -> Value {
        import_latex(SOURCE, &DocumentSettings::default()).doc
    }

    /// Fenster-Attrappe mit festem Dokument; ändernde Primitive bekommen Revision + 1.
    fn document_window(mode: &'static str, revision: u64) -> Box<Script> {
        Box::new(move |method, _, params| match method {
            "snapshot" => ok(json!({
                "revision": revision,
                "mode": mode,
                "slidesOpen": false,
                "saved": true,
                "dirty": false,
                "path": "C:/x/a.tex",
                "settings": {"language": "de"},
                "code": SOURCE,
                "doc": if params["doc"] == true { imported() } else { Value::Null },
                "selection": if params["selection"] == true {
                    json!({"empty": false, "from": {"block": 1, "offset": 0}, "to": {"block": 1, "offset": 5},
                           "text": "Hallo", "selectionId": "s-1", "cursorBlock": 1, "cursorAtBlockStart": false,
                           "slice": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "Hallo", "marks": [{"type": "bold"}]}]}]}})
                } else { Value::Null },
            })),
            "applyBlocks" | "insertContent" | "editCode" | "replaceRanges" => {
                if params["expectRevision"] != revision {
                    Some(
                        json!({"ok": false, "error": {"code": "RevisionConflict", "message": "geändert", "data": {"revision": revision + 1}}}),
                    )
                } else {
                    ok(json!({"revision": revision + 1}))
                }
            }
            "select" | "save" => ok(json!({})),
            _ => None,
        })
    }

    fn setup(mode: &'static str, revision: u64) -> (Arc<Bridge>, FakePort) {
        let bridge = bridge_with(3000);
        let port = FakePort::new(&bridge, &[("main", 1)], document_window(mode, revision));
        bridge.set_ready("main", true);
        (bridge, port)
    }

    fn run(bridge: &Bridge, port: &FakePort, method: &str, params: Value) -> Outcome {
        handle_document_method(bridge, port, &CALLER, method, &params)
    }

    #[test]
    fn revision_conflict_in_rust_sends_nothing_changing() {
        let (bridge, port) = setup("visual", 5);
        let error = run(
            &bridge,
            &port,
            "document.editLatex",
            json!({"oldText": "Hallo", "newText": "Hi", "revision": 3}),
        )
        .unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::RevisionConflict));
        assert_eq!(error.data.unwrap()["revision"], 5);
        assert_eq!(port.sent_methods(), ["snapshot"]);
        // passende Revision → genau ein Anwenden
        let result = run(
            &bridge,
            &port,
            "document.editLatex",
            json!({"oldText": "schöne", "newText": "runde", "revision": 5}),
        )
        .unwrap();
        assert_eq!(result["revision"], 6);
        assert_eq!(result["block"], 1);
        assert_eq!(port.sent_methods(), ["snapshot", "snapshot", "applyBlocks"]);
    }

    #[test]
    fn edit_latex_visual_replaces_one_block_with_source() {
        let (bridge, port) = setup("visual", 2);
        run(
            &bridge,
            &port,
            "document.editLatex",
            json!({"oldText": "schöne Welt", "newText": "runde Welt"}),
        )
        .unwrap();
        let params = &port.last("applyBlocks")["params"];
        assert_eq!(params["from"], 1);
        assert_eq!(params["deleteCount"], 1);
        assert_eq!(params["expectRevision"], 2);
        let blocks = params["blocks"].as_array().unwrap();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0]["type"], "paragraph");
        let text: String = blocks[0]["content"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|node| node["text"].as_str())
            .collect();
        assert_eq!(text, "Hallo Welt, runde Welt.");
        // über Blockgrenzen / Präambel
        let error = run(
            &bridge,
            &port,
            "document.editLatex",
            json!({"oldText": "Welt.\n\nZweiter", "newText": "x"}),
        )
        .unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::SpansBlocks));
        let error = run(
            &bridge,
            &port,
            "document.editLatex",
            json!({"oldText": "documentclass", "newText": "x"}),
        )
        .unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::SpansBlocks));
        let error = run(
            &bridge,
            &port,
            "document.editLatex",
            json!({"oldText": "Welt", "newText": "x"}),
        )
        .unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::Ambiguous));
    }

    #[test]
    fn edit_latex_code_view_uses_utf16_offsets() {
        let (bridge, port) = setup("code", 4);
        run(
            &bridge,
            &port,
            "document.editLatex",
            json!({"oldText": "Wort", "newText": "Satz"}),
        )
        .unwrap();
        let params = &port.last("editCode")["params"];
        let edit = &params["edits"][0];
        let start = SOURCE.find("Wort").unwrap();
        let expected = SOURCE[..start].encode_utf16().count();
        assert_eq!(edit["from"], expected);
        assert_eq!(edit["to"], expected + 4);
        assert_eq!(edit["text"], "Satz");
        assert_eq!(params["expectRevision"], 4);
    }

    #[test]
    fn block_methods_only_in_visual_view() {
        let (bridge, port) = setup("code", 1);
        for (method, params) in [
            (
                "document.replaceBlocks",
                json!({"fromBlock": 0, "toBlock": 0, "latex": "x"}),
            ),
            (
                "document.insertBlocks",
                json!({"before": "end", "latex": "x"}),
            ),
            (
                "document.deleteBlocks",
                json!({"fromBlock": 0, "toBlock": 0}),
            ),
        ] {
            let error = run(&bridge, &port, method, params).unwrap_err();
            assert_eq!(error.known_code(), Some(ErrorCode::WrongMode), "{method}");
            assert_eq!(error.data.unwrap()["mode"], "code");
        }
        assert!(!port
            .sent_methods()
            .iter()
            .any(|method| method == "applyBlocks"));
    }

    #[test]
    fn replace_insert_delete_blocks() {
        let (bridge, port) = setup("visual", 1);
        let result = run(
            &bridge,
            &port,
            "document.replaceBlocks",
            json!({"fromBlock": 1, "toBlock": 2, "latex": "Erster.\n\nZweiter.\n\nDritter.\n"}),
        )
        .unwrap();
        assert_eq!(result["revision"], 2);
        let params = &port.last("applyBlocks")["params"];
        assert_eq!(
            (params["from"].clone(), params["deleteCount"].clone()),
            (json!(1), json!(2))
        );
        assert_eq!(params["blocks"].as_array().unwrap().len(), 3);
        let error = run(
            &bridge,
            &port,
            "document.replaceBlocks",
            json!({"fromBlock": 1, "toBlock": 9, "latex": "x"}),
        )
        .unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::NotFound));
        run(
            &bridge,
            &port,
            "document.insertBlocks",
            json!({"before": "cursor", "latex": "\\section{Neu}\n"}),
        )
        .unwrap();
        assert_eq!(
            port.last("applyBlocks")["params"]["from"],
            2,
            "hinter dem Block der Schreibmarke"
        );
        run(
            &bridge,
            &port,
            "document.insertBlocks",
            json!({"before": "end", "latex": "Ende.\n"}),
        )
        .unwrap();
        assert_eq!(port.last("applyBlocks")["params"]["from"], 3);
        let error = run(
            &bridge,
            &port,
            "document.insertBlocks",
            json!({"before": 4, "latex": "x"}),
        )
        .unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::NotFound));
        run(
            &bridge,
            &port,
            "document.deleteBlocks",
            json!({"fromBlock": 0, "toBlock": 0}),
        )
        .unwrap();
        let params = &port.last("applyBlocks")["params"];
        assert_eq!(params["blocks"], json!([]));
        assert_eq!(params["deleteCount"], 1);
        let error = run(
            &bridge,
            &port,
            "document.replaceBlocks",
            json!({"fromBlock": 0, "toBlock": 0, "latex": "\\begin{document}"}),
        )
        .unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::ImportFailed));
    }

    #[test]
    fn reading_methods() {
        let (bridge, port) = setup("visual", 3);
        let blocks = run(&bridge, &port, "document.get", json!({})).unwrap();
        assert_eq!(blocks["revision"], 3);
        assert_eq!(blocks["format"], 1);
        let list = blocks["blocks"].as_array().unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0]["type"], "heading");
        assert_eq!(list[1]["exact"], true);
        assert_eq!(list[1]["latex"], "Hallo Welt, schöne Welt.\n");
        let part = run(
            &bridge,
            &port,
            "document.get",
            json!({"fromBlock": 1, "toBlock": 1, "format": "text"}),
        )
        .unwrap();
        assert_eq!(part["text"], "Hallo Welt, schöne Welt.");
        let latex = run(&bridge, &port, "document.get", json!({"format": "latex"})).unwrap();
        assert_eq!(latex["latex"], SOURCE);
        assert_eq!(latex["preambleEnd"], 2);
        let info = run(&bridge, &port, "document.info", json!({})).unwrap();
        assert_eq!(info["window"], "main");
        assert_eq!(info["blockCount"], 3);
        assert_eq!(info["outline"][0]["title"], "Einleitung");
        assert_eq!(info["language"], "de");
        let found = run(&bridge, &port, "document.find", json!({"query": "welt"})).unwrap();
        assert_eq!(found["matches"].as_array().unwrap().len(), 2);
        assert_eq!(found["matches"][0]["block"], 1);
        let selection = run(&bridge, &port, "selection.get", json!({})).unwrap();
        assert_eq!(selection["text"], "Hallo");
        assert_eq!(selection["selection"], "s-1");
        assert!(
            selection["latex"]
                .as_str()
                .unwrap()
                .contains("\\textbf{Hallo}"),
            "{}",
            selection["latex"]
        );
        run(
            &bridge,
            &port,
            "selection.set",
            json!({"from": {"block": 1, "offset": 2}}),
        )
        .unwrap();
        assert_eq!(
            port.last("select")["params"]["from"],
            json!({"block": 1, "offset": 2})
        );
    }

    #[test]
    fn insert_text_builds_content() {
        let (bridge, port) = setup("visual", 1);
        run(
            &bridge,
            &port,
            "document.insertText",
            json!({"latex": "\\textbf{fett}", "kind": "inline"}),
        )
        .unwrap();
        let content = &port.last("insertContent")["params"]["content"];
        assert_eq!(content[0]["type"], "text");
        assert_eq!(content[0]["marks"][0]["type"], "bold");
        run(
            &bridge,
            &port,
            "document.insertText",
            json!({"latex": "x^2", "kind": "inlineMath"}),
        )
        .unwrap();
        assert_eq!(
            port.last("insertContent")["params"]["content"][0]["type"],
            "inlineMath"
        );
        run(
            &bridge,
            &port,
            "selection.replace",
            json!({"text": "neu", "selection": "s-1"}),
        )
        .unwrap();
        let params = &port.last("insertContent")["params"];
        assert_eq!(params["text"], "neu");
        assert_eq!(params["selectionId"], "s-1");
        assert_eq!(params["expectRevision"], 1);
        let error = run(
            &bridge,
            &port,
            "document.insertText",
            json!({"text": "a", "latex": "b"}),
        )
        .unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::InvalidParams));
        // Code-Ansicht: LaTeX bleibt Text
        let (bridge, port) = setup("code", 1);
        run(
            &bridge,
            &port,
            "document.insertText",
            json!({"latex": "\\emph{x}"}),
        )
        .unwrap();
        assert_eq!(port.last("insertContent")["params"]["text"], "\\emph{x}");
    }

    #[test]
    fn replace_text_ranges_and_preview() {
        let (bridge, port) = setup("visual", 1);
        let result = run(
            &bridge,
            &port,
            "document.replaceText",
            json!({"query": "Welt", "replacement": "Erde", "all": true, "caseSensitive": true}),
        )
        .unwrap();
        assert_eq!(result["revision"], 2);
        let envelope = port.last("replaceRanges");
        let ranges = envelope["params"]["ranges"].as_array().unwrap();
        assert_eq!(ranges.len(), 2);
        assert_eq!(
            ranges[0],
            json!({"block": 1, "offset": 6, "length": 4, "text": "Erde"})
        );
        assert!(envelope["deadline"].is_u64(), "ohne Vorschau mit Frist");
        assert!(envelope["params"].get("preview").is_none());
        // Vorschau erzwungen → keine Frist
        run(
            &bridge,
            &port,
            "document.replaceText",
            json!({"query": "Welt", "replacement": "Erde", "all": true, "preview": true}),
        )
        .unwrap();
        let envelope = port.last("replaceRanges");
        assert!(envelope["deadline"].is_null());
        assert_eq!(envelope["params"]["preview"]["count"], 2);
        // nur der erste Treffer
        run(
            &bridge,
            &port,
            "document.replaceText",
            json!({"query": "Welt", "replacement": "Erde"}),
        )
        .unwrap();
        assert_eq!(
            port.last("replaceRanges")["params"]["ranges"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        // nichts gefunden → keine Anfrage
        let before = port.sent.lock().unwrap().len();
        let result = run(
            &bridge,
            &port,
            "document.replaceText",
            json!({"query": "Mond", "replacement": "x", "all": true}),
        )
        .unwrap();
        assert_eq!(result["replaced"], 0);
        assert_eq!(
            port.sent.lock().unwrap().len(),
            before + 1,
            "nur die Momentaufnahme"
        );
        // Code-Ansicht mit regulärem Ausdruck
        let (bridge, port) = setup("code", 1);
        run(
            &bridge,
            &port,
            "document.replaceText",
            json!({"query": "(\\w+) Welt", "replacement": "Welt $1", "regex": true, "all": true}),
        )
        .unwrap();
        let edits = port.last("editCode")["params"]["edits"].clone();
        assert_eq!(edits.as_array().unwrap().len(), 2);
        assert_eq!(edits[0]["text"], "Welt Hallo");
    }

    #[test]
    fn slides_open_is_unsupported() {
        let bridge = bridge_with(2000);
        let port = FakePort::new(
            &bridge,
            &[("main", 1)],
            Box::new(|method, _, _| {
                (method == "snapshot").then(|| json!({"ok": true, "result": {"revision": 1, "mode": "visual", "slidesOpen": true}}))
            }),
        );
        bridge.set_ready("main", true);
        let error = run(&bridge, &port, "document.get", json!({})).unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::Unsupported));
    }

    #[test]
    fn window_revision_conflict_passes_through() {
        let bridge = bridge_with(2000);
        // Fenster meldet Revision 1 in der Momentaufnahme, hat beim Anwenden aber schon 2
        let port = FakePort::new(
            &bridge,
            &[("main", 1)],
            Box::new(|method, _, params| match method {
                "snapshot" => ok(
                    json!({"revision": 1, "mode": "visual", "doc": if params["doc"] == true { imported() } else { Value::Null }, "code": SOURCE}),
                ),
                _ => Some(
                    json!({"ok": false, "error": {"code": "RevisionConflict", "message": "geändert", "data": {"revision": 2}}}),
                ),
            }),
        );
        bridge.set_ready("main", true);
        let error = run(
            &bridge,
            &port,
            "document.deleteBlocks",
            json!({"fromBlock": 0, "toBlock": 0}),
        )
        .unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::RevisionConflict));
        assert_eq!(error.data.unwrap()["revision"], 2);
    }

    #[test]
    fn code_edits_convert_byte_ranges() {
        let text = "ä😀b ä😀b";
        let ranges = vec![2..6, 10..14];
        let edits = code_edits(text, &ranges, &["X".into(), "Y".into()]);
        assert_eq!(edits[0], json!({"from": 1, "to": 3, "text": "X"}));
        assert_eq!(edits[1], json!({"from": 6, "to": 8, "text": "Y"}));
    }
}
