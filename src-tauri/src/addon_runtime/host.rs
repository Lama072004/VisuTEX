//! Host-API der Code-Add-ons jenseits der eingebauten Methoden (Plan R1, A.4.3–A.4.7; AD-9/AD-10).
//!
//! [`Host`] ist das [`HostDispatch`] der App (eingesteckt mit [`install`] über
//! `app::set_host_dispatch`). Jede Anfrage kommt auf einem eigenen Thread des Supervisors und darf
//! blockieren:
//!
//! - `document.*`/`selection.*` → `bridge::handle_document_method` (AD-7),
//! - `compile.run`/`compile.messages` → Fenster-Primitive `compile`/`compileMessages` (gleicher Weg wie
//!   der Kompilieren-Knopf; Shell-Escape und Online-Nachladen sind dort nicht beeinflussbar),
//! - `project.*` → Fenster-Primitiv `projectInfo` (Projektordner, Hauptdokument), dann
//!   [`super::project::Project`] (Pfadprüfung `core::addon_api::project_path`),
//! - `ui.notify` / `ui.message` / `ui.input` / `ui.confirm` → Fenster-Primitive `uiNotify`/`uiDialog`
//!   (Dialoge ohne Frist, höchstens **einer** je Add-on, Name und Symbol des Add-ons immer sichtbar,
//!   nur Text; Prozessende und `$/cancelRequest` schließen ihn über `addon-cancel`),
//! - `ui.statusItem` / `ui.removeStatusItem` / `ui.progress` → Liste in Rust (≤ 3 je Add-on und Art),
//!   an alle Fenster als Ereignis [`UI_EVENT`]; verschwindet beim Prozessende,
//! - `settings.get`/`settings.set` → [`super::settings`].
//!
//! `$/cancelRequest` bildet die Add-on-Anfrage-ID über `Bridge::cancel_origin` auf die zugehörigen
//! Fenster-Anfragen ab. `commands.register/unregister` beantwortet der Supervisor selbst; hier wird
//! nur die Änderung an die Fenster gemeldet ([`COMMANDS_EVENT`]). Testbar ohne Tauri über [`HostEnv`].
//! Panikfrei.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::bridge::{global, handle_document_method, Bridge, Caller, TauriPort, WindowPort};
use super::dispatch::{unsupported, HostDispatch, ReplySender, Request, RequestContext};
use super::project::Project;
use super::supervisor::AddonDefinition;
use crate::core::addon::{check_setting_value, validate_setting, SettingSpec};
use crate::core::addon_protocol::{
    is_document_method, CompileRunParams, ErrorCode, Id, IdParams, ProjectListParams,
    ProjectReadParams, ProjectRenameParams, ProjectWriteParams, RpcError, SettingsGetParams,
    SettingsSetParams, UiConfirmParams, UiInputParams, UiLevel, UiMessageParams, UiNotifyParams,
    UiProgressParams, UiStatusItemParams, WindowParams,
};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

/// Tauri-Ereignis an alle Fenster: Statuszeilen-Einträge und Fortschritt aller Add-ons (Nutzlast:
/// vollständige Liste [`UiItem`]).
pub const UI_EVENT: &str = "addon-ui";
/// Tauri-Ereignis an alle Fenster: dynamische Befehle eines Add-ons (`{addonId, commands}`, AD-8).
pub const COMMANDS_EVENT: &str = "addon-commands";
/// Höchstzahl Statuszeilen-Einträge bzw. Fortschrittszeilen je Add-on (A.4.7).
pub const MAX_ITEMS_PER_KIND: usize = 3;

type Outcome = Result<Value, RpcError>;

fn rpc(code: ErrorCode, text: impl Into<String>) -> RpcError {
    RpcError::new(code, text)
}

fn parse<T: DeserializeOwned>(method: &str, params: &Value) -> Result<T, RpcError> {
    serde_json::from_value(params.clone()).map_err(|error| {
        rpc(
            ErrorCode::InvalidParams,
            format!("Ungültige Parameter für „{method}“: {error}"),
        )
    })
}

/// Text ohne Steuerzeichen (außer Zeilenumbruch/Tab) – Add-on-Texte werden nur als Text gezeigt.
fn plain(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .take(max)
        .collect()
}

fn one_line(text: &str, max: usize) -> String {
    plain(&text.replace(['\r', '\n', '\t'], " "), max)
        .trim()
        .to_string()
}

// ------------------------------------------------------------------ Umgebung

/// Was der Host von der App braucht (in der App [`TauriEnv`], im Test eine Attrappe).
pub trait HostEnv: Send + Sync {
    /// Zugang zu den Fenstern (Brücke).
    fn port(&self) -> &dyn WindowPort;
    /// Statuszeile/Fortschritt geändert: vollständige Liste an alle Fenster.
    fn ui_items_changed(&self, items: &[UiItem]) {
        let _ = items;
    }
    /// Dynamische Befehle eines Add-ons geändert.
    fn commands_changed(&self, addon_id: &str, commands: &[Value]) {
        let _ = (addon_id, commands);
    }
    /// Fenster für einen Dialog nach vorn holen.
    fn focus_window(&self, label: &str) {
        let _ = label;
    }
}

/// Statuszeilen-Eintrag oder Fortschrittszeile eines Add-ons.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiItem {
    pub addon_id: String,
    pub addon_name: String,
    /// `status` | `progress`
    pub kind: String,
    pub id: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    pub level: UiLevel,
    /// Befehl des Add-ons beim Klick (nur `status`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Nur in diesem Fenster zeigen (`progress` mit `window`); sonst in allen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
}

#[derive(Default)]
struct HostState {
    /// Add-ons mit offenem Dialog (höchstens einer je Add-on).
    dialogs: HashSet<String>,
    items: Vec<UiItem>,
}

/// Die Host-API (siehe Moduldoku).
pub struct Host {
    bridge: &'static Bridge,
    env: Arc<dyn HostEnv>,
    state: Mutex<HostState>,
}

/// Gibt den Dialogplatz eines Add-ons beim Verwerfen frei.
struct DialogSlot<'a> {
    host: &'a Host,
    addon_id: String,
}

impl Drop for DialogSlot<'_> {
    fn drop(&mut self) {
        self.host.lock().dialogs.remove(&self.addon_id);
    }
}

impl Host {
    pub fn new(bridge: &'static Bridge, env: Arc<dyn HostEnv>) -> Self {
        Self {
            bridge,
            env,
            state: Mutex::new(HostState::default()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HostState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Alle Statuszeilen-Einträge und Fortschrittszeilen (für neu geöffnete Fenster).
    pub fn ui_items(&self) -> Vec<UiItem> {
        self.lock().items.clone()
    }

    /// Befehl hinter einem Statuszeilen-Eintrag.
    pub fn item_command(&self, addon_id: &str, item_id: &str) -> Option<String> {
        self.lock()
            .items
            .iter()
            .find(|item| item.addon_id == addon_id && item.kind == "status" && item.id == item_id)
            .and_then(|item| item.command.clone())
    }

    fn items_changed(&self) {
        let items = self.ui_items();
        self.env.ui_items_changed(&items);
    }

    fn port(&self) -> &dyn WindowPort {
        self.env.port()
    }

    fn window(&self, requested: Option<&str>) -> Result<String, RpcError> {
        self.bridge.choose_window(self.port(), requested)
    }

    fn ensure_not_cancelled(&self, ctx: &RequestContext) -> Result<(), RpcError> {
        if self
            .bridge
            .origin_cancelled(&ctx.addon_id, &ctx.origin_key())
        {
            Err(rpc(ErrorCode::Cancelled, "Die Anfrage wurde abgebrochen."))
        } else {
            Ok(())
        }
    }

    /// Eine Anfrage ausführen (öffentlich für Tests; in der App über [`HostDispatch::dispatch`]).
    pub fn call(&self, ctx: &RequestContext, method: &str, params: &Value) -> Outcome {
        let origin_key = ctx.origin_key();
        let _origin = self.bridge.enter_origin(&ctx.addon_id, &origin_key);
        let caller = Caller {
            addon_id: &ctx.addon_id,
            addon_name: &ctx.addon_name,
            origin: Some(&origin_key),
        };
        if is_document_method(method) {
            return handle_document_method(self.bridge, self.port(), &caller, method, params);
        }
        match method {
            "compile.run" => {
                let parsed: CompileRunParams = parse(method, params)?;
                let label = self.window(parsed.window.as_deref())?;
                // Warten ohne Frist (Kompilieren kann lange dauern); Abbruch über $/cancelRequest
                self.bridge.request_to(
                    self.port(),
                    &caller,
                    &label,
                    "compile",
                    json!({ "wait": parsed.wait }),
                    !parsed.wait,
                )
            }
            "compile.messages" => {
                let parsed: WindowParams = parse(method, params)?;
                let label = self.window(parsed.window.as_deref())?;
                self.bridge.request_to(
                    self.port(),
                    &caller,
                    &label,
                    "compileMessages",
                    json!({}),
                    true,
                )
            }
            "project.root" | "project.list" | "project.read" | "project.write"
            | "project.rename" => self.project(ctx, &caller, method, params),
            "ui.notify" => {
                let parsed: UiNotifyParams = parse(method, params)?;
                let label = self.window(parsed.window.as_deref())?;
                self.bridge.request_to(
                    self.port(),
                    &caller,
                    &label,
                    "uiNotify",
                    json!({ "level": parsed.level, "text": one_line(&parsed.text, 500) }),
                    true,
                )
            }
            "ui.message" | "ui.input" | "ui.confirm" => self.dialog(ctx, &caller, method, params),
            "ui.statusItem" => self.status_item(ctx, parse(method, params)?),
            "ui.removeStatusItem" => {
                let parsed: IdParams = parse(method, params)?;
                let removed = {
                    let mut state = self.lock();
                    let before = state.items.len();
                    state.items.retain(|item| {
                        !(item.addon_id == ctx.addon_id
                            && item.kind == "status"
                            && item.id == parsed.id)
                    });
                    before != state.items.len()
                };
                if removed {
                    self.items_changed();
                }
                Ok(json!({ "removed": removed }))
            }
            "ui.progress" => self.progress(ctx, parse(method, params)?),
            "settings.get" => {
                let parsed: SettingsGetParams = parse(method, params)?;
                match parsed.key {
                    Some(key) => {
                        Ok(json!({ "key": key, "value": super::settings::get(&ctx.addon, &key)? }))
                    }
                    None => Ok(json!({ "settings": super::settings::current(&ctx.addon) })),
                }
            }
            "settings.set" => {
                let parsed: SettingsSetParams = parse(method, params)?;
                self.ensure_not_cancelled(ctx)?;
                let settings = super::settings::set(&ctx.addon, &parsed.values)?;
                Ok(json!({ "settings": settings }))
            }
            other => Err(unsupported(other)),
        }
    }

    // -------------------------------------------------------------- Projekt

    fn project(
        &self,
        ctx: &RequestContext,
        caller: &Caller<'_>,
        method: &str,
        params: &Value,
    ) -> Outcome {
        let parsed: WindowParams = parse(method, params)?;
        let label = self.window(parsed.window.as_deref())?;
        let info =
            self.bridge
                .request_to(self.port(), caller, &label, "projectInfo", json!({}), true)?;
        let root = info
            .get("projectRoot")
            .and_then(Value::as_str)
            .filter(|root| !root.is_empty())
            .map(PathBuf::from);
        let main = info
            .get("path")
            .and_then(Value::as_str)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        // Projektdatei als ZIP (.vtx): der Ordner ist ein interner Arbeitsordner, aus dem beim Speichern
        // nur bekannte Dateien gepackt werden – nicht herausgeben, nicht beschreiben (Review 2, M1)
        let packed = main.as_deref().is_some_and(crate::container::is_container);
        if method == "project.root" {
            let shown = root.as_ref().filter(|_| !packed);
            return Ok(json!({ "projectRoot": shown.map(|root| root.to_string_lossy()) }));
        }
        if packed && matches!(method, "project.write" | "project.rename") {
            return Err(rpc(
                ErrorCode::Unsupported,
                "Bei einer Projektdatei (.vtx) sind keine Dateiänderungen möglich – speichere das Dokument als .tex im Ordner, um Dateien zu ändern.",
            ));
        }
        let Some(root) = root else {
            return Err(rpc(
                ErrorCode::NotFound,
                "Das Dokument ist noch nicht gespeichert – es gibt noch keinen Projektordner.",
            )
            .with_data(json!({ "unsaved": true })));
        };
        let included: Vec<String> = info
            .get("includedFiles")
            .and_then(Value::as_array)
            .map(|files| {
                files
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let project = Project::new(&root, main.as_deref())?.with_open_files(&included);
        match method {
            "project.list" => project
                .list_checked(&parse::<ProjectListParams>(method, params)?, &|| {
                    self.ensure_not_cancelled(ctx).is_err()
                }),
            "project.read" => project.read(&parse::<ProjectReadParams>(method, params)?),
            "project.write" => {
                let parsed: ProjectWriteParams = parse(method, params)?;
                self.ensure_not_cancelled(ctx)?;
                project.write(&parsed)
            }
            _ => {
                let parsed: ProjectRenameParams = parse(method, params)?;
                self.ensure_not_cancelled(ctx)?;
                project.rename(&parsed)
            }
        }
    }

    // -------------------------------------------------------------- Dialoge

    fn addon_badge(def: &AddonDefinition) -> Value {
        let icon = def.manifest.icon.trim();
        let icon_url = if crate::core::addon::is_svg_icon(icon)
            && crate::core::settings::is_safe_relative_path(icon)
        {
            crate::addons::icon_data_url(&def.addon_dir.join(icon)).ok()
        } else {
            None
        };
        json!({ "id": def.id, "name": one_line(&def.name, 80), "icon": icon_url })
    }

    fn dialog(
        &self,
        ctx: &RequestContext,
        caller: &Caller<'_>,
        method: &str,
        params: &Value,
    ) -> Outcome {
        // Prüfen und Inhalt bauen, bevor der Dialogplatz belegt wird
        let (window, payload, fields, buttons) = match method {
            "ui.message" => {
                let parsed: UiMessageParams = parse(method, params)?;
                let buttons: Vec<String> = parsed
                    .buttons
                    .iter()
                    .map(|button| one_line(button, 40))
                    .collect();
                let count = buttons.len().max(1);
                (
                    parsed.window,
                    json!({
                        "kind": "message",
                        "title": one_line(&parsed.title, 120),
                        "text": plain(&parsed.text, 20_000),
                        "buttons": buttons,
                        "copyable": parsed.copyable,
                    }),
                    Vec::new(),
                    count,
                )
            }
            "ui.input" => {
                let parsed: UiInputParams = parse(method, params)?;
                let mut fields: Vec<SettingSpec> = Vec::new();
                for field in parsed.fields {
                    let mut field = field;
                    validate_setting(&mut field)
                        .map_err(|text| rpc(ErrorCode::InvalidParams, text))?;
                    fields.push(field);
                }
                (
                    parsed.window,
                    json!({
                        "kind": "input",
                        "title": one_line(&parsed.title, 120),
                        "text": parsed.text.as_deref().map(|text| plain(text, 20_000)),
                        "fields": fields,
                    }),
                    fields,
                    0,
                )
            }
            _ => {
                let parsed: UiConfirmParams = parse(method, params)?;
                (
                    parsed.window,
                    json!({
                        "kind": "confirm",
                        "title": one_line(&parsed.title, 120),
                        "text": plain(&parsed.text, 20_000),
                        "confirm": parsed.confirm.as_deref().map(|label| one_line(label, 40)),
                        "cancel": parsed.cancel.as_deref().map(|label| one_line(label, 40)),
                    }),
                    Vec::new(),
                    0,
                )
            }
        };
        let label = self.window(window.as_deref())?;
        if !self.lock().dialogs.insert(ctx.addon_id.clone()) {
            return Err(rpc(
                ErrorCode::Busy,
                "Von diesem Add-on ist schon ein Dialog offen.",
            ));
        }
        let _slot = DialogSlot {
            host: self,
            addon_id: ctx.addon_id.clone(),
        };
        let mut payload = payload;
        if let Some(object) = payload.as_object_mut() {
            object.insert("addon".into(), Self::addon_badge(&ctx.addon));
        }
        self.env.focus_window(&label);
        let answer =
            self.bridge
                .request_to(self.port(), caller, &label, "uiDialog", payload, false)?;
        match method {
            "ui.message" => {
                let button = answer
                    .get("button")
                    .and_then(Value::as_u64)
                    .and_then(|index| usize::try_from(index).ok())
                    .filter(|index| *index < buttons);
                Ok(json!({ "button": button }))
            }
            "ui.input" => {
                let given = answer.get("values").and_then(Value::as_object);
                let mut values = Map::new();
                for field in &fields {
                    let value = given
                        .and_then(|given| given.get(&field.key))
                        .cloned()
                        .unwrap_or_else(|| field.default.clone());
                    let value = check_setting_value(field, &value).map_err(|text| {
                        rpc(
                            ErrorCode::InternalError,
                            format!("Ungültige Eingabe aus dem Fenster: {text}"),
                        )
                    })?;
                    if field.kind == "secret" {
                        // Eingegebene Geheimnisse nie ins Protokoll (auch nicht in die Antwort an das Add-on)
                        if let (Some(text), Some(runtime)) = (value.as_str(), super::app::get()) {
                            runtime.add_secret(&ctx.addon_id, text);
                        }
                    }
                    values.insert(field.key.clone(), value);
                }
                Ok(json!({ "values": values }))
            }
            _ => Ok(json!({
                "confirmed": answer.get("confirmed").and_then(Value::as_bool).unwrap_or(false)
            })),
        }
    }

    // -------------------------------------------------------------- Statuszeile, Fortschritt

    fn upsert(&self, item: UiItem) -> Outcome {
        {
            let mut state = self.lock();
            if let Some(existing) = state.items.iter_mut().find(|existing| {
                existing.addon_id == item.addon_id
                    && existing.kind == item.kind
                    && existing.id == item.id
            }) {
                *existing = item;
            } else {
                let count = state
                    .items
                    .iter()
                    .filter(|existing| {
                        existing.addon_id == item.addon_id && existing.kind == item.kind
                    })
                    .count();
                if count >= MAX_ITEMS_PER_KIND {
                    return Err(rpc(
                        ErrorCode::TooLarge,
                        format!(
                            "Höchstens {MAX_ITEMS_PER_KIND} Einträge dieser Art je Add-on – erst einen entfernen."
                        ),
                    ));
                }
                state.items.push(item);
            }
        }
        self.items_changed();
        Ok(json!({}))
    }

    fn status_item(&self, ctx: &RequestContext, params: UiStatusItemParams) -> Outcome {
        self.upsert(UiItem {
            addon_id: ctx.addon_id.clone(),
            addon_name: one_line(&ctx.addon_name, 80),
            kind: "status".into(),
            id: params.id,
            text: one_line(&params.text, 40),
            tooltip: params.tooltip.as_deref().map(|text| one_line(text, 200)),
            level: params.level,
            command: params.command,
            window: None,
        })
    }

    fn progress(&self, ctx: &RequestContext, params: UiProgressParams) -> Outcome {
        if params.done {
            let removed = {
                let mut state = self.lock();
                let before = state.items.len();
                state.items.retain(|item| {
                    !(item.addon_id == ctx.addon_id
                        && item.kind == "progress"
                        && item.id == params.id)
                });
                before != state.items.len()
            };
            if removed {
                self.items_changed();
            }
            return Ok(json!({}));
        }
        self.upsert(UiItem {
            addon_id: ctx.addon_id.clone(),
            addon_name: one_line(&ctx.addon_name, 80),
            kind: "progress".into(),
            id: params.id,
            text: one_line(&params.text, 200),
            tooltip: None,
            level: UiLevel::Info,
            command: None,
            window: params.window,
        })
    }
}

impl HostDispatch for Host {
    fn dispatch(&self, ctx: &RequestContext, request: Request, reply: ReplySender) {
        reply.send(self.call(ctx, &request.method, &request.params));
    }

    fn cancel(&self, addon_id: &str, generation: u64, request_id: &Id) {
        self.bridge.cancel_origin(
            self.port(),
            addon_id,
            &super::dispatch::origin_key(generation, request_id),
        );
    }

    fn addon_stopped(&self, addon_id: &str) {
        self.bridge.cancel_addon(self.port(), addon_id);
        let removed = {
            let mut state = self.lock();
            let before = state.items.len();
            state.items.retain(|item| item.addon_id != addon_id);
            before != state.items.len()
        };
        if removed {
            self.items_changed();
        }
    }

    fn commands_changed(&self, addon_id: &str, commands: &[Value]) {
        self.env.commands_changed(addon_id, commands);
    }
}

// ------------------------------------------------------------------ Ereignisse aus dem Fenster

/// Ereignisse, die ein Fenster melden darf (`addon_emit_event`); `windowOpened`/`windowClosed` meldet
/// Rust selbst, `settingsChanged` nur die Verwaltung.
pub const WINDOW_EVENTS: &[&str] = &[
    "documentOpened",
    "documentSaved",
    "documentChanged",
    "selectionChanged",
    "modeChanged",
    "compileStarted",
    "compileFinished",
    "windowFocused",
];

/// Nutzlast eines Fenster-Ereignisses auf die Felder aus A.4.6 beschränken (Typen geprüft) und das
/// Fenster-Label (aus Tauri, nicht vom Fenster) einsetzen. `None` = unbekanntes Ereignis.
pub fn sanitize_event(event: &str, params: &Value, label: &str) -> Option<Value> {
    if !WINDOW_EVENTS.contains(&event) {
        return None;
    }
    let mut out = Map::new();
    out.insert("window".into(), Value::String(label.to_string()));
    let mut copy = |key: &str, kind: &str| {
        let Some(value) = params.get(key) else {
            return;
        };
        let ok = match kind {
            "u64" => value.as_u64().is_some(),
            "bool" => value.is_boolean(),
            "mode" => matches!(value.as_str(), Some("visual" | "code")),
            "kind" => matches!(value.as_str(), Some("visutex" | "tex")),
            "path" => value.is_null() || value.as_str().is_some_and(|text| text.len() <= 4096),
            _ => false,
        };
        if ok {
            out.insert(key.to_string(), value.clone());
        }
    };
    match event {
        "documentOpened" => {
            copy("path", "path");
            copy("revision", "u64");
        }
        "documentSaved" => {
            copy("path", "path");
            copy("kind", "kind");
        }
        "documentChanged" => {
            copy("revision", "u64");
            copy("mode", "mode");
        }
        "selectionChanged" => {
            copy("revision", "u64");
            copy("empty", "bool");
        }
        "modeChanged" => copy("mode", "mode"),
        "compileFinished" => {
            copy("ok", "bool");
            copy("messageCount", "u64");
            copy("durationMs", "u64");
        }
        _ => {}
    }
    Some(Value::Object(out))
}

// ------------------------------------------------------------------ Tauri

/// Umgebung der App: echte Fenster, Ereignisse an alle Fenster.
pub struct TauriEnv {
    app: tauri::AppHandle,
    port: TauriPort,
}

impl HostEnv for TauriEnv {
    fn port(&self) -> &dyn WindowPort {
        &self.port
    }

    fn ui_items_changed(&self, items: &[UiItem]) {
        use tauri::Emitter;
        let _ = self.app.emit(UI_EVENT, items);
    }

    fn commands_changed(&self, addon_id: &str, commands: &[Value]) {
        use tauri::Emitter;
        let _ = self.app.emit(
            COMMANDS_EVENT,
            json!({ "addonId": addon_id, "commands": commands }),
        );
    }

    fn focus_window(&self, label: &str) {
        use tauri::Manager;
        if let Some(window) = self.app.get_webview_window(label) {
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
    }
}

static HOST: OnceLock<Arc<Host>> = OnceLock::new();
/// Ansicht und Projektordner je Fenster (vom Fenster gemeldet, für `window.list`).
static VIEWS: Mutex<Option<std::collections::HashMap<String, (String, Option<String>)>>> =
    Mutex::new(None);

/// Ansicht (`visual`/`code`) und Projektordner (`None` = ungespeichert) eines Fensters.
pub fn window_view(label: &str) -> Option<(String, Option<String>)> {
    VIEWS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .and_then(|views| views.get(label).cloned())
}
/// Fenster, für die `windowOpened` schon gemeldet wurde.
static SEEN_WINDOWS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Host-API einstecken (einmal, im `setup` nach `app::init`).
pub fn install(app: &tauri::AppHandle) {
    let host = HOST.get_or_init(|| {
        Arc::new(Host::new(
            global(),
            Arc::new(TauriEnv {
                app: app.clone(),
                port: TauriPort::new(app.clone()),
            }),
        ))
    });
    super::app::set_host_dispatch(Arc::clone(host) as Arc<dyn HostDispatch>);
}

fn host() -> Option<&'static Arc<Host>> {
    HOST.get()
}

/// `addon_host_ready` (Bridge): beim ersten „bereit“ eines Fensters `event.windowOpened`.
pub fn window_ready(label: &str, ready: bool) {
    if !ready {
        return;
    }
    let first = SEEN_WINDOWS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(HashSet::new)
        .insert(label.to_string());
    if first {
        if let Some(runtime) = super::app::get() {
            runtime.send_event("windowOpened", json!({ "window": label }));
        }
    }
}

/// Aus `lib.rs` beim Schließen eines Fensters: Brücke aufräumen, `event.windowClosed`.
pub fn window_closed(label: &str) {
    super::bridge::window_closed(label);
    if let Some(views) = VIEWS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
    {
        views.remove(label);
    }
    let known = SEEN_WINDOWS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
        .is_some_and(|seen| seen.remove(label));
    if known {
        if let Some(runtime) = super::app::get() {
            runtime.send_event("windowClosed", json!({ "window": label }));
        }
    }
}

/// Ereignis aus dem Fenster an die Add-ons, die es abonniert haben (A.4.6). Unbekannte Ereignisse
/// werden verworfen; das Fenster-Label setzt Rust ein.
#[tauri::command]
pub async fn addon_emit_event(window: tauri::WebviewWindow, event: String, params: Option<Value>) {
    let params = params.unwrap_or_else(|| json!({}));
    if let (Some(clean), Some(runtime)) = (
        sanitize_event(&event, &params, window.label()),
        super::app::get(),
    ) {
        runtime.send_event(&event, clean);
    }
}

/// Das Fenster meldet Ansicht und Projektordner (für `window.list`/`initialize`).
#[tauri::command]
pub async fn addon_window_view(
    window: tauri::WebviewWindow,
    mode: String,
    project_root: Option<String>,
) {
    let mode = if mode == "code" { "code" } else { "visual" };
    let root = project_root.filter(|root| !root.is_empty() && root.len() <= 4096);
    VIEWS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(std::collections::HashMap::new)
        .insert(window.label().to_string(), (mode.to_string(), root));
}

/// Sprache und Farbschema der App (aus den Einstellungen des Fensters) für `app.info`/`initialize`.
#[tauri::command]
pub async fn addons_set_app_prefs(locale: String, theme: String) {
    let locale = one_line(&locale, 16);
    let theme = match theme.as_str() {
        "dark" => "dark",
        _ => "light",
    };
    if let Some(runtime) = super::app::get() {
        runtime.set_app_prefs(if locale.is_empty() { "de" } else { &locale }, theme);
    }
}

/// Statuszeilen-Einträge und Fortschrittszeilen aller Add-ons (Fenster beim Start).
#[tauri::command]
pub async fn addon_ui_items() -> Vec<UiItem> {
    host().map(|host| host.ui_items()).unwrap_or_default()
}

/// Befehl eines Add-ons ausführen und auf die Antwort warten (höchstens `timeout`, danach
/// `$/cancelRequest`). Startet `onCommand`-Add-ons bei Bedarf.
/// Laufende Befehle der Oberfläche: Lauf-ID des Fensters → (Add-on, Anfrage-ID), damit „Abbrechen“
/// (`addons_cancel_command`) das richtige `$/cancelRequest` sendet (AD-8).
static RUNS: Mutex<Option<std::collections::HashMap<String, (String, i64)>>> = Mutex::new(None);

fn run_command(
    addon_id: &str,
    command: &str,
    window: &str,
    timeout: std::time::Duration,
    run_id: Option<&str>,
) -> Result<Value, String> {
    let runtime =
        super::app::get().ok_or_else(|| "Die Add-on-Laufzeit ist nicht bereit.".to_string())?;
    let pending = runtime
        .execute_command(addon_id, command, Some(window), Map::new())
        .map_err(|error| error.message)?;
    if let Some(run_id) = run_id {
        RUNS.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(Default::default)
            .insert(
                run_id.to_string(),
                (addon_id.to_string(), pending.request_id()),
            );
    }
    let outcome = pending.wait(timeout);
    if let Some(run_id) = run_id {
        if let Some(runs) = RUNS.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
            runs.remove(run_id);
        }
    }
    match outcome {
        Ok(value) => Ok(value),
        Err(error) => {
            if error.known_code() == Some(ErrorCode::Timeout) {
                runtime.cancel_request(addon_id, pending.request_id());
            }
            Err(error.message)
        }
    }
}

/// Klick auf einen Statuszeilen-Eintrag: dessen Befehl im auslösenden Fenster ausführen (wartet
/// höchstens 60 s; Fortschritt/Abbrechen der Befehle baut AD-8).
#[tauri::command]
pub async fn addon_status_click(
    window: tauri::WebviewWindow,
    addon_id: String,
    item_id: String,
) -> Result<(), String> {
    let label = window.label().to_string();
    crate::blocking(move || {
        let command = host()
            .and_then(|host| host.item_command(&addon_id, &item_id))
            .ok_or_else(|| "Dieser Eintrag hat keinen Befehl.".to_string())?;
        run_command(
            &addon_id,
            &command,
            &label,
            std::time::Duration::from_secs(60),
            None,
        )
        .map(|_| ())
    })
    .await
}

/// Befehl eines Add-ons im aufrufenden Fenster ausführen (Plan R1 A.8 `addons_run_command`; wartet
/// höchstens 10 min). Grundlage für Menüband/Befehlspalette (AD-8: Fortschritt, Abbrechen).
#[tauri::command]
pub async fn addons_run_command(
    window: tauri::WebviewWindow,
    addon_id: String,
    command: String,
    run_id: Option<String>,
) -> Result<Value, String> {
    let label = window.label().to_string();
    if !crate::core::addon::is_valid_id(&command) {
        return Err("Ungültige Befehls-ID.".to_string());
    }
    if run_id.as_deref().is_some_and(|id| id.len() > 64) {
        return Err("Ungültige Lauf-ID.".to_string());
    }
    crate::blocking(move || {
        run_command(
            &addon_id,
            &command,
            &label,
            std::time::Duration::from_secs(600),
            run_id.as_deref(),
        )
    })
    .await
}

/// Einen von der Oberfläche gestarteten Befehl abbrechen (`$/cancelRequest` an das Add-on); die
/// Antwort des Add-ons beendet den Lauf wie gewohnt. Unbekannte/fertige Läufe: `false`.
#[tauri::command]
pub async fn addons_cancel_command(run_id: String) -> bool {
    let target = RUNS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .and_then(|runs| runs.get(&run_id).cloned());
    match (target, super::app::get()) {
        (Some((addon_id, request_id)), Some(runtime)) => {
            runtime.cancel_request(&addon_id, request_id)
        }
        _ => false,
    }
}

/// Dynamische Befehle (`commands.register`, `initialize`-Ergebnis) aller laufenden Add-ons, für
/// Fenster, die nach der Registrierung geöffnet wurden (danach kommen Änderungen über
/// [`COMMANDS_EVENT`]).
#[tauri::command]
pub async fn addons_dynamic_commands(app: tauri::AppHandle) -> Result<Vec<Value>, String> {
    let dirs = crate::addon_dirs(&app)?;
    crate::blocking(move || {
        let Some(runtime) = super::app::get() else {
            return Ok(Vec::new());
        };
        Ok(dirs
            .list()
            .into_iter()
            .filter(|addon| addon.has_code)
            .filter_map(|addon| {
                let commands = runtime.dynamic_commands(&addon.manifest.id);
                (!commands.is_empty())
                    .then(|| json!({ "addonId": addon.manifest.id, "commands": commands }))
            })
            .collect())
    })
    .await
}

/// Einstellungen eines Add-ons für die Verwaltung: Schema und aktuelle Werte.
#[tauri::command]
pub async fn addons_settings_get(app: tauri::AppHandle, id: String) -> Result<Value, String> {
    let dirs = crate::addon_dirs(&app)?;
    crate::blocking(move || {
        let addon = dirs.find(&id)?;
        let def = super::app::definition(&dirs, &addon)
            .ok_or_else(|| "Das Add-on enthält keinen Programmcode.".to_string())?;
        Ok(json!({
            "schema": def.manifest.settings,
            "values": super::settings::current(&def),
        }))
    })
    .await
}

/// Einstellungen eines Add-ons aus der Verwaltung speichern; das laufende Add-on bekommt
/// `event.settingsChanged` (falls abonniert).
#[tauri::command]
pub async fn addons_settings_set(
    app: tauri::AppHandle,
    id: String,
    values: Map<String, Value>,
) -> Result<Value, String> {
    let dirs = crate::addon_dirs(&app)?;
    crate::blocking(move || {
        let addon = dirs.find(&id)?;
        let def = super::app::definition(&dirs, &addon)
            .ok_or_else(|| "Das Add-on enthält keinen Programmcode.".to_string())?;
        let settings = super::settings::set(&def, &values).map_err(|error| error.message)?;
        if let Some(runtime) = super::app::get() {
            runtime.send_event_to(&id, "settingsChanged", json!({ "settings": settings }));
        }
        Ok(Value::Object(settings))
    })
    .await
}

// ------------------------------------------------------------------ Tests

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::addon_runtime::bridge::WindowCandidate;
    use crate::core::addon::AddonManifest;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    type Script = dyn Fn(&str, &Value) -> Option<Value> + Send + Sync;

    /// Fenster-Attrappe: `script(method, params)` → Antwort (sofort, eigener Thread) oder schweigt.
    struct FakePort {
        bridge_static: &'static Bridge,
        sent: Mutex<Vec<Value>>,
        cancels: Mutex<Vec<String>>,
        script: Box<Script>,
    }

    impl WindowPort for FakePort {
        fn windows(&self) -> Vec<WindowCandidate> {
            vec![WindowCandidate {
                label: "main".into(),
                last_focus: 1,
            }]
        }

        fn emit_request(&self, _label: &str, envelope: &Value) -> Result<(), String> {
            self.sent.lock().unwrap().push(envelope.clone());
            let method = envelope["method"].as_str().unwrap_or_default().to_string();
            if let Some(payload) = (self.script)(&method, &envelope["params"]) {
                let bridge = self.bridge_static;
                let id = envelope["requestId"].as_str().unwrap().to_string();
                thread::spawn(move || {
                    let _ = bridge.respond("main", &id, &payload);
                });
            }
            Ok(())
        }

        fn emit_cancel(&self, _label: &str, request_id: &str) {
            self.cancels.lock().unwrap().push(request_id.to_string());
        }
    }

    struct FakeEnv {
        port: FakePort,
        items: Mutex<Vec<Vec<UiItem>>>,
        focused: Mutex<Vec<String>>,
    }

    impl HostEnv for FakeEnv {
        fn port(&self) -> &dyn WindowPort {
            &self.port
        }
        fn ui_items_changed(&self, items: &[UiItem]) {
            self.items.lock().unwrap().push(items.to_vec());
        }
        fn focus_window(&self, label: &str) {
            self.focused.lock().unwrap().push(label.to_string());
        }
    }

    fn ok(result: Value) -> Option<Value> {
        Some(json!({ "ok": true, "result": result }))
    }

    fn temp(name: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "visutex-addon-host-{name}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn setup(script: Box<Script>) -> (Arc<Host>, Arc<FakeEnv>) {
        let bridge: &'static Bridge =
            Box::leak(Box::new(Bridge::with_timeout(Duration::from_secs(5))));
        bridge.set_ready("main", true);
        let env = Arc::new(FakeEnv {
            port: FakePort {
                bridge_static: bridge,
                sent: Mutex::new(Vec::new()),
                cancels: Mutex::new(Vec::new()),
                script,
            },
            items: Mutex::new(Vec::new()),
            focused: Mutex::new(Vec::new()),
        });
        let host = Arc::new(Host::new(bridge, env.clone() as Arc<dyn HostEnv>));
        (host, env)
    }

    fn ctx_for(id: &str, request: i64, data_dir: PathBuf, extra: Value) -> RequestContext {
        let mut manifest = json!({ "id": id, "name": format!("Add-on {id}"), "version": "1.0.0" });
        if let (Some(target), Some(extra)) = (manifest.as_object_mut(), extra.as_object()) {
            for (key, value) in extra {
                target.insert(key.clone(), value.clone());
            }
        }
        let manifest: AddonManifest = serde_json::from_value(manifest).unwrap();
        RequestContext {
            addon_id: id.into(),
            addon_name: format!("Add-on {id}"),
            request_id: Id::Num(request),
            generation: 1,
            addon: Arc::new(AddonDefinition::from_manifest(
                manifest,
                data_dir.join("addon"),
                data_dir.join("data"),
            )),
        }
    }

    fn ctx(request: i64) -> RequestContext {
        ctx_for(
            "a",
            request,
            std::env::temp_dir().join("visutex-host-ctx"),
            json!({}),
        )
    }

    #[test]
    fn project_methods_use_the_window_root_and_path_rules() {
        let base = temp("project");
        let root = base.join("projekt");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("haupt.tex"), "Haupt").unwrap();
        std::fs::write(root.join("teil.tex"), "Teil").unwrap();
        std::fs::write(base.join("geheim.txt"), "geheim").unwrap();
        let root_text = root.to_string_lossy().into_owned();
        let main_text = root.join("haupt.tex").to_string_lossy().into_owned();
        let (host, _env) = setup(Box::new(move |method, _| match method {
            "projectInfo" => ok(json!({ "projectRoot": root_text, "path": main_text })),
            _ => None,
        }));
        let call = |method: &str, params: Value| host.call(&ctx(1), method, &params);
        assert!(call("project.root", json!({})).unwrap()["projectRoot"]
            .as_str()
            .unwrap()
            .ends_with("projekt"));
        assert_eq!(
            call("project.read", json!({"path": "teil.tex"})).unwrap()["content"],
            "Teil"
        );
        assert_eq!(
            call("project.read", json!({"path": "../geheim.txt"}))
                .unwrap_err()
                .known_code(),
            Some(ErrorCode::PathNotAllowed)
        );
        assert_eq!(
            call(
                "project.write",
                json!({"path": "haupt.tex", "content": "x"})
            )
            .unwrap_err()
            .known_code(),
            Some(ErrorCode::FileIsOpenDocument)
        );
        assert_eq!(
            call(
                "project.write",
                json!({"path": "neu.tex", "content": "Neu"})
            )
            .unwrap()["created"],
            true
        );
        assert_eq!(
            std::fs::read_to_string(root.join("neu.tex")).unwrap(),
            "Neu"
        );
        assert_eq!(
            call("project.list", json!({})).unwrap()["files"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn included_part_files_are_protected_in_project_write() {
        let base = temp("project-includes");
        let root = base.join("projekt");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("haupt.tex"), "Haupt").unwrap();
        std::fs::write(root.join("teil.tex"), "Teil").unwrap();
        let root_text = root.to_string_lossy().into_owned();
        let main_text = root.join("haupt.tex").to_string_lossy().into_owned();
        let (host, _env) = setup(Box::new(move |method, _| match method {
            "projectInfo" => ok(json!({
                "projectRoot": root_text,
                "path": main_text,
                "includedFiles": ["teil.tex"],
            })),
            _ => None,
        }));
        let call = |method: &str, params: Value| host.call(&ctx(1), method, &params);
        assert_eq!(
            call("project.write", json!({"path": "teil.tex", "content": "x"}))
                .unwrap_err()
                .known_code(),
            Some(ErrorCode::FileIsOpenDocument)
        );
        assert_eq!(
            std::fs::read_to_string(root.join("teil.tex")).unwrap(),
            "Teil"
        );
        assert!(call(
            "project.rename",
            json!({"from": "teil.tex", "to": "anders.tex"})
        )
        .is_err());
        assert!(root.join("teil.tex").exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn packed_project_file_refuses_write_and_hides_the_root() {
        let base = temp("project-vtx");
        let root = base.join("dateien");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.tex"), "A").unwrap();
        // Dateikopf eines ZIP genügt für die Erkennung
        let container = base.join("dok.vtx");
        std::fs::write(&container, b"PK\x03\x04rest").unwrap();
        let root_text = root.to_string_lossy().into_owned();
        let main_text = container.to_string_lossy().into_owned();
        let (host, _env) = setup(Box::new(move |method, _| match method {
            "projectInfo" => ok(json!({ "projectRoot": root_text, "path": main_text })),
            _ => None,
        }));
        let call = |method: &str, params: Value| host.call(&ctx(1), method, &params);
        assert_eq!(
            call("project.root", json!({})).unwrap()["projectRoot"],
            Value::Null
        );
        for (method, params) in [
            ("project.write", json!({"path": "neu.tex", "content": "x"})),
            ("project.rename", json!({"from": "a.tex", "to": "b.tex"})),
        ] {
            assert_eq!(
                call(method, params).unwrap_err().known_code(),
                Some(ErrorCode::Unsupported),
                "{method}"
            );
        }
        assert!(!root.join("neu.tex").exists());
        assert!(root.join("a.tex").exists());
        // Lesen bleibt möglich
        assert_eq!(
            call("project.read", json!({"path": "a.tex"})).unwrap()["content"],
            "A"
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn project_methods_without_saved_document() {
        let (host, _env) = setup(Box::new(|method, _| match method {
            "projectInfo" => ok(json!({ "projectRoot": null, "path": null })),
            _ => None,
        }));
        assert_eq!(
            host.call(&ctx(1), "project.root", &json!({})).unwrap()["projectRoot"],
            Value::Null
        );
        let error = host
            .call(&ctx(1), "project.read", &json!({"path": "a.tex"}))
            .unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::NotFound));
        assert_eq!(error.data.unwrap()["unsaved"], true);
    }

    #[test]
    fn dialogs_show_addon_name_allow_one_per_addon_and_close_on_cancel() {
        // Das Fenster beantwortet Dialoge nicht (Nutzer denkt nach)
        let (host, env) = setup(Box::new(|method, _| match method {
            "uiNotify" => ok(json!({})),
            _ => None,
        }));
        let first = {
            let host = Arc::clone(&host);
            thread::spawn(move || {
                host.call(
                    &ctx(1),
                    "ui.confirm",
                    &json!({"title": "Wirklich?", "text": "Alles ersetzen?\u{0007}"}),
                )
            })
        };
        // warten, bis der Dialog im Fenster ist
        for _ in 0..200 {
            if !env.port.sent.lock().unwrap().is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let envelope = env.port.sent.lock().unwrap()[0].clone();
        assert_eq!(envelope["method"], "uiDialog");
        assert_eq!(envelope["deadline"], Value::Null, "Dialoge ohne Frist");
        assert_eq!(envelope["params"]["addon"]["name"], "Add-on a");
        assert_eq!(
            envelope["params"]["text"], "Alles ersetzen?",
            "Steuerzeichen entfernt"
        );
        assert_eq!(*env.focused.lock().unwrap(), vec!["main".to_string()]);
        // Zweiter Dialog desselben Add-ons → Busy, eines anderen Add-ons → geht
        let busy = host
            .call(&ctx(2), "ui.message", &json!({"title": "T", "text": "x"}))
            .unwrap_err();
        assert_eq!(busy.known_code(), Some(ErrorCode::Busy));
        // Notiz geht trotzdem (kein Dialog)
        assert!(host
            .call(
                &ctx(3),
                "ui.notify",
                &json!({"text": "Hinweis\nzweite Zeile"})
            )
            .is_ok());
        let notify = env.port.sent.lock().unwrap().last().unwrap().clone();
        assert_eq!(notify["params"]["text"], "Hinweis zweite Zeile");
        // $/cancelRequest des Add-ons schließt den Dialog
        HostDispatch::cancel(host.as_ref(), "a", 1, &Id::Num(1));
        let error = first.join().unwrap().unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::Cancelled));
        assert_eq!(env.port.cancels.lock().unwrap().len(), 1);
        // Platz wieder frei
        let (host2, _env2) = setup(Box::new(|method, params| match method {
            "uiDialog" if params["kind"] == "message" => ok(json!({ "button": 7 })),
            "uiDialog" => ok(json!({ "values": { "zahl": 4 } })),
            _ => None,
        }));
        assert_eq!(
            host2
                .call(
                    &ctx(4),
                    "ui.message",
                    &json!({"title": "T", "text": "x", "buttons": ["A", "B"]})
                )
                .unwrap()["button"],
            Value::Null,
            "ungültiger Knopf-Index aus dem Fenster → null"
        );
        let values = host2
            .call(
                &ctx(5),
                "ui.input",
                &json!({"title": "T", "fields": [
                    {"key": "zahl", "type": "number", "label": "Zahl", "min": 1, "max": 9},
                    {"key": "text", "type": "string", "label": "Text", "default": "v"}
                ]}),
            )
            .unwrap();
        assert_eq!(values["values"], json!({"zahl": 4, "text": "v"}));
    }

    #[test]
    fn process_end_closes_dialog_and_removes_status_items() {
        let (host, env) = setup(Box::new(|_, _| None));
        for id in ["eins", "zwei", "drei"] {
            host.call(
                &ctx(1),
                "ui.statusItem",
                &json!({"id": id, "text": "MCP: verbunden"}),
            )
            .unwrap();
        }
        // Gleiche ID ersetzt, vierte neue → TooLarge
        host.call(
            &ctx(1),
            "ui.statusItem",
            &json!({"id": "eins", "text": "neu"}),
        )
        .unwrap();
        assert_eq!(
            host.call(
                &ctx(1),
                "ui.statusItem",
                &json!({"id": "vier", "text": "x"})
            )
            .unwrap_err()
            .known_code(),
            Some(ErrorCode::TooLarge)
        );
        host.call(
            &ctx(1),
            "ui.progress",
            &json!({"id": "p", "text": "Läuft …", "window": "main"}),
        )
        .unwrap();
        let other = ctx_for("b", 1, std::env::temp_dir(), json!({}));
        host.call(&other, "ui.statusItem", &json!({"id": "eins", "text": "B"}))
            .unwrap();
        assert_eq!(host.ui_items().len(), 5);
        assert_eq!(host.ui_items()[0].text, "neu");
        let dialog = {
            let host = Arc::clone(&host);
            thread::spawn(move || {
                host.call(&ctx(9), "ui.message", &json!({"title": "T", "text": "x"}))
            })
        };
        for _ in 0..200 {
            if !env.port.sent.lock().unwrap().is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        host.addon_stopped("a");
        assert_eq!(
            dialog.join().unwrap().unwrap_err().known_code(),
            Some(ErrorCode::Cancelled)
        );
        let items = host.ui_items();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].addon_id, "b");
        assert_eq!(env.items.lock().unwrap().last().unwrap().len(), 1);
        // Fortschritt „done“ entfernt
        host.call(&other, "ui.progress", &json!({"id": "p", "text": "x"}))
            .unwrap();
        host.call(&other, "ui.progress", &json!({"id": "p", "done": true}))
            .unwrap();
        assert_eq!(host.ui_items().len(), 1);
        assert_eq!(host.item_command("b", "eins"), None);
    }

    #[test]
    fn settings_follow_the_manifest_schema() {
        let base = temp("settings");
        let (host, _env) = setup(Box::new(|_, _| None));
        let ctx = ctx_for(
            "s",
            1,
            base.clone(),
            json!({ "settings": [{"key": "grenze", "type": "number", "label": "Grenze", "default": 2}] }),
        );
        assert_eq!(
            host.call(&ctx, "settings.get", &json!({})).unwrap()["settings"]["grenze"],
            2
        );
        assert_eq!(
            host.call(&ctx, "settings.set", &json!({"values": {"grenze": "viel"}}))
                .unwrap_err()
                .code,
            -32602
        );
        assert_eq!(
            host.call(&ctx, "settings.set", &json!({"values": {"grenze": 7}}))
                .unwrap()["settings"]["grenze"],
            7
        );
        assert_eq!(
            host.call(&ctx, "settings.get", &json!({"key": "grenze"}))
                .unwrap()["value"],
            7
        );
        assert!(base.join("data").join("settings.json").is_file());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn compile_uses_the_window_primitive_without_deadline_when_waiting() {
        let (host, env) = setup(Box::new(|method, params| match method {
            "compile" if params["wait"] == true => {
                ok(json!({ "ok": true, "durationMs": 120, "messages": [] }))
            }
            "compile" => ok(json!({ "started": true })),
            "compileMessages" => ok(json!({ "messages": [{"severity": "error", "message": "x"}] })),
            _ => None,
        }));
        assert_eq!(
            host.call(&ctx(1), "compile.run", &json!({})).unwrap()["ok"],
            true
        );
        assert_eq!(env.port.sent.lock().unwrap()[0]["deadline"], Value::Null);
        assert_eq!(
            host.call(&ctx(2), "compile.run", &json!({"wait": false}))
                .unwrap()["started"],
            true
        );
        assert!(env.port.sent.lock().unwrap()[1]["deadline"].is_u64());
        assert_eq!(
            host.call(&ctx(3), "compile.messages", &json!({})).unwrap()["messages"][0]["severity"],
            "error"
        );
        // Unbekannte Methoden außerhalb der Tabelle
        assert_eq!(
            host.call(&ctx(4), "zukunft.neu", &json!({}))
                .unwrap_err()
                .known_code(),
            Some(ErrorCode::Unsupported)
        );
    }

    #[test]
    fn window_events_are_restricted_to_known_fields() {
        let clean = sanitize_event(
            "documentChanged",
            &json!({"revision": 4, "mode": "code", "inhalt": "geheim", "window": "fremd"}),
            "dok-1",
        )
        .unwrap();
        assert_eq!(
            clean,
            json!({"window": "dok-1", "revision": 4, "mode": "code"})
        );
        assert_eq!(
            sanitize_event(
                "compileFinished",
                &json!({"ok": "ja", "durationMs": 5}),
                "main"
            )
            .unwrap(),
            json!({"window": "main", "durationMs": 5})
        );
        assert!(sanitize_event("settingsChanged", &json!({}), "main").is_none());
        assert!(sanitize_event("windowClosed", &json!({}), "main").is_none());
        assert!(sanitize_event("beliebig", &json!({}), "main").is_none());
    }
}
