//! Supervisor der Code-Add-ons (Plan R1, A.3.3 und A.6.2/A.6.3; Aufgabe AD-4).
//!
//! Ein Zustandsautomat je Add-on – `stopped` → `starting` → `running` → `stopping` → `stopped`, dazu
//! `failed` mit Grund ([`ReasonKind`] + Klartext) – über der Prozessführung aus [`super::process`]:
//!
//! - **Start:** Plattform-`run` wählen, `requires` prüfen (klare Meldung statt kryptischem Startfehler),
//!   Programm auflösen (`resolve_program`, keine Shell), Ersetzungen, Arbeits-/Datenordner, Protokoll.
//!   Danach `initialize` mit Frist ([`SupervisorConfig::init_timeout`], 10 s); erst nach gültiger
//!   Antwort `initialized` und Zustand `running`.
//! - **Beenden** (A.3.3): `shutdown` (Frist 3 s) → `exit` + stdin schließen → Frist 2 s → Prozessbaum
//!   beenden ([`AddonProcess::terminate`]). Beim App-Ende alle parallel ([`Supervisor::shutdown_all`]).
//! - **Fehlerbilder** (A.6.2): startet nicht / antwortet nicht auf `initialize` → `failed` ohne
//!   Neustart; Absturz → automatischer Neustart nach 1 s, 5 s, 30 s, höchstens 3× in 10 min, danach
//!   `failed` (im Entwicklermodus nie automatisch); Exit 0 ohne `shutdown` → `stopped`; liest stdin
//!   nicht (älteste Nachricht > 10 s) → als hängend beenden; > 10 000 Nachrichten/s über 5 s oder
//!   Zeile > 32 MB → als flutend beenden (beides mit Neustart-Regel).
//! - **Ereignisse** (A.4.6): nur an Add-ons, die sie abonniert haben; staut sich die Ausgabe, werden
//!   `documentChanged`/`selectionChanged` je Fenster zusammengefasst ([`EventOutbox`]), andere nie
//!   verworfen.
//! - **Anfragen des Add-ons:** Prüfung mit `validate_incoming`; `ping`, `$/log`, `app.info`,
//!   `window.list` beantwortet der Supervisor, alles andere geht an [`HostDispatch`] (eigener Thread je
//!   Anfrage, höchstens [`MAX_OPEN_REQUESTS`]).
//!
//! Sperren: eine `Mutex` über alle Add-ons; unter ihr geschieht nichts Blockierendes (`send` reiht nur
//! ein, `kill` blockiert nicht). Starten, `terminate`, Rückrufe ([`StatusListener`], `HostDispatch`)
//! laufen ohne Sperre. Ohne Tauri testbar (`tests/addon_supervisor.rs`). Panikfrei.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::dispatch::{
    HostDispatch, ReplySender, Request, RequestContext, WindowList, MAX_OPEN_REQUESTS,
};
use super::log::{AddonLog, LogConfig, LogSource};
use super::process::{
    resolve_program, AddonProcess, Limits, ProcessEvent, SendError, SpawnSpec, VisutexVars,
};
use crate::core::addon::{
    current_arch, current_os, is_valid_id, normalize_command, substitute, AddonManifest,
    CommandSpec, Substitutions, API_VERSION,
};
use crate::core::addon_protocol::{
    parse_message, validate_incoming, AddonDescription, AppDescription, AppInfo, CancelParams,
    ErrorCode, Id, IdParams, InitializeParams, InitializeResult, LogLevel, LogParams, Message,
    Receiver, RpcError,
};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock, Weak};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ------------------------------------------------------------------ Einstellungen

/// Fristen und Grenzen (Vorgaben aus A.3.3/A.6.2; Tests verkürzen sie).
#[derive(Clone, Debug)]
pub struct SupervisorConfig {
    /// Frist für die Antwort auf `initialize` (10 s).
    pub init_timeout: Duration,
    /// Frist für die Antwort auf `shutdown` (3 s).
    pub shutdown_timeout: Duration,
    /// Frist nach `exit` + stdin schließen, bis der Baum beendet wird (2 s).
    pub exit_grace: Duration,
    /// Wartezeiten vor dem 1., 2., 3. automatischen Neustart (1 s, 5 s, 30 s).
    pub restart_delays: Vec<Duration>,
    /// Zeitfenster der Neustart-Regel (10 min).
    pub restart_window: Duration,
    /// Höchstzahl automatischer Neustarts im Zeitfenster (3).
    pub max_restarts: usize,
    /// Älteste unzugestellte Nachricht älter als dies ⇒ hängt (10 s).
    pub hang_after: Duration,
    /// Mehr Nachrichten je Sekunde als dies … (10 000)
    pub rate_limit: u32,
    /// … über so viele Sekunden hintereinander ⇒ flutet (5).
    pub rate_seconds: u32,
    /// Ab so vielen wartenden Nachrichten gilt die Ausgabe als gestaut (Ereignisse werden gesammelt).
    pub congestion_messages: usize,
    /// Mehr gesammelte Ereignisse als dies ⇒ hängt.
    pub max_outbox: usize,
    /// Takt der Aufsicht (Fristen, Neustarts, Ereignisse nachliefern).
    pub tick: Duration,
    /// Basisordner der Protokolle (`<log_dir>/addons/<id>.log`); `None` = kein Protokoll.
    pub log_dir: Option<PathBuf>,
    /// Angaben zur App für `initialize`/`app.info`.
    pub app: AppDescription,
    /// Grenzen der Prozessführung.
    pub limits: Limits,
}

impl Default for SupervisorConfig {
    fn default() -> Self {
        Self {
            init_timeout: Duration::from_secs(10),
            shutdown_timeout: Duration::from_secs(3),
            exit_grace: Duration::from_secs(2),
            restart_delays: vec![
                Duration::from_secs(1),
                Duration::from_secs(5),
                Duration::from_secs(30),
            ],
            restart_window: Duration::from_secs(600),
            max_restarts: 3,
            hang_after: Duration::from_secs(10),
            rate_limit: 10_000,
            rate_seconds: 5,
            congestion_messages: 64,
            max_outbox: 10_000,
            tick: Duration::from_millis(100),
            log_dir: None,
            app: AppDescription {
                version: env!("CARGO_PKG_VERSION").to_string(),
                os: current_os(),
                arch: current_arch(),
                locale: "de".to_string(),
                theme: "light".to_string(),
            },
            limits: Limits::default(),
        }
    }
}

// ------------------------------------------------------------------ Zustand nach außen

/// Zustand eines Add-on-Prozesses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Failed,
}

/// Art des Grundes für `stopped`/`failed` (für Oberfläche und Tests; der Klartext steht in `reason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReasonKind {
    /// Vom Nutzer beendet (Schalter, „Neu starten“).
    User,
    /// Add-on wurde ausgeschaltet.
    Disabled,
    /// Vor einem Update beendet.
    Update,
    /// Vor dem Entfernen beendet.
    Removed,
    /// App wird beendet.
    AppExit,
    /// Add-on hat sich selbst mit Code 0 beendet (ohne `shutdown`).
    SelfExit,
    /// Unerwartet beendet (Code ≠ 0, Signal).
    Crashed,
    /// Programm nicht startbar (fehlt, keine Rechte …).
    SpawnFailed,
    /// Nötige Laufzeit (`requires`) nicht gefunden.
    Requirement,
    /// Kein `run` für diese Plattform.
    Platform,
    /// Keine Antwort auf `initialize` innerhalb der Frist.
    InitTimeout,
    /// `initialize` abgelehnt bzw. vor der Antwort beendet.
    InitFailed,
    /// API-Version passt nicht.
    Incompatible,
    /// Liest keine Eingaben mehr.
    Hung,
    /// Zu viele Nachrichten.
    Flooding,
    /// Zeile > 32 MB.
    Overflow,
}

impl ReasonKind {
    /// Gilt dieser Grund als Absturz, für den die Neustart-Regel greift?
    fn restartable(self) -> bool {
        matches!(
            self,
            ReasonKind::Crashed | ReasonKind::Hung | ReasonKind::Flooding | ReasonKind::Overflow
        )
    }
}

/// Grund eines gewollten Beendens ([`Supervisor::stop`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopKind {
    User,
    Disabled,
    Update,
    Removed,
    AppExit,
}

impl StopKind {
    fn reason(self) -> (ReasonKind, &'static str) {
        match self {
            StopKind::User => (ReasonKind::User, "Beendet."),
            StopKind::Disabled => (ReasonKind::Disabled, "Ausgeschaltet."),
            StopKind::Update => (ReasonKind::Update, "Für ein Update beendet."),
            StopKind::Removed => (ReasonKind::Removed, "Entfernt."),
            StopKind::AppExit => (ReasonKind::AppExit, "VisuTeX wurde beendet."),
        }
    }
}

/// Zustand für Oberfläche und Tauri-Befehl `addons_runtime_status` (Ereignis `addon-status`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub id: String,
    pub name: String,
    pub state: RunState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_kind: Option<ReasonKind>,
    /// Klartext (Deutsch) zum Grund.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Startart aus dem Manifest: `onActivate` | `onCommand`.
    pub start: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// Seit wann der Zustand gilt (ms seit 1970).
    pub since: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signal: Option<i32>,
    /// Automatische Neustarts im laufenden Zeitfenster.
    pub restarts: usize,
    /// Geplanter automatischer Neustart (ms seit 1970).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restart_at: Option<u64>,
    /// Einmaliger Hinweis „schreibt Text auf die Standardausgabe; bitte stderr verwenden“.
    pub garbage_hint: bool,
    /// Offene Anfragen VisuTeX → Add-on (z. B. `command.execute`).
    pub pending_requests: usize,
    /// Alter der ältesten offenen Anfrage VisuTeX → Add-on (ms) – für „antwortet nicht“ (AD-8).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oldest_request_ms: Option<u64>,
    /// Offene Anfragen Add-on → VisuTeX.
    pub open_incoming: usize,
    /// Entwicklermodus (kein automatischer Neustart).
    pub dev_mode: bool,
}

/// Empfänger für Zustandswechsel (in der App: Tauri-Ereignis `addon-status` an alle Fenster).
pub type StatusListener = Arc<dyn Fn(&RuntimeStatus) + Send + Sync>;

/// Was der Supervisor von der App braucht.
#[derive(Clone)]
pub struct HostServices {
    pub dispatch: Arc<dyn HostDispatch>,
    pub windows: Arc<dyn WindowList>,
    pub on_status: Option<StatusListener>,
}

/// Ein installiertes Code-Add-on, so wie es gestartet werden soll.
#[derive(Clone, Debug, PartialEq)]
pub struct AddonDefinition {
    pub id: String,
    pub name: String,
    pub version: String,
    pub manifest: AddonManifest,
    /// Ordner des Add-ons (`${addonDir}`).
    pub addon_dir: PathBuf,
    /// `<App-Daten>/addons-data/<id>/` (`${dataDir}`, wird angelegt).
    pub data_dir: PathBuf,
    /// Entwicklermodus: absolute `command`-Pfade erlaubt, kein automatischer Neustart.
    pub dev_mode: bool,
}

impl AddonDefinition {
    pub fn from_manifest(manifest: AddonManifest, addon_dir: PathBuf, data_dir: PathBuf) -> Self {
        Self {
            id: manifest.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            manifest,
            addon_dir,
            data_dir,
            dev_mode: false,
        }
    }

    /// Startart (`onActivate` als Vorgabe).
    pub fn start_mode(&self) -> String {
        match self.manifest.run.as_ref().map(|run| run.start.as_str()) {
            Some("onCommand") => "onCommand".to_string(),
            _ => "onActivate".to_string(),
        }
    }

    /// Startet das Add-on erst beim ersten Befehl?
    pub fn starts_on_command(&self) -> bool {
        self.start_mode() == "onCommand"
    }
}

// ------------------------------------------------------------------ reine Bausteine

/// Neustart-Regel (A.6.2): höchstens `max` automatische Neustarts im Zeitfenster, Wartezeiten
/// `delays` (der letzte Wert gilt für alle weiteren).
#[derive(Clone, Debug)]
pub struct RestartPolicy {
    window: Duration,
    max: usize,
    delays: Vec<Duration>,
    restarts: VecDeque<Instant>,
}

impl RestartPolicy {
    pub fn new(window: Duration, max: usize, delays: Vec<Duration>) -> Self {
        Self {
            window,
            max,
            delays,
            restarts: VecDeque::new(),
        }
    }

    fn prune(&mut self, now: Instant) {
        while let Some(first) = self.restarts.front() {
            if now.saturating_duration_since(*first) >= self.window {
                self.restarts.pop_front();
            } else {
                break;
            }
        }
    }

    /// Ein Absturz um `now`: Wartezeit bis zum Neustart oder `None` (Grenze erreicht).
    pub fn on_crash(&mut self, now: Instant) -> Option<Duration> {
        self.prune(now);
        if self.restarts.len() >= self.max {
            return None;
        }
        let delay = self
            .delays
            .get(self.restarts.len())
            .or(self.delays.last())
            .copied()
            .unwrap_or(Duration::from_secs(1));
        self.restarts.push_back(now);
        Some(delay)
    }

    /// Neustarts im Zeitfenster bis `now`.
    pub fn recent(&mut self, now: Instant) -> usize {
        self.prune(now);
        self.restarts.len()
    }

    /// Zähler zurücksetzen (Neustart von Hand).
    pub fn reset(&mut self) {
        self.restarts.clear();
    }
}

/// Rate-Regel (A.6.2): mehr als `limit` Nachrichten je Sekunde über `seconds` Sekunden hintereinander.
#[derive(Clone, Debug)]
pub struct RateGuard {
    limit: u32,
    seconds: u32,
    bucket_start: Option<Instant>,
    count: u32,
    over: u32,
}

impl RateGuard {
    pub fn new(limit: u32, seconds: u32) -> Self {
        Self {
            limit,
            seconds: seconds.max(1),
            bucket_start: None,
            count: 0,
            over: 0,
        }
    }

    /// Eine Nachricht um `now`; `true` = flutet.
    pub fn note(&mut self, now: Instant) -> bool {
        let start = *self.bucket_start.get_or_insert(now);
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= Duration::from_secs(1) {
            if self.count > self.limit && elapsed < Duration::from_secs(2) {
                self.over = self.over.saturating_add(1);
            } else {
                // Sekunde unter der Grenze (oder ganz still) – Folge unterbrochen.
                self.over = 0;
            }
            self.bucket_start = Some(now);
            self.count = 0;
        }
        self.count = self.count.saturating_add(1);
        self.over >= self.seconds
            || (self.count > self.limit && self.over.saturating_add(1) >= self.seconds)
    }
}

/// Ereignisse, die nicht sofort zustellbar sind (Ausgabe gestaut). `documentChanged`/`selectionChanged`
/// werden je Fenster zusammengefasst (nur das letzte bleibt, A.4.6); andere nie verworfen.
#[derive(Clone, Debug, Default)]
pub struct EventOutbox {
    items: VecDeque<(String, Option<String>, Value)>,
}

/// Ereignisse, die bei Stau zusammengefasst werden.
pub const COALESCED_EVENTS: &[&str] = &["documentChanged", "selectionChanged"];

impl EventOutbox {
    /// `event` ohne Präfix `event.`; das Fenster steht in `params.window`.
    pub fn push(&mut self, event: &str, params: Value) {
        let window = params
            .get("window")
            .and_then(Value::as_str)
            .map(str::to_string);
        if COALESCED_EVENTS.contains(&event) {
            self.items
                .retain(|(name, win, _)| !(name == event && *win == window));
        }
        self.items.push_back((event.to_string(), window, params));
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Ältestes Ereignis entnehmen (Name, Parameter).
    pub fn pop(&mut self) -> Option<(String, Value)> {
        self.items
            .pop_front()
            .map(|(name, _, params)| (name, params))
    }

    /// Ein nicht zugestelltes Ereignis wieder vorn einreihen.
    pub fn unpop(&mut self, event: String, params: Value) {
        let window = params
            .get("window")
            .and_then(Value::as_str)
            .map(str::to_string);
        self.items.push_front((event, window, params));
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

// ------------------------------------------------------------------ Start vorbereiten

/// Aktuelle Einstellungen eines Add-ons: Vorgaben aus dem Manifest, überschrieben durch
/// `<dataDir>/settings.json` (nur Schlüssel aus dem Manifest). AD-10 schreibt diese Datei.
pub fn read_settings(def: &AddonDefinition) -> Map<String, Value> {
    let mut values = Map::new();
    for setting in &def.manifest.settings {
        values.insert(setting.key.clone(), setting.default.clone());
    }
    let stored = std::fs::read_to_string(def.data_dir.join("settings.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    if let Some(Value::Object(stored)) = stored {
        for (key, value) in stored {
            if values.contains_key(&key) {
                values.insert(key, value);
            }
        }
    }
    values
}

/// Werte von Einstellungen des Typs `secret` (werden im Protokoll geschwärzt).
fn secret_values(def: &AddonDefinition, settings: &Map<String, Value>) -> Vec<String> {
    def.manifest
        .settings
        .iter()
        .filter(|setting| setting.kind == "secret")
        .filter_map(|setting| settings.get(&setting.key))
        .filter_map(|value| value.as_str().map(str::to_string))
        .filter(|value| !value.is_empty())
        .collect()
}

/// Baut die Startbeschreibung (ohne Prozess zu starten). `Err` = Grund für `failed`.
pub fn prepare_spawn(
    def: &AddonDefinition,
    config: &SupervisorConfig,
    log: Option<AddonLog>,
) -> Result<SpawnSpec, (ReasonKind, String)> {
    let os = current_os();
    let arch = current_arch();
    let Some(run) = def.manifest.run.as_ref() else {
        return Err((
            ReasonKind::Platform,
            "Das Add-on enthält keinen Programmcode.".to_string(),
        ));
    };
    let Some(platform) = run.resolve(&os, &arch) else {
        return Err((
            ReasonKind::Platform,
            "Nicht für diese Plattform verfügbar.".to_string(),
        ));
    };
    for requirement in &def.manifest.requires {
        let specific = if os == "windows" {
            &requirement.windows_command
        } else {
            &requirement.linux_command
        };
        let program = if specific.trim().is_empty() {
            requirement.command.trim()
        } else {
            specific.trim()
        };
        if program.is_empty() {
            continue;
        }
        if resolve_program(program, &def.addon_dir, def.dev_mode).is_err() {
            let name = if requirement.name.trim().is_empty() {
                program.to_string()
            } else {
                requirement.name.trim().to_string()
            };
            let hint = if requirement.hint.trim().is_empty() {
                String::new()
            } else {
                format!(" Hinweis des Add-ons: {}", requirement.hint.trim())
            };
            return Err((
                ReasonKind::Requirement,
                format!(
                    "„{name}“ wurde nicht gefunden (Programm „{program}“) – das Add-on startet erst, wenn es installiert ist.{hint}"
                ),
            ));
        }
    }
    std::fs::create_dir_all(&def.data_dir).map_err(|error| {
        (
            ReasonKind::SpawnFailed,
            format!("Datenordner des Add-ons nicht anlegbar: {error}"),
        )
    })?;
    let values = Substitutions::new(
        &def.addon_dir.to_string_lossy(),
        &def.data_dir.to_string_lossy(),
        &os,
        &arch,
    );
    let command = substitute(&platform.command, &values);
    // Manifest-Pfade nutzen `/`; unter Windows einheitlich mit `\` (Anzeige im Protokoll).
    let command = if cfg!(windows) {
        command.replace('/', "\\")
    } else {
        command
    };
    let program = resolve_program(&command, &def.addon_dir, def.dev_mode)
        .map_err(|error| (ReasonKind::SpawnFailed, error.to_string()))?;
    let args = platform
        .args
        .iter()
        .map(|arg| substitute(arg, &values))
        .collect();
    let env: BTreeMap<String, String> = run
        .env
        .iter()
        .map(|(key, value)| (key.clone(), substitute(value, &values)))
        .collect();
    let cwd = if run.cwd_is_data() {
        def.data_dir.clone()
    } else {
        def.addon_dir.clone()
    };
    Ok(SpawnSpec {
        addon_id: def.id.clone(),
        program,
        args,
        cwd,
        env,
        vars: VisutexVars {
            api_version: format!("{}.{}", API_VERSION.0, API_VERSION.1),
            app_version: config.app.version.clone(),
            locale: config.app.locale.clone(),
            data_dir: def.data_dir.clone(),
        },
        limits: config.limits.clone(),
        log,
    })
}

// ------------------------------------------------------------------ dynamische Befehle

/// Höchstzahl dynamischer Befehle je Add-on (A.4.5).
pub const MAX_DYNAMIC_COMMANDS: usize = 100;

/// Befehle aus dem `initialize`-Ergebnis prüfen (ungültige werden protokolliert und verworfen).
fn initial_commands(slot: &Slot, raw: Vec<Value>) -> Vec<Value> {
    let mut list: Vec<Value> = Vec::new();
    for value in raw {
        match checked_command(slot, value) {
            Ok(command) if list.len() < MAX_DYNAMIC_COMMANDS => {
                let id = command.get("id").cloned();
                list.retain(|existing| existing.get("id") != id.as_ref());
                list.push(command);
            }
            Ok(_) => {
                slot.host_log(
                    "Befehl aus „initialize“ verworfen: höchstens 100 dynamische Befehle",
                );
            }
            Err(error) => {
                slot.host_log(&format!(
                    "Befehl aus „initialize“ verworfen: {}",
                    error.message
                ));
            }
        }
    }
    list
}

fn checked_command(slot: &Slot, value: Value) -> Result<Value, RpcError> {
    let invalid = |text: String| rpc(ErrorCode::InvalidParams, text);
    let mut command: CommandSpec =
        serde_json::from_value(value).map_err(|error| invalid(error.to_string()))?;
    normalize_command(&mut command, &slot.def.name, false).map_err(invalid)?;
    if slot
        .def
        .manifest
        .commands
        .iter()
        .any(|existing| existing.id == command.id)
    {
        return Err(invalid(format!(
            "Der Befehl „{}“ steht schon im Manifest.",
            command.id
        )));
    }
    serde_json::to_value(command).map_err(|error| rpc(ErrorCode::InternalError, error.to_string()))
}

/// `commands.register`: neuer oder ersetzter dynamischer Befehl.
fn register_command(slot: &mut Slot, params: Value) -> Result<Value, RpcError> {
    let command = checked_command(slot, params)?;
    let id = command.get("id").cloned();
    if let Some(existing) = slot
        .dynamic_commands
        .iter_mut()
        .find(|existing| existing.get("id") == id.as_ref())
    {
        *existing = command.clone();
    } else if slot.dynamic_commands.len() >= MAX_DYNAMIC_COMMANDS {
        return Err(rpc(
            ErrorCode::TooLarge,
            format!("Höchstens {MAX_DYNAMIC_COMMANDS} dynamische Befehle je Add-on."),
        ));
    } else {
        slot.dynamic_commands.push(command.clone());
    }
    Ok(json!({ "command": command }))
}

/// `commands.unregister`: dynamischen Befehl entfernen (unbekannt → `removed: false`).
fn unregister_command(slot: &mut Slot, params: Value) -> Result<Value, RpcError> {
    let params: IdParams = serde_json::from_value(params)
        .map_err(|error| rpc(ErrorCode::InvalidParams, error.to_string()))?;
    let before = slot.dynamic_commands.len();
    slot.dynamic_commands
        .retain(|command| command.get("id").and_then(Value::as_str) != Some(params.id.as_str()));
    Ok(json!({ "removed": slot.dynamic_commands.len() != before }))
}

// ------------------------------------------------------------------ innerer Zustand

type Outcome = Result<Value, RpcError>;

struct Outgoing {
    method: String,
    sent: Instant,
    reply: Option<mpsc::SyncSender<Outcome>>,
}

struct Slot {
    def: AddonDefinition,
    state: RunState,
    reason_kind: Option<ReasonKind>,
    reason: Option<String>,
    since: SystemTime,
    generation: u64,
    process: Option<Arc<AddonProcess>>,
    pid: Option<u32>,
    exit_code: Option<i32>,
    signal: Option<i32>,
    initialized: bool,
    init_request: Option<i64>,
    init_deadline: Option<Instant>,
    /// Gewolltes Beenden läuft (kein Neustart).
    stop_intent: Option<StopKind>,
    /// VisuTeX hat das Add-on wegen eines Fehlers beendet (Grund für `failed`).
    kill_reason: Option<(ReasonKind, String)>,
    next_id: i64,
    pending: HashMap<i64, Outgoing>,
    incoming: usize,
    restart: RestartPolicy,
    restart_at: Option<(Instant, SystemTime)>,
    /// Der geplante Neustart ist ausgelöst (Start-Thread läuft); `restart_at` bleibt bis dahin sichtbar.
    restart_launched: bool,
    outbox: EventOutbox,
    rate: RateGuard,
    garbage_hint: bool,
    dynamic_commands: Vec<Value>,
    log: Option<AddonLog>,
    /// Mitschnitt aller Nachrichten (nur im Entwicklermodus, `<id>.trace.jsonl`).
    trace: Option<AddonLog>,
}

impl Slot {
    fn new(def: AddonDefinition, config: &SupervisorConfig) -> Self {
        Self {
            def,
            state: RunState::Stopped,
            reason_kind: None,
            reason: None,
            since: SystemTime::now(),
            generation: 0,
            process: None,
            pid: None,
            exit_code: None,
            signal: None,
            initialized: false,
            init_request: None,
            init_deadline: None,
            stop_intent: None,
            kill_reason: None,
            next_id: 1,
            pending: HashMap::new(),
            incoming: 0,
            restart: RestartPolicy::new(
                config.restart_window,
                config.max_restarts,
                config.restart_delays.clone(),
            ),
            restart_at: None,
            restart_launched: false,
            outbox: EventOutbox::default(),
            rate: RateGuard::new(config.rate_limit, config.rate_seconds),
            garbage_hint: false,
            dynamic_commands: Vec::new(),
            log: None,
            trace: None,
        }
    }

    fn set_state(&mut self, state: RunState, reason: Option<(ReasonKind, String)>) {
        self.state = state;
        match reason {
            Some((kind, text)) => {
                self.reason_kind = Some(kind);
                self.reason = Some(text);
            }
            None => {
                self.reason_kind = None;
                self.reason = None;
            }
        }
        self.since = SystemTime::now();
    }

    fn host_log(&self, text: &str) {
        if let Some(log) = &self.log {
            log.log(LogSource::Host, text);
        }
    }

    fn status(&mut self) -> RuntimeStatus {
        let now = Instant::now();
        let oldest = self
            .pending
            .iter()
            .filter(|(id, _)| Some(**id) != self.init_request)
            .map(|(_, outgoing)| now.saturating_duration_since(outgoing.sent))
            .max();
        RuntimeStatus {
            id: self.def.id.clone(),
            name: self.def.name.clone(),
            state: self.state,
            reason_kind: self.reason_kind,
            reason: self.reason.clone(),
            start: self.def.start_mode(),
            pid: self.pid,
            since: epoch_ms(self.since),
            exit_code: self.exit_code,
            signal: self.signal,
            restarts: self.restart.recent(now),
            restart_at: self.restart_at.map(|(_, at)| epoch_ms(at)),
            garbage_hint: self.garbage_hint,
            pending_requests: self
                .pending
                .keys()
                .filter(|id| Some(**id) != self.init_request)
                .count(),
            oldest_request_ms: oldest.map(|age| u64::try_from(age.as_millis()).unwrap_or(u64::MAX)),
            open_incoming: self.incoming,
            dev_mode: self.def.dev_mode,
        }
    }

    fn send(&self, message: &Message) -> Result<(), SendError> {
        if let Some(trace) = &self.trace {
            trace.trace(false, message.to_line().trim_end());
        }
        match &self.process {
            Some(process) => process.send_message(message),
            None => Err(SendError::Closed),
        }
    }

    fn take_id(&mut self) -> i64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    /// Wegen eines Fehlers beenden; der Zustand folgt beim `Exit`-Ereignis.
    fn fail_and_kill(&mut self, kind: ReasonKind, text: String) {
        if self.kill_reason.is_none() && self.stop_intent.is_none() {
            self.host_log(&format!("Wird beendet: {text}"));
            self.kill_reason = Some((kind, text));
        }
        if let Some(process) = &self.process {
            process.kill();
        }
    }

    fn congested(&self, config: &SupervisorConfig) -> bool {
        match &self.process {
            Some(process) => process.backlog().0 >= config.congestion_messages.max(1),
            None => true,
        }
    }

    /// Gesammelte Ereignisse zustellen, solange die Ausgabe nicht gestaut ist.
    fn flush_outbox(&mut self, config: &SupervisorConfig) {
        while !self.outbox.is_empty() && !self.congested(config) {
            let Some((event, params)) = self.outbox.pop() else {
                break;
            };
            let message = Message::notification(&format!("event.{event}"), params.clone());
            match self.send(&message) {
                Ok(()) => {}
                Err(SendError::Full) => {
                    self.outbox.unpop(event, params);
                    break;
                }
                Err(_) => break,
            }
        }
    }
}

#[derive(Default)]
struct Effects {
    statuses: Vec<RuntimeStatus>,
    stopped: Vec<String>,
    restarts: Vec<String>,
    /// Dynamische Befehle geändert: (Add-on, neue Liste)
    commands: Vec<(String, Vec<Value>)>,
}

struct State {
    slots: BTreeMap<String, Slot>,
}

struct Inner {
    config: SupervisorConfig,
    /// Angaben zur App (Sprache/Farbschema ändern sich mit den App-Einstellungen).
    app: RwLock<AppDescription>,
    host: HostServices,
    state: Mutex<State>,
    changed: Condvar,
    closed: AtomicBool,
}

fn epoch_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn rpc(code: ErrorCode, text: impl Into<String>) -> RpcError {
    RpcError::new(code, text)
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Unter der Sperre arbeiten; Zustandsmeldungen, Aufräum- und Neustart-Aufträge danach ohne Sperre.
    fn locked<R>(self: &Arc<Self>, work: impl FnOnce(&mut State, &mut Effects) -> R) -> R {
        let mut effects = Effects::default();
        let result = {
            let mut state = self.lock();
            work(&mut state, &mut effects)
        };
        // Erst die Folgen (Ereignisse, Zustandsmeldungen) ausführen, dann Wartende wecken: wer nach dem
        // Wecken den Zustand liest, sieht auch schon die Wirkung (Review 2, N2)
        self.apply(effects);
        self.changed.notify_all();
        result
    }

    fn app(&self) -> AppDescription {
        match self.app.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn apply(self: &Arc<Self>, effects: Effects) {
        if let Some(listener) = &self.host.on_status {
            for status in &effects.statuses {
                listener(status);
            }
        }
        for (id, commands) in &effects.commands {
            self.host.dispatch.commands_changed(id, commands);
        }
        for id in effects.stopped {
            self.host.dispatch.addon_stopped(&id);
        }
        for id in effects.restarts {
            let inner = Arc::clone(self);
            let _ = thread::Builder::new()
                .name("addon-neustart".to_string())
                .spawn(move || {
                    let _ = inner.start(&id, None);
                });
        }
    }

    // -------------------------------------------------------------- Start

    fn start(self: &Arc<Self>, id: &str, def: Option<AddonDefinition>) -> Result<(), String> {
        if self.closed.load(Ordering::SeqCst) {
            return Err("VisuTeX wird beendet.".to_string());
        }
        let prepared = self.locked(|state, effects| {
            let slot = match (state.slots.get_mut(id), def) {
                (Some(slot), Some(def)) => {
                    slot.def = def;
                    slot
                }
                (Some(slot), None) => slot,
                (None, Some(def)) => {
                    state
                        .slots
                        .insert(id.to_string(), Slot::new(def, &self.config));
                    state
                        .slots
                        .get_mut(id)
                        .ok_or_else(|| "Interner Fehler: Add-on fehlt.".to_string())?
                }
                (None, None) => return Err(format!("Add-on „{id}“ ist nicht registriert.")),
            };
            match slot.state {
                RunState::Starting | RunState::Running => return Ok(None),
                RunState::Stopping => {
                    return Err("Das Add-on wird gerade beendet.".to_string());
                }
                RunState::Stopped | RunState::Failed => {}
            }
            slot.generation = slot.generation.saturating_add(1);
            slot.set_state(RunState::Starting, None);
            slot.restart_at = None;
            slot.restart_launched = false;
            slot.stop_intent = None;
            slot.kill_reason = None;
            slot.initialized = false;
            slot.init_request = None;
            slot.init_deadline = None;
            slot.pending.clear();
            // Offene Add-on-Anfragen der alten Generation zählen nicht mehr (ihre Antworten werden
            // verworfen, ohne den Zähler zu senken) – sonst nach 64 Altlasten dauerhaft `Busy`.
            slot.incoming = 0;
            slot.outbox.clear();
            slot.garbage_hint = false;
            slot.exit_code = None;
            slot.signal = None;
            slot.dynamic_commands.clear();
            slot.rate = RateGuard::new(self.config.rate_limit, self.config.rate_seconds);
            effects.statuses.push(slot.status());
            Ok(Some((slot.generation, slot.def.clone())))
        })?;
        let Some((generation, def)) = prepared else {
            return Ok(());
        };

        // Ohne Sperre: Einstellungen lesen, Protokoll öffnen, Fenster abfragen, Prozess starten.
        let settings = read_settings(&def);
        let log = self.config.log_dir.as_ref().and_then(|dir| {
            AddonLog::open(
                dir,
                &def.id,
                LogConfig {
                    redact: secret_values(&def, &settings),
                    ..LogConfig::default()
                },
            )
            .ok()
        });
        // Entwicklermodus: zusätzlich der Mitschnitt aller Nachrichten (A.6.4)
        let trace = if def.dev_mode {
            self.config.log_dir.as_ref().and_then(|dir| {
                AddonLog::open_trace(
                    dir,
                    &def.id,
                    LogConfig {
                        redact: secret_values(&def, &settings),
                        ..LogConfig::default()
                    },
                )
                .ok()
            })
        } else {
            None
        };
        let windows = self.host.windows.windows();
        let app = self.app();
        let mut spawn_config = self.config.clone();
        spawn_config.app = app.clone();
        let spawned = prepare_spawn(&def, &spawn_config, log.clone()).and_then(|spec| {
            AddonProcess::spawn(spec).map_err(|error| (ReasonKind::SpawnFailed, error.to_string()))
        });

        let mut runner = None;
        let result = self.locked(|state, effects| {
            let Some(slot) = state.slots.get_mut(&def.id) else {
                return Err("Das Add-on wurde inzwischen entfernt.".to_string());
            };
            if slot.generation != generation || self.closed.load(Ordering::SeqCst) {
                // Inzwischen gestoppt: ein gerade gestarteter Prozess endet beim Verwerfen.
                return Err("Der Start wurde abgebrochen.".to_string());
            }
            slot.log = log.clone();
            slot.trace = trace.clone();
            match spawned {
                Err((kind, text)) => {
                    slot.host_log(&format!("Start fehlgeschlagen: {text}"));
                    slot.set_state(RunState::Failed, Some((kind, text.clone())));
                    effects.statuses.push(slot.status());
                    Err(text)
                }
                Ok((process, events)) => {
                    let process = Arc::new(process);
                    slot.pid = Some(process.pid());
                    slot.process = Some(Arc::clone(&process));
                    let request_id = slot.take_id();
                    let params = InitializeParams {
                        api_version: format!("{}.{}", API_VERSION.0, API_VERSION.1),
                        app: app.clone(),
                        addon: AddonDescription {
                            id: def.id.clone(),
                            version: def.version.clone(),
                            addon_dir: def.addon_dir.to_string_lossy().into_owned(),
                            data_dir: def.data_dir.to_string_lossy().into_owned(),
                        },
                        settings,
                        windows,
                    };
                    let params = serde_json::to_value(&params).unwrap_or_else(|_| json!({}));
                    slot.pending.insert(
                        request_id,
                        Outgoing {
                            method: "initialize".to_string(),
                            sent: Instant::now(),
                            reply: None,
                        },
                    );
                    slot.init_request = Some(request_id);
                    slot.init_deadline = Some(Instant::now() + self.config.init_timeout);
                    if slot
                        .send(&Message::request(Id::Num(request_id), "initialize", params))
                        .is_err()
                    {
                        slot.fail_and_kill(
                            ReasonKind::InitFailed,
                            "„initialize“ konnte nicht gesendet werden.".to_string(),
                        );
                    }
                    effects.statuses.push(slot.status());
                    runner = Some(events);
                    Ok(())
                }
            }
        });
        if let Some(events) = runner {
            let inner = Arc::clone(self);
            let id = def.id.clone();
            let spawned = thread::Builder::new()
                .name(format!(
                    "addon-{}-aufsicht",
                    id.chars().take(40).collect::<String>()
                ))
                .spawn(move || inner.run_events(&id, generation, events));
            if spawned.is_err() {
                // Ohne Ereignis-Thread ist das Add-on nicht führbar: beenden.
                self.locked(|state, effects| {
                    if let Some(slot) = state.slots.get_mut(&def.id) {
                        if let Some(process) = slot.process.take() {
                            process.kill();
                        }
                        slot.pid = None;
                        slot.set_state(
                            RunState::Failed,
                            Some((
                                ReasonKind::SpawnFailed,
                                "Interner Fehler: Aufsicht nicht startbar.".to_string(),
                            )),
                        );
                        effects.statuses.push(slot.status());
                    }
                });
                return Err("Interner Fehler: Aufsicht nicht startbar.".to_string());
            }
        }
        result
    }

    // -------------------------------------------------------------- Ereignisse des Prozesses

    fn run_events(
        self: Arc<Self>,
        id: &str,
        generation: u64,
        events: mpsc::Receiver<ProcessEvent>,
    ) {
        while let Ok(event) = events.recv() {
            let exit = matches!(event, ProcessEvent::Exit(_));
            self.on_event(id, generation, event);
            if exit {
                break;
            }
        }
    }

    fn on_event(self: &Arc<Self>, id: &str, generation: u64, event: ProcessEvent) {
        match event {
            ProcessEvent::Line(line) => self.on_line(id, generation, &line),
            ProcessEvent::Garbage { hint, .. } => self.locked(|state, effects| {
                if let Some(slot) = state.slots.get_mut(id) {
                    if slot.generation != generation {
                        return;
                    }
                    if slot.rate.note(Instant::now()) {
                        slot.fail_and_kill(
                            ReasonKind::Flooding,
                            "Das Add-on sendet zu viele Nachrichten (mehr als erlaubt je Sekunde)."
                                .to_string(),
                        );
                    }
                    if hint && !slot.garbage_hint {
                        slot.garbage_hint = true;
                        effects.statuses.push(slot.status());
                    }
                }
            }),
            ProcessEvent::Stderr(_) => {}
            ProcessEvent::Overflow => self.locked(|state, _| {
                if let Some(slot) = state.slots.get_mut(id) {
                    if slot.generation == generation {
                        slot.fail_and_kill(
                            ReasonKind::Overflow,
                            "Das Add-on hat eine zu lange Zeile gesendet (über 32 MB).".to_string(),
                        );
                    }
                }
            }),
            ProcessEvent::Exit(info) => self.locked(|state, effects| {
                let Some(slot) = state.slots.get_mut(id) else {
                    return;
                };
                if slot.generation != generation {
                    return;
                }
                let was_initialized = slot.initialized;
                slot.process = None;
                slot.pid = None;
                slot.initialized = false;
                slot.init_request = None;
                slot.init_deadline = None;
                slot.exit_code = info.code;
                slot.signal = info.signal;
                slot.outbox.clear();
                // Dynamische Befehle verschwinden mit dem Prozess (A.4.5)
                slot.dynamic_commands.clear();
                effects.commands.push((id.to_string(), Vec::new()));
                for (_, outgoing) in slot.pending.drain() {
                    if let Some(reply) = outgoing.reply {
                        let _ = reply.try_send(Err(rpc(
                            ErrorCode::InternalError,
                            format!(
                                "Das Add-on wurde beendet, bevor es „{}“ beantwortet hat.",
                                outgoing.method
                            ),
                        )));
                    }
                }
                let code_text = match (info.code, info.signal) {
                    (Some(code), _) => format!("Code {code}"),
                    (None, Some(signal)) => format!("Signal {signal}"),
                    _ => "unbekannter Grund".to_string(),
                };
                slot.host_log(&format!(
                    "Ende: {code_text}, Laufzeit {} ms{}",
                    info.duration.as_millis(),
                    if info.forced { ", erzwungen" } else { "" }
                ));
                let now = Instant::now();
                let outcome: (RunState, ReasonKind, String) =
                    if let Some(kind) = slot.stop_intent.take() {
                        let (reason, text) = kind.reason();
                        (RunState::Stopped, reason, text.to_string())
                    } else if let Some((kind, text)) = slot.kill_reason.take() {
                        (RunState::Failed, kind, text)
                    } else if !was_initialized {
                        (
                            RunState::Failed,
                            ReasonKind::InitFailed,
                            format!("Das Add-on hat sich beim Start beendet ({code_text}) – Protokoll prüfen."),
                        )
                    } else if info.code == Some(0) && !info.forced {
                        (
                            RunState::Stopped,
                            ReasonKind::SelfExit,
                            "Das Add-on hat sich selbst beendet.".to_string(),
                        )
                    } else {
                        (
                            RunState::Failed,
                            ReasonKind::Crashed,
                            format!("Das Add-on wurde unerwartet beendet ({code_text})."),
                        )
                    };
                let (state_after, kind, mut text) = outcome;
                slot.restart_at = None;
                slot.restart_launched = false;
                if state_after == RunState::Failed && kind.restartable() {
                    if slot.def.dev_mode {
                        text.push_str(" Entwicklermodus: kein automatischer Neustart.");
                    } else if self.closed.load(Ordering::SeqCst) {
                        // App wird beendet: kein Neustart.
                    } else {
                        match slot.restart.on_crash(now) {
                            Some(delay) => {
                                slot.restart_at = Some((now + delay, SystemTime::now() + delay));
                                text.push_str(&format!(
                                    " Automatischer Neustart in {} s.",
                                    delay.as_secs().max(1)
                                ));
                                slot.host_log(&format!("Neustart geplant in {} ms", delay.as_millis()));
                            }
                            None => {
                                text.push_str(&format!(
                                    " Nach {} automatischen Neustarts in {} Minuten wird es nicht mehr von selbst gestartet – bitte von Hand neu starten.",
                                    self.config.max_restarts,
                                    (self.config.restart_window.as_secs() / 60).max(1)
                                ));
                                slot.host_log("Neustart-Grenze erreicht");
                            }
                        }
                    }
                }
                slot.set_state(state_after, Some((kind, text)));
                effects.statuses.push(slot.status());
                effects.stopped.push(id.to_string());
            }),
        }
    }

    fn on_line(self: &Arc<Self>, id: &str, generation: u64, line: &str) {
        let parsed = parse_message(line);
        // Arbeit, die ohne Sperre erledigt wird: Anfrage an HostDispatch bzw. Fensterliste.
        let mut job: Option<(RequestContext, Request, bool)> = None;
        let mut cancel: Option<Id> = None;
        self.locked(|state, effects| {
            let Some(slot) = state.slots.get_mut(id) else {
                return;
            };
            if slot.generation != generation || slot.process.is_none() {
                return;
            }
            if let Some(trace) = &slot.trace {
                trace.trace(true, line);
            }
            if slot.rate.note(Instant::now()) {
                slot.fail_and_kill(
                    ReasonKind::Flooding,
                    "Das Add-on sendet zu viele Nachrichten (mehr als erlaubt je Sekunde)."
                        .to_string(),
                );
                return;
            }
            let message = match parsed {
                Ok(message) => message,
                Err(error) => {
                    slot.host_log(&format!("Ungültige Nachricht: {}", error.error.message));
                    if error.id.is_some() {
                        let _ = slot.send(&error.to_message());
                    }
                    return;
                }
            };
            match &message {
                Message::Response { id: rid, result } => {
                    self.on_response(slot, rid, Ok(result.clone()), effects);
                    return;
                }
                Message::Error {
                    id: Some(rid),
                    error,
                } => {
                    self.on_response(slot, rid, Err(error.clone()), effects);
                    return;
                }
                Message::Error { id: None, error } => {
                    slot.host_log(&format!("Fehlermeldung des Add-ons: {}", error.message));
                    return;
                }
                Message::Request { .. } | Message::Notification { .. } => {}
            }
            let spec = match validate_incoming(Receiver::Host, &message, slot.initialized) {
                Ok(spec) => spec,
                Err(error) => {
                    if matches!(message, Message::Request { .. }) {
                        let _ = slot.send(&error.to_message());
                    } else {
                        slot.host_log(&format!(
                            "Benachrichtigung verworfen: {}",
                            error.error.message
                        ));
                    }
                    return;
                }
            };
            let Some(spec) = spec else {
                return;
            };
            match message {
                Message::Notification { method, params } => match method.as_str() {
                    "$/log" => {
                        if let Ok(log) = serde_json::from_value::<LogParams>(params) {
                            let level = match log.level {
                                LogLevel::Debug => "debug",
                                LogLevel::Info => "info",
                                LogLevel::Warn => "warn",
                                LogLevel::Error => "error",
                            };
                            if let Some(file) = &slot.log {
                                file.log(LogSource::Addon, &format!("[{level}] {}", log.message));
                            }
                        }
                    }
                    "$/cancelRequest" => {
                        if let Ok(params) = serde_json::from_value::<CancelParams>(params) {
                            cancel = Some(params.id);
                        }
                    }
                    _ => {}
                },
                Message::Request {
                    id: request_id,
                    method,
                    params,
                } => match spec.name {
                    "ping" => {
                        let _ = slot.send(&Message::response(request_id, json!({})));
                    }
                    "app.info" => {
                        let app = self.app();
                        let info =
                            AppInfo::new(&app.version, &app.os, &app.arch, &app.locale, &app.theme);
                        let value = serde_json::to_value(info).unwrap_or_else(|_| json!({}));
                        let _ = slot.send(&Message::response(request_id, value));
                    }
                    "commands.register" | "commands.unregister" => {
                        let outcome = if spec.name == "commands.register" {
                            register_command(slot, params)
                        } else {
                            unregister_command(slot, params)
                        };
                        let message = match outcome {
                            Ok(value) => {
                                effects
                                    .commands
                                    .push((slot.def.id.clone(), slot.dynamic_commands.clone()));
                                Message::response(request_id, value)
                            }
                            Err(error) => Message::error(Some(request_id), error),
                        };
                        let _ = slot.send(&message);
                    }
                    _ => {
                        if slot.incoming >= MAX_OPEN_REQUESTS {
                            let _ = slot.send(&Message::error(
                                Some(request_id),
                                rpc(
                                    ErrorCode::Busy,
                                    format!(
                                        "Zu viele offene Anfragen (höchstens {MAX_OPEN_REQUESTS})."
                                    ),
                                ),
                            ));
                            return;
                        }
                        slot.incoming = slot.incoming.saturating_add(1);
                        let window_list = spec.name == "window.list";
                        job = Some((
                            RequestContext {
                                addon_id: slot.def.id.clone(),
                                addon_name: slot.def.name.clone(),
                                request_id,
                                generation,
                                addon: Arc::new(slot.def.clone()),
                            },
                            Request { method, params },
                            window_list,
                        ));
                    }
                },
                _ => {}
            }
        });
        if let Some(request_id) = cancel {
            self.host.dispatch.cancel(id, generation, &request_id);
        }
        if let Some((ctx, request, window_list)) = job {
            self.run_job(id, generation, ctx, request, window_list);
        }
    }

    fn on_response(
        self: &Arc<Self>,
        slot: &mut Slot,
        rid: &Id,
        outcome: Outcome,
        effects: &mut Effects,
    ) {
        let Id::Num(number) = rid else {
            slot.host_log("Antwort mit unbekannter ID verworfen");
            return;
        };
        let Some(outgoing) = slot.pending.remove(number) else {
            slot.host_log("Antwort ohne passende Anfrage verworfen");
            return;
        };
        if slot.init_request == Some(*number) {
            slot.init_request = None;
            slot.init_deadline = None;
            match outcome {
                Err(error) => slot.fail_and_kill(
                    ReasonKind::InitFailed,
                    format!("Das Add-on hat den Start abgelehnt: {}", error.message),
                ),
                Ok(value) => match serde_json::from_value::<InitializeResult>(value) {
                    Err(error) => slot.fail_and_kill(
                        ReasonKind::InitFailed,
                        format!("Ungültige Antwort auf „initialize“: {error}"),
                    ),
                    Ok(result) => match result.negotiated_version() {
                        Err(text) => slot.fail_and_kill(ReasonKind::Incompatible, text),
                        Ok(_) => {
                            slot.initialized = true;
                            slot.dynamic_commands = initial_commands(slot, result.commands);
                            effects
                                .commands
                                .push((slot.def.id.clone(), slot.dynamic_commands.clone()));
                            let _ = slot.send(&Message::notification("initialized", json!({})));
                            if slot.state == RunState::Starting {
                                slot.set_state(RunState::Running, None);
                            }
                            slot.host_log("Bereit (initialize beantwortet)");
                            effects.statuses.push(slot.status());
                        }
                    },
                },
            }
            return;
        }
        if let Some(reply) = outgoing.reply {
            let _ = reply.try_send(outcome);
        }
        effects.statuses.push(slot.status());
    }

    /// Eine Add-on-Anfrage auf einem eigenen Thread ausführen (blockiert weder Leser noch Sperre).
    fn run_job(
        self: &Arc<Self>,
        id: &str,
        generation: u64,
        ctx: RequestContext,
        request: Request,
        window_list: bool,
    ) {
        let weak: Weak<Inner> = Arc::downgrade(self);
        let addon = id.to_string();
        let request_id = ctx.request_id.clone();
        let reply = ReplySender::new(move |outcome: Outcome| {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            inner.locked(|state, _| {
                let Some(slot) = state.slots.get_mut(&addon) else {
                    return;
                };
                if slot.generation != generation {
                    return;
                }
                slot.incoming = slot.incoming.saturating_sub(1);
                let message = match outcome {
                    Ok(value) => Message::response(request_id, value),
                    Err(error) => Message::error(Some(request_id), error),
                };
                if slot.send(&message).is_err() {
                    slot.host_log("Antwort an das Add-on nicht zustellbar");
                }
            });
        });
        let inner = Arc::clone(self);
        let worker = thread::Builder::new()
            .name("addon-anfrage".to_string())
            .spawn(move || {
                if window_list {
                    let windows = inner.host.windows.windows();
                    reply.ok(serde_json::to_value(windows).unwrap_or_else(|_| json!([])));
                } else {
                    inner.host.dispatch.dispatch(&ctx, request, reply);
                }
            });
        // Gelingt kein Thread, wird `reply` beim Verwerfen mit InternalError beantwortet.
        drop(worker);
    }

    // -------------------------------------------------------------- Takt

    /// Wartet höchstens `timeout`, solange kein Add-on läuft und kein Neustart geplant ist (jede
    /// Zustandsänderung weckt über `changed`).
    fn wait_for_work(&self, timeout: Duration) {
        let idle = |state: &mut State| {
            state
                .slots
                .values()
                .all(|slot| slot.process.is_none() && slot.restart_at.is_none())
        };
        let guard = self.lock();
        let _ = self
            .changed
            .wait_timeout_while(guard, timeout, idle)
            .unwrap_or_else(PoisonError::into_inner);
    }

    fn tick(self: &Arc<Self>) {
        let now = Instant::now();
        let closed = self.closed.load(Ordering::SeqCst);
        self.locked(|state, effects| {
            for (id, slot) in state.slots.iter_mut() {
                if slot.process.is_some() && slot.stop_intent.is_none() {
                    if let Some(deadline) = slot.init_deadline {
                        if now >= deadline && !slot.initialized {
                            slot.init_deadline = None;
                            slot.fail_and_kill(
                                ReasonKind::InitTimeout,
                                format!(
                                    "Das Add-on antwortet nicht auf „initialize“ ({} s) – Protokoll prüfen.",
                                    self.config.init_timeout.as_secs().max(1)
                                ),
                            );
                        }
                    }
                    let hung = slot
                        .process
                        .as_ref()
                        .and_then(|process| process.oldest_pending_age())
                        .is_some_and(|age| age > self.config.hang_after);
                    if hung || slot.outbox.len() > self.config.max_outbox {
                        slot.fail_and_kill(
                            ReasonKind::Hung,
                            format!(
                                "Das Add-on liest keine Nachrichten mehr (über {} s) und gilt als hängend.",
                                self.config.hang_after.as_secs().max(1)
                            ),
                        );
                    } else if slot.initialized {
                        slot.flush_outbox(&self.config);
                    }
                }
                if let Some((at, _)) = slot.restart_at {
                    if closed {
                        slot.restart_at = None;
                        slot.restart_launched = false;
                    } else if now >= at && slot.state == RunState::Failed && !slot.restart_launched
                    {
                        slot.restart_launched = true;
                        slot.host_log("Automatischer Neustart");
                        effects.restarts.push(id.clone());
                    }
                }
            }
        });
    }

    // -------------------------------------------------------------- Beenden

    fn stop(
        self: &Arc<Self>,
        id: &str,
        kind: StopKind,
        shutdown_timeout: Duration,
        exit_grace: Duration,
    ) {
        enum Next {
            Done,
            Wait,
            Shutdown(Arc<AddonProcess>, Option<mpsc::Receiver<Outcome>>, u64),
        }
        let next = self.locked(|state, effects| {
            let Some(slot) = state.slots.get_mut(id) else {
                return Next::Done;
            };
            slot.restart_at = None;
            slot.restart_launched = false;
            match slot.state {
                RunState::Stopping => return Next::Wait,
                RunState::Stopped | RunState::Failed if slot.process.is_none() => {
                    // Nichts läuft; ein geplanter Neustart entfällt. `failed` bleibt sichtbar,
                    // außer bei gewolltem Aus/Entfernen/Update.
                    if slot.state == RunState::Failed && kind != StopKind::AppExit {
                        let (reason, text) = kind.reason();
                        slot.set_state(RunState::Stopped, Some((reason, text.to_string())));
                        effects.statuses.push(slot.status());
                    }
                    return Next::Done;
                }
                _ => {}
            }
            let Some(process) = slot.process.clone() else {
                // Start läuft noch (Prozess entsteht gerade): Generation erhöhen bricht ihn ab.
                slot.generation = slot.generation.saturating_add(1);
                let (reason, text) = kind.reason();
                slot.set_state(RunState::Stopped, Some((reason, text.to_string())));
                effects.statuses.push(slot.status());
                return Next::Done;
            };
            slot.stop_intent = Some(kind);
            slot.set_state(RunState::Stopping, None);
            slot.host_log("Beenden angefordert");
            let mut receiver = None;
            if slot.initialized {
                let request_id = slot.take_id();
                let (tx, rx) = mpsc::sync_channel(1);
                slot.pending.insert(
                    request_id,
                    Outgoing {
                        method: "shutdown".to_string(),
                        sent: Instant::now(),
                        reply: Some(tx),
                    },
                );
                if slot
                    .send(&Message::request(
                        Id::Num(request_id),
                        "shutdown",
                        json!({}),
                    ))
                    .is_ok()
                {
                    receiver = Some(rx);
                }
            }
            effects.statuses.push(slot.status());
            Next::Shutdown(process, receiver, slot.generation)
        });
        let (process, receiver, generation) = match next {
            Next::Done => return,
            Next::Wait => {
                self.wait_not_stopping(id, shutdown_timeout + exit_grace + Duration::from_secs(8));
                return;
            }
            Next::Shutdown(process, receiver, generation) => (process, receiver, generation),
        };
        if let Some(receiver) = receiver {
            match receiver.recv_timeout(shutdown_timeout) {
                Ok(_) | Err(RecvTimeoutError::Disconnected) => {}
                Err(RecvTimeoutError::Timeout) => {
                    self.locked(|state, _| {
                        if let Some(slot) = state.slots.get(id) {
                            slot.host_log("Keine Antwort auf „shutdown“ innerhalb der Frist");
                        }
                    });
                }
            }
        }
        self.locked(|state, _| {
            if let Some(slot) = state.slots.get(id) {
                if slot.generation == generation {
                    let _ = slot.send(&Message::notification("exit", json!({})));
                }
            }
        });
        // stdin schließen → Frist → Baum beenden (blockiert ohne Sperre).
        let _ = process.terminate(exit_grace);
        drop(process);
        if !self.wait_not_stopping(id, Duration::from_secs(5)) {
            // Exit-Ereignis kam nicht an (sollte nie geschehen): Zustand trotzdem abschließen.
            self.locked(|state, effects| {
                if let Some(slot) = state.slots.get_mut(id) {
                    if slot.generation == generation && slot.state == RunState::Stopping {
                        slot.process = None;
                        slot.pid = None;
                        slot.initialized = false;
                        let (reason, text) = kind.reason();
                        slot.stop_intent = None;
                        slot.set_state(RunState::Stopped, Some((reason, text.to_string())));
                        effects.statuses.push(slot.status());
                        effects.stopped.push(id.to_string());
                    }
                }
            });
        }
    }

    /// Wartet, bis das Add-on nicht mehr `stopping` ist. `false` bei Fristablauf.
    fn wait_not_stopping(&self, id: &str, timeout: Duration) -> bool {
        let guard = self.lock();
        let (guard, _) = self
            .changed
            .wait_timeout_while(guard, timeout, |state| {
                state
                    .slots
                    .get(id)
                    .is_some_and(|slot| slot.state == RunState::Stopping)
            })
            .unwrap_or_else(PoisonError::into_inner);
        !guard
            .slots
            .get(id)
            .is_some_and(|slot| slot.state == RunState::Stopping)
    }
}

// ------------------------------------------------------------------ öffentliche Schnittstelle

/// Antwort auf eine Anfrage VisuTeX → Add-on.
#[derive(Debug)]
pub struct PendingReply {
    addon_id: String,
    request_id: i64,
    receiver: mpsc::Receiver<Outcome>,
}

impl PendingReply {
    /// ID der Anfrage (für [`Supervisor::cancel_request`]).
    pub fn request_id(&self) -> i64 {
        self.request_id
    }

    pub fn addon_id(&self) -> &str {
        &self.addon_id
    }

    /// Wartet höchstens `timeout`; danach `Timeout` (die Anfrage bleibt offen – abbrechen mit
    /// [`Supervisor::cancel_request`]).
    pub fn wait(&self, timeout: Duration) -> Outcome {
        match self.receiver.recv_timeout(timeout) {
            Ok(outcome) => outcome,
            Err(RecvTimeoutError::Timeout) => Err(rpc(
                ErrorCode::Timeout,
                "Das Add-on hat nicht rechtzeitig geantwortet.",
            )),
            Err(RecvTimeoutError::Disconnected) => {
                Err(rpc(ErrorCode::InternalError, "Das Add-on wurde beendet."))
            }
        }
    }
}

/// Der Supervisor aller Code-Add-ons der App (nicht je Fenster, A.7). Verwerfen beendet alle Prozesse
/// sofort (ohne `shutdown`); geordnet beendet [`Supervisor::shutdown_all`].
pub struct Supervisor {
    inner: Arc<Inner>,
}

impl Supervisor {
    /// Neuer Supervisor; startet den Takt-Thread (`addon-takt`).
    pub fn new(config: SupervisorConfig, host: HostServices) -> Supervisor {
        let inner = Arc::new(Inner {
            app: RwLock::new(config.app.clone()),
            config,
            host,
            state: Mutex::new(State {
                slots: BTreeMap::new(),
            }),
            changed: Condvar::new(),
            closed: AtomicBool::new(false),
        });
        let weak = Arc::downgrade(&inner);
        let tick = inner.config.tick.max(Duration::from_millis(10));
        let _ = thread::Builder::new()
            .name("addon-takt".to_string())
            .spawn(move || loop {
                thread::sleep(tick);
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                // Ohne laufende Prozesse und geplante Neustarts schläft der Takt, bis sich etwas ändert
                inner.wait_for_work(Duration::from_secs(2));
                inner.tick();
            });
        Supervisor { inner }
    }

    /// Add-on bekannt machen bzw. seine Beschreibung aktualisieren, ohne es zu starten (wirkt beim
    /// nächsten Start).
    pub fn register(&self, def: AddonDefinition) {
        let id = def.id.clone();
        self.inner
            .locked(|state, effects| match state.slots.get_mut(&id) {
                Some(slot) => slot.def = def,
                None => {
                    let mut slot = Slot::new(def, &self.inner.config);
                    effects.statuses.push(slot.status());
                    state.slots.insert(id, slot);
                }
            });
    }

    /// Ist das Add-on registriert?
    pub fn is_registered(&self, id: &str) -> bool {
        self.inner.lock().slots.contains_key(id)
    }

    /// Starten (registriert es dabei). Kehrt zurück, sobald der Prozess läuft; `initialize` wird
    /// danach beantwortet (Zustand `running`, siehe [`Supervisor::wait_for`]). Blockiert kurz.
    pub fn start(&self, def: AddonDefinition) -> Result<(), String> {
        let id = def.id.clone();
        self.inner.start(&id, Some(def))
    }

    /// Ein registriertes Add-on starten.
    pub fn start_registered(&self, id: &str) -> Result<(), String> {
        self.inner.start(id, None)
    }

    /// Geordnet beenden (`shutdown` → `exit` → Baum beenden). Blockiert höchstens ≈ 3 s + 2 s + 5 s;
    /// aus `async`-Code in `spawn_blocking`.
    pub fn stop(&self, id: &str, kind: StopKind) {
        let config = &self.inner.config;
        self.inner
            .stop(id, kind, config.shutdown_timeout, config.exit_grace);
    }

    /// Von Hand neu starten: Neustart-Zähler zurücksetzen, beenden, starten.
    pub fn restart(&self, id: &str) -> Result<(), String> {
        if !self.is_registered(id) {
            return Err(format!("Add-on „{id}“ ist nicht registriert."));
        }
        self.stop(id, StopKind::User);
        self.inner.locked(|state, _| {
            if let Some(slot) = state.slots.get_mut(id) {
                slot.restart.reset();
            }
        });
        self.inner.start(id, None)
    }

    /// Beenden und vergessen (Entfernen, Ausschalten).
    pub fn forget(&self, id: &str, kind: StopKind) {
        self.stop(id, kind);
        self.inner.locked(|state, _| {
            state.slots.remove(id);
        });
    }

    pub fn status(&self, id: &str) -> Option<RuntimeStatus> {
        self.inner.lock().slots.get_mut(id).map(Slot::status)
    }

    pub fn statuses(&self) -> Vec<RuntimeStatus> {
        self.inner
            .lock()
            .slots
            .values_mut()
            .map(Slot::status)
            .collect()
    }

    /// Wartet höchstens `timeout`, bis `condition` für den Zustand des Add-ons gilt.
    pub fn wait_for(
        &self,
        id: &str,
        timeout: Duration,
        mut condition: impl FnMut(&RuntimeStatus) -> bool,
    ) -> Option<RuntimeStatus> {
        let deadline = Instant::now() + timeout;
        let mut guard = self.inner.lock();
        loop {
            if let Some(status) = guard.slots.get_mut(id).map(Slot::status) {
                if condition(&status) {
                    return Some(status);
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            // Kurze Wartescheiben: Zustände ändern sich auch durch die Zeit (Alter offener Anfragen).
            let (next, _) = self
                .inner
                .changed
                .wait_timeout(guard, left.min(Duration::from_millis(100)))
                .unwrap_or_else(PoisonError::into_inner);
            guard = next;
        }
    }

    /// Anfrage VisuTeX → Add-on (z. B. `command.execute`). Nur an laufende Add-ons.
    pub fn request(&self, id: &str, method: &str, params: Value) -> Result<PendingReply, RpcError> {
        self.inner.locked(|state, effects| {
            let slot = state.slots.get_mut(id).ok_or_else(|| {
                rpc(
                    ErrorCode::NotFound,
                    format!("Add-on „{id}“ ist nicht aktiv."),
                )
            })?;
            if slot.state != RunState::Running || !slot.initialized {
                return Err(rpc(
                    ErrorCode::Unsupported,
                    format!("Das Add-on „{}“ läuft nicht.", slot.def.name),
                ));
            }
            let request_id = slot.take_id();
            let (tx, rx) = mpsc::sync_channel(1);
            match slot.send(&Message::request(Id::Num(request_id), method, params)) {
                Ok(()) => {}
                Err(SendError::Full) => {
                    return Err(rpc(
                        ErrorCode::Busy,
                        "Das Add-on nimmt gerade keine Nachrichten an.",
                    ))
                }
                Err(error) => return Err(rpc(ErrorCode::InternalError, error.to_string())),
            }
            slot.pending.insert(
                request_id,
                Outgoing {
                    method: method.to_string(),
                    sent: Instant::now(),
                    reply: Some(tx),
                },
            );
            effects.statuses.push(slot.status());
            Ok(PendingReply {
                addon_id: id.to_string(),
                request_id,
                receiver: rx,
            })
        })
    }

    /// Befehl ausführen (A.4.5). Startet ein `onCommand`-Add-on bei Bedarf und wartet dann höchstens
    /// die `initialize`-Frist (+ 2 s) auf `running`. Blockiert; nicht im Haupt-Thread aufrufen.
    pub fn execute_command(
        &self,
        id: &str,
        command: &str,
        window: Option<&str>,
        args: Map<String, Value>,
    ) -> Result<PendingReply, RpcError> {
        let state = self
            .status(id)
            .ok_or_else(|| {
                rpc(
                    ErrorCode::NotFound,
                    format!("Add-on „{id}“ ist nicht aktiv."),
                )
            })?
            .state;
        if matches!(state, RunState::Stopped | RunState::Failed) {
            self.start_registered(id)
                .map_err(|text| rpc(ErrorCode::Unsupported, text))?;
        }
        if state != RunState::Running {
            let wait = self.inner.config.init_timeout + Duration::from_secs(2);
            let ready = self.wait_for(id, wait, |status| {
                matches!(
                    status.state,
                    RunState::Running | RunState::Failed | RunState::Stopped
                )
            });
            if let Some(status) = ready {
                if status.state != RunState::Running {
                    return Err(rpc(
                        ErrorCode::Unsupported,
                        status
                            .reason
                            .unwrap_or_else(|| "Das Add-on läuft nicht.".to_string()),
                    ));
                }
            }
        }
        let mut params = json!({ "command": command, "args": Value::Object(args) });
        if let (Some(window), Some(object)) = (window, params.as_object_mut()) {
            object.insert("window".to_string(), Value::String(window.to_string()));
        }
        self.request(id, "command.execute", params)
    }

    /// Eine Anfrage VisuTeX → Add-on abbrechen (`$/cancelRequest`); die Antwort kommt vom Add-on
    /// (üblicherweise `Cancelled`).
    pub fn cancel_request(&self, id: &str, request_id: i64) -> bool {
        self.inner.locked(|state, _| {
            state.slots.get(id).is_some_and(|slot| {
                slot.pending.contains_key(&request_id)
                    && slot
                        .send(&Message::notification(
                            "$/cancelRequest",
                            json!({ "id": request_id }),
                        ))
                        .is_ok()
            })
        })
    }

    /// Ereignis an alle laufenden Add-ons, die es abonniert haben (`event` ohne Präfix `event.`).
    pub fn send_event(&self, event: &str, params: Value) {
        self.deliver_event(None, event, params);
    }

    /// Ein Geheimnis, das erst jetzt bekannt wird, ab sofort in Protokoll und Mitschnitt des Add-ons
    /// schwärzen (neu gespeicherte `secret`-Einstellung, `ui.input`-Eingabe; Review 2, N5). Beim
    /// nächsten Start stehen gespeicherte Werte ohnehin in der Schwärzungsliste.
    pub fn add_secret(&self, id: &str, secret: &str) {
        let state = self.inner.lock();
        if let Some(slot) = state.slots.get(id) {
            for log in [&slot.log, &slot.trace].into_iter().flatten() {
                log.add_secret(secret);
            }
        }
    }

    /// Ereignis nur an ein Add-on (z. B. `settingsChanged` für dessen eigene Einstellungen), wenn es
    /// läuft und das Ereignis abonniert hat.
    pub fn send_event_to(&self, id: &str, event: &str, params: Value) {
        self.deliver_event(Some(id), event, params);
    }

    fn deliver_event(&self, only: Option<&str>, event: &str, params: Value) {
        let config = &self.inner.config;
        self.inner.locked(|state, _| {
            for slot in state.slots.values_mut() {
                if only.is_some_and(|id| id != slot.def.id) {
                    continue;
                }
                if !slot.initialized
                    || slot.process.is_none()
                    || slot.stop_intent.is_some()
                    || !slot.def.manifest.events.iter().any(|name| name == event)
                {
                    continue;
                }
                if slot.outbox.is_empty() && !slot.congested(config) {
                    let message = Message::notification(&format!("event.{event}"), params.clone());
                    match slot.send(&message) {
                        Ok(()) => continue,
                        Err(SendError::Full) => {}
                        Err(_) => continue,
                    }
                }
                slot.outbox.push(event, params.clone());
            }
        });
    }

    /// Sprache und Farbschema der App (aus den App-Einstellungen des Fensters); gilt für `app.info`
    /// sofort und für `initialize`/`VISUTEX_LOCALE` beim nächsten Start eines Add-ons.
    pub fn set_app_prefs(&self, locale: &str, theme: &str) {
        let mut guard = match self.inner.app.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.locale = locale.to_string();
        guard.theme = theme.to_string();
    }

    /// Aktuelle Angaben zur App.
    pub fn app_description(&self) -> AppDescription {
        self.inner.app()
    }

    /// Dynamische Befehle aus dem `initialize`-Ergebnis und `commands.register` (AD-8).
    pub fn dynamic_commands(&self, id: &str) -> Vec<Value> {
        self.inner
            .lock()
            .slots
            .get(id)
            .map(|slot| slot.dynamic_commands.clone())
            .unwrap_or_default()
    }

    /// Pfad der Protokolldatei (falls Protokolle eingerichtet sind).
    pub fn log_path(&self, id: &str) -> Option<PathBuf> {
        if !is_valid_id(id) {
            return None;
        }
        let dir = self.inner.config.log_dir.as_ref()?;
        Some(dir.join("addons").join(format!("{id}.log")))
    }

    /// Die letzten `lines` Zeilen des Protokolls (vorige Datei eingeschlossen).
    pub fn log_tail(&self, id: &str, lines: usize) -> Result<Vec<String>, String> {
        let path = self
            .log_path(id)
            .ok_or_else(|| "Für dieses Add-on gibt es kein Protokoll.".to_string())?;
        let log = self
            .inner
            .lock()
            .slots
            .get(id)
            .and_then(|slot| slot.log.clone());
        if let Some(log) = log {
            let _ = log.flush(Duration::from_secs(1));
        }
        Ok(tail_lines(&path, lines))
    }

    /// Wird die App beendet?
    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::SeqCst)
    }

    /// App-Ende (A.6.3): keine neuen Starts mehr; alle Add-ons **parallel** geordnet beenden, gesamt
    /// höchstens ≈ `budget`, danach den Rest hart beenden. Mehrfacher Aufruf ist harmlos.
    pub fn shutdown_all(&self, budget: Duration) {
        self.inner.closed.store(true, Ordering::SeqCst);
        let ids: Vec<String> = self
            .inner
            .lock()
            .slots
            .iter()
            .filter(|(_, slot)| slot.process.is_some() || slot.state == RunState::Starting)
            .map(|(id, _)| id.clone())
            .collect();
        let shutdown_timeout = (budget * 2 / 3).min(self.inner.config.shutdown_timeout);
        let exit_grace = budget
            .saturating_sub(shutdown_timeout)
            .min(self.inner.config.exit_grace);
        let deadline = Instant::now() + budget + Duration::from_millis(500);
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let mut started = 0usize;
        for id in &ids {
            let inner = Arc::clone(&self.inner);
            let id = id.clone();
            let done = done_tx.clone();
            if thread::Builder::new()
                .name("addon-ende".to_string())
                .spawn(move || {
                    inner.stop(&id, StopKind::AppExit, shutdown_timeout, exit_grace);
                    let _ = done.send(());
                })
                .is_ok()
            {
                started += 1;
            }
        }
        drop(done_tx);
        for _ in 0..started {
            let left = deadline.saturating_duration_since(Instant::now());
            if done_rx.recv_timeout(left).is_err() {
                break;
            }
        }
        self.kill_all();
        // Protokolle vollständig schreiben, bevor der App-Prozess endet.
        let logs: Vec<AddonLog> = self
            .inner
            .lock()
            .slots
            .values()
            .filter_map(|slot| slot.log.clone())
            .collect();
        for log in logs {
            log.log(LogSource::Host, "VisuTeX wird beendet");
            let _ = log.flush(Duration::from_millis(300));
        }
    }

    /// Ein App-Ende fand doch nicht statt (Neustart bzw. Deinstallation gescheitert): wieder Starts
    /// zulassen. Die Add-ons startet danach `app::resume` (gewollter Zustand).
    pub fn reopen(&self) {
        self.inner.closed.store(false, Ordering::SeqCst);
    }

    /// Alle Prozessbäume sofort beenden (ohne `shutdown`).
    pub fn kill_all(&self) {
        let guard = self.inner.lock();
        for slot in guard.slots.values() {
            if let Some(process) = &slot.process {
                process.kill();
            }
        }
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.inner.closed.store(true, Ordering::SeqCst);
        self.kill_all();
    }
}

/// Zustand eines nicht registrierten Add-ons (ausgeschaltet, Plattform fehlt …) für die Verwaltung.
pub fn idle_status(def: &AddonDefinition, reason: Option<(ReasonKind, String)>) -> RuntimeStatus {
    let mut slot = Slot::new(def.clone(), &SupervisorConfig::default());
    slot.set_state(RunState::Stopped, reason);
    slot.status()
}

/// Die letzten `lines` Zeilen aus `<path>.1` und `<path>` (verlustfrei bei ungültigem UTF-8).
fn tail_lines(path: &Path, lines: usize) -> Vec<String> {
    let mut rotated = path.as_os_str().to_owned();
    rotated.push(".1");
    let mut all: VecDeque<String> = VecDeque::new();
    for file in [PathBuf::from(rotated), path.to_path_buf()] {
        if let Ok(bytes) = std::fs::read(&file) {
            for line in String::from_utf8_lossy(&bytes).lines() {
                all.push_back(line.to_string());
                if all.len() > lines {
                    all.pop_front();
                }
            }
        }
    }
    all.into_iter().collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn restart_rule_allows_three_restarts_in_ten_minutes_with_growing_delays() {
        let start = Instant::now();
        let mut policy = RestartPolicy::new(
            Duration::from_secs(600),
            3,
            vec![
                Duration::from_secs(1),
                Duration::from_secs(5),
                Duration::from_secs(30),
            ],
        );
        assert_eq!(policy.on_crash(start), Some(Duration::from_secs(1)));
        assert_eq!(
            policy.on_crash(start + Duration::from_secs(10)),
            Some(Duration::from_secs(5))
        );
        assert_eq!(
            policy.on_crash(start + Duration::from_secs(20)),
            Some(Duration::from_secs(30))
        );
        assert_eq!(policy.on_crash(start + Duration::from_secs(60)), None);
        assert_eq!(policy.recent(start + Duration::from_secs(60)), 3);
        // Nach Ablauf des Fensters zählt der erste Neustart nicht mehr.
        assert_eq!(
            policy.on_crash(start + Duration::from_secs(601)),
            Some(Duration::from_secs(30))
        );
        policy.reset();
        assert_eq!(policy.on_crash(start), Some(Duration::from_secs(1)));
    }

    #[test]
    fn rate_rule_needs_the_limit_exceeded_over_consecutive_seconds() {
        let start = Instant::now();
        let mut guard = RateGuard::new(10, 3);
        let mut flood = false;
        // 2 s zu viel, dann eine ruhige Sekunde → kein Fluten.
        for second in 0..2u64 {
            for n in 0..20u64 {
                flood |= guard.note(start + Duration::from_millis(second * 1000 + n * 10));
            }
        }
        flood |= guard.note(start + Duration::from_millis(2000));
        flood |= guard.note(start + Duration::from_millis(3000));
        assert!(!flood);
        // Dann 3 s hintereinander zu viel → Fluten in der dritten Sekunde.
        let base = start + Duration::from_secs(4);
        let mut flagged_at = None;
        for second in 0..3u64 {
            for n in 0..20u64 {
                if guard.note(base + Duration::from_millis(second * 1000 + n * 10))
                    && flagged_at.is_none()
                {
                    flagged_at = Some(second);
                }
            }
        }
        assert_eq!(flagged_at, Some(2));
    }

    #[test]
    fn outbox_coalesces_change_events_per_window_but_keeps_others() {
        let mut outbox = EventOutbox::default();
        outbox.push("documentChanged", json!({"window": "main", "revision": 1}));
        outbox.push("documentSaved", json!({"window": "main", "path": "a.tex"}));
        outbox.push("documentChanged", json!({"window": "dok-1", "revision": 7}));
        outbox.push("documentChanged", json!({"window": "main", "revision": 2}));
        outbox.push("selectionChanged", json!({"window": "main", "revision": 2}));
        outbox.push("selectionChanged", json!({"window": "main", "revision": 3}));
        outbox.push("documentSaved", json!({"window": "main", "path": "a.tex"}));
        let drained: Vec<(String, Value)> = std::iter::from_fn(|| outbox.pop()).collect();
        let names: Vec<String> = drained
            .iter()
            .map(|(name, params)| format!("{name}@{}", params["window"].as_str().unwrap()))
            .collect();
        assert_eq!(
            names,
            [
                "documentSaved@main",
                "documentChanged@dok-1",
                "documentChanged@main",
                "selectionChanged@main",
                "documentSaved@main"
            ]
        );
        assert_eq!(drained[2].1["revision"], 2);
        assert_eq!(drained[3].1["revision"], 3);
    }

    fn definition(dir: &Path, manifest: &str) -> AddonDefinition {
        let manifest: AddonManifest = serde_json::from_str(manifest).unwrap();
        AddonDefinition::from_manifest(manifest, dir.to_path_buf(), dir.join("daten"))
    }

    #[test]
    fn prepare_spawn_reports_platform_and_missing_requirements() {
        let dir = std::env::temp_dir().join(format!("visutex-sup-prep-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let config = SupervisorConfig::default();
        let none = definition(
            &dir,
            r#"{"id":"x","name":"X","version":"1.0.0","apiVersion":"1.0","run":{"keinOs":{"command":"x"}}}"#,
        );
        let error = prepare_spawn(&none, &config, None).unwrap_err();
        assert_eq!(error.0, ReasonKind::Platform);
        let missing = definition(
            &dir,
            r#"{"id":"x","name":"X","version":"1.0.0","apiVersion":"1.0",
                "run":{"default":{"command":"gibt-es-nicht-visutex"}},
                "requires":[{"command":"gibt-es-nicht-visutex-2","name":"Testlaufzeit","hint":"bitte installieren"}]}"#,
        );
        let error = prepare_spawn(&missing, &config, None).unwrap_err();
        assert_eq!(error.0, ReasonKind::Requirement);
        assert!(error.1.contains("Testlaufzeit") && error.1.contains("bitte installieren"));
        let no_program = definition(
            &dir,
            r#"{"id":"x","name":"X","version":"1.0.0","apiVersion":"1.0","run":{"default":{"command":"gibt-es-nicht-visutex"}}}"#,
        );
        let error = prepare_spawn(&no_program, &config, None).unwrap_err();
        assert_eq!(error.0, ReasonKind::SpawnFailed);
        assert!(error.1.contains("gibt-es-nicht-visutex"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_merge_manifest_defaults_with_the_stored_file() {
        let dir = std::env::temp_dir().join(format!("visutex-sup-set-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let def = definition(
            &dir,
            r#"{"id":"x","name":"X","version":"1.0.0","apiVersion":"1.0","run":{"default":{"command":"x"}},
                "settings":[{"key":"a","type":"number","label":"A","default":1},
                            {"key":"geheim","type":"secret","label":"G","default":""}]}"#,
        );
        assert_eq!(read_settings(&def)["a"], 1);
        std::fs::create_dir_all(&def.data_dir).unwrap();
        std::fs::write(
            def.data_dir.join("settings.json"),
            r#"{"a":5,"geheim":"s3cr3t","fremd":true}"#,
        )
        .unwrap();
        let settings = read_settings(&def);
        assert_eq!(settings["a"], 5);
        assert!(!settings.contains_key("fremd"));
        assert_eq!(secret_values(&def, &settings), vec!["s3cr3t".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_serializes_in_camel_case() {
        let dir = std::env::temp_dir();
        let def = definition(
            &dir,
            r#"{"id":"x","name":"X","version":"1.0.0","apiVersion":"1.0","run":{"default":{"command":"x"},"start":"onCommand"}}"#,
        );
        let mut slot = Slot::new(def, &SupervisorConfig::default());
        slot.set_state(
            RunState::Failed,
            Some((ReasonKind::InitTimeout, "antwortet nicht".into())),
        );
        let value = serde_json::to_value(slot.status()).unwrap();
        assert_eq!(value["state"], "failed");
        assert_eq!(value["reasonKind"], "initTimeout");
        assert_eq!(value["start"], "onCommand");
        assert_eq!(value["pendingRequests"], 0);
    }

    #[test]
    fn tail_reads_rotated_and_current_file() {
        let dir = std::env::temp_dir().join(format!("visutex-sup-tail-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("a.log");
        std::fs::write(dir.join("a.log.1"), "1\n2\n").unwrap();
        std::fs::write(&path, "3\n4\n").unwrap();
        assert_eq!(tail_lines(&path, 3), ["2", "3", "4"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
