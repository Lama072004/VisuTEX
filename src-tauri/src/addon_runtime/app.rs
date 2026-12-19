//! Anbindung des Supervisors an die App (Plan R1, A.5/A.6.3/A.7; Aufgabe AD-4).
//!
//! - **Ein** Supervisor je App-Prozess ([`init`] im `setup`-Haken, danach [`get`]); Add-on-Prozesse
//!   gehören der App, nicht einem Fenster.
//! - Gewollter Zustand eines Code-Add-ons = installiert ∧ an (`enabled`) ∧ Code an (`codeEnabled`)
//!   ∧ Plattform passt. [`sync`] gleicht den Supervisor daran an: startet `onActivate`-Add-ons,
//!   registriert `onCommand`-Add-ons (Start beim ersten Befehl), beendet und vergisst den Rest.
//! - App-Start: aktivierte Add-ons starten ≈ 2 s nach dem ersten Fenster ([`schedule_autostart`]).
//! - Update/Entfernen: [`stop_for_update`]/[`stop_for_remove`] beenden den Prozess **bevor** Dateien
//!   ersetzt werden (Windows sperrt eine laufende EXE); [`after_install`] startet danach wieder.
//! - App-Ende und Neustart (`restart_into`): [`shutdown_all`] (parallel, ≈ 3 s, danach Baum beenden).
//! - Zustandswechsel gehen als Tauri-Ereignis [`STATUS_EVENT`] an **alle** Fenster.
//! - Die Host-API jenseits der eingebauten Methoden wird später eingesteckt ([`set_host_dispatch`]:
//!   AD-7 Dokument/Auswahl, AD-10 Projekt/Oberfläche/Einstellungen).
//!
//! Alle Tauri-Befehle sind `async` und arbeiten in `spawn_blocking`. Panikfrei.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::dispatch::{
    HostDispatch, ReplySender, Request, RequestContext, Unavailable, WindowList,
};
use super::supervisor::{
    idle_status, AddonDefinition, HostServices, ReasonKind, RunState, RuntimeStatus, StopKind,
    Supervisor, SupervisorConfig,
};
use crate::addons::{AddonDirs, InstalledAddon};
use crate::core::addon::{current_arch, current_os};
use crate::core::addon_protocol::{Id, WindowInfo};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Tauri-Ereignis bei jedem Zustandswechsel (Nutzlast: [`RuntimeStatus`]).
pub const STATUS_EVENT: &str = "addon-status";
/// Gesamtfrist für das Beenden aller Add-ons beim App-Ende (A.6.3).
pub const EXIT_BUDGET: Duration = Duration::from_secs(3);
/// Verzögerung des Autostarts nach dem ersten Fenster (A.2.3: „ca. 2 s“).
pub const AUTOSTART_DELAY: Duration = Duration::from_secs(2);

static RUNTIME: OnceLock<Supervisor> = OnceLock::new();
static DISPATCH: OnceLock<Arc<SwitchDispatch>> = OnceLock::new();
/// Für ein Update beendete Add-ons (werden nach der Installation wieder gestartet).
static STOPPED_FOR_UPDATE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Der Supervisor der App (erst nach [`init`]; in Unit-Tests nie gesetzt).
pub fn get() -> Option<&'static Supervisor> {
    RUNTIME.get()
}

// ------------------------------------------------------------------ Host-Dienste

/// Umschaltbare Host-API: bis AD-7/AD-10 eingesteckt sind, [`Unavailable`].
struct SwitchDispatch {
    target: RwLock<Arc<dyn HostDispatch>>,
}

impl SwitchDispatch {
    fn current(&self) -> Arc<dyn HostDispatch> {
        match self.target.read() {
            Ok(guard) => Arc::clone(&guard),
            Err(poisoned) => Arc::clone(&poisoned.into_inner()),
        }
    }
}

impl HostDispatch for SwitchDispatch {
    fn dispatch(&self, ctx: &RequestContext, request: Request, reply: ReplySender) {
        self.current().dispatch(ctx, request, reply);
    }

    fn cancel(&self, addon_id: &str, generation: u64, request_id: &Id) {
        self.current().cancel(addon_id, generation, request_id);
    }

    fn addon_stopped(&self, addon_id: &str) {
        self.current().addon_stopped(addon_id);
    }

    fn commands_changed(&self, addon_id: &str, commands: &[serde_json::Value]) {
        self.current().commands_changed(addon_id, commands);
    }
}

/// Host-API einstecken (AD-7/AD-10 bei der Verdrahtung; wirkt auch nachträglich).
pub fn set_host_dispatch(dispatch: Arc<dyn HostDispatch>) {
    let switch = DISPATCH.get_or_init(default_switch);
    match switch.target.write() {
        Ok(mut guard) => *guard = dispatch,
        Err(poisoned) => *poisoned.into_inner() = dispatch,
    }
}

fn default_switch() -> Arc<SwitchDispatch> {
    Arc::new(SwitchDispatch {
        target: RwLock::new(Arc::new(Unavailable)),
    })
}

/// Fensterliste aus `fenster::Registry` (A.4.3 `window.list`).
struct TauriWindows {
    app: AppHandle,
}

impl WindowList for TauriWindows {
    fn windows(&self) -> Vec<WindowInfo> {
        let docs = self.app.state::<crate::fenster::Registry>().list();
        let active = docs
            .iter()
            .max_by_key(|doc| doc.last_focus)
            .map(|doc| doc.label.clone());
        docs.into_iter()
            .map(|doc| {
                // Ansicht und Projektordner meldet das Fenster selbst (`addon_window_view`)
                let (mode, project_root) = super::host::window_view(&doc.label)
                    .unwrap_or_else(|| ("visual".to_string(), None));
                WindowInfo {
                    active: active.as_deref() == Some(doc.label.as_str()),
                    window: doc.label,
                    title: doc.name,
                    path: doc.path,
                    project_root,
                    mode,
                    dirty: doc.dirty,
                    slides_open: doc.slides_path.is_some(),
                }
            })
            .collect()
    }
}

/// Einen fertigen Supervisor als den der App einsetzen (Integrationstests ohne Tauri). `false`, wenn
/// schon einer gesetzt ist (der übergebene wird dann verworfen und beendet seine Prozesse).
pub fn install(runtime: Supervisor) -> bool {
    RUNTIME.set(runtime).is_ok()
}

/// Supervisor anlegen (einmal, im `setup`-Haken). Protokolle: `<App-Log-Ordner>/addons/<id>.log`.
pub fn init(app: &AppHandle) {
    if RUNTIME.get().is_some() {
        return;
    }
    let log_dir = app
        .path()
        .app_log_dir()
        .ok()
        .or_else(|| app.path().app_data_dir().ok().map(|dir| dir.join("logs")));
    let config = SupervisorConfig {
        log_dir,
        ..SupervisorConfig::default()
    };
    let emitter = app.clone();
    let host = HostServices {
        dispatch: DISPATCH.get_or_init(default_switch).clone(),
        windows: Arc::new(TauriWindows { app: app.clone() }),
        on_status: Some(Arc::new(move |status: &RuntimeStatus| {
            let _ = emitter.emit(STATUS_EVENT, status);
        })),
    };
    let _ = RUNTIME.set(Supervisor::new(config, host));
}

// ------------------------------------------------------------------ gewollter Zustand

/// Startbeschreibung eines installierten Add-ons.
pub fn definition(dirs: &AddonDirs, addon: &InstalledAddon) -> Option<AddonDefinition> {
    if !addon.has_code {
        return None;
    }
    let data_dir = dirs.data_dir(&addon.manifest.id).ok()?;
    let mut def = AddonDefinition::from_manifest(
        addon.manifest.clone(),
        PathBuf::from(&addon.path),
        data_dir,
    );
    def.dev_mode = addon.dev_mode;
    Some(def)
}

/// Ordner der Protokolldateien (`<App-Log-Ordner>/addons`).
pub fn log_folder(app: &AppHandle) -> Option<PathBuf> {
    let base = app
        .path()
        .app_log_dir()
        .ok()
        .or_else(|| app.path().app_data_dir().ok().map(|dir| dir.join("logs")))?;
    Some(base.join("addons"))
}

/// Geänderte Angaben (Entwicklermodus) übernehmen: Definition ersetzen, ein laufendes Add-on neu starten.
pub fn apply_definition(dirs: &AddonDirs, id: &str) {
    let Some(runtime) = get() else {
        return;
    };
    let Ok(addon) = dirs.find(id) else {
        return;
    };
    if !runtime.is_registered(id) {
        return;
    }
    if let Some(def) = definition(dirs, &addon) {
        runtime.register(def);
    }
    let running = runtime
        .status(id)
        .is_some_and(|status| matches!(status.state, RunState::Running | RunState::Starting));
    if running && wanted(&addon) {
        let _ = runtime.restart(id);
    }
}

/// Soll der Code laufen dürfen? (an, Code an, Plattform passt)
pub fn wanted(addon: &InstalledAddon) -> bool {
    addon.has_code
        && addon.enabled
        && addon.code_enabled
        && addon
            .manifest
            .resolve_run(&current_os(), &current_arch())
            .is_some()
}

/// Supervisor an den gespeicherten Zustand eines Add-ons angleichen (blockiert bis zu einigen
/// Sekunden beim Beenden; aus `spawn_blocking`). Startfehler stehen im Zustand (`failed`).
pub fn sync(dirs: &AddonDirs, id: &str) {
    let Some(runtime) = get() else {
        return;
    };
    let addon = dirs.find(id).ok();
    match addon.as_ref().filter(|addon| wanted(addon)) {
        Some(addon) => {
            let Some(def) = definition(dirs, addon) else {
                return;
            };
            if def.starts_on_command() {
                runtime.register(def);
            } else if !runtime.is_closed() {
                let _ = runtime.start(def);
            }
        }
        None => {
            if runtime.is_registered(id) {
                let kind = if addon.is_some() {
                    StopKind::Disabled
                } else {
                    StopKind::Removed
                };
                runtime.forget(id, kind);
            }
        }
    }
}

/// Alle Code-Add-ons angleichen (App-Start).
pub fn sync_all(dirs: &AddonDirs) {
    for addon in dirs.list() {
        if addon.has_code {
            sync(dirs, &addon.manifest.id);
        }
    }
}

/// Hook aus `addons.rs`: vor dem Ersetzen der Dateien beenden (kehrt erst nach Prozessende zurück).
pub fn stop_for_update(id: &str) {
    let Some(runtime) = get() else {
        return;
    };
    if runtime.is_registered(id) {
        runtime.stop(id, StopKind::Update);
        STOPPED_FOR_UPDATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.to_string());
    }
}

/// Hook aus `addons.rs`: vor dem Entfernen beenden und vergessen.
pub fn stop_for_remove(id: &str) {
    if let Some(runtime) = get() {
        runtime.forget(id, StopKind::Removed);
    }
}

/// Nach einer Installation (auch einer fehlgeschlagenen): für das Update beendete Add-ons und das
/// installierte wieder angleichen (startet sie, wenn sie an sind).
pub fn after_install(dirs: &AddonDirs, installed: Option<&str>) {
    let mut ids: BTreeSet<String> = std::mem::take(
        &mut *STOPPED_FOR_UPDATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
    );
    if let Some(id) = installed {
        ids.insert(id.to_string());
    }
    for id in ids {
        sync(dirs, &id);
    }
}

/// App-Ende bzw. Neustart in eine neue Instanz: alle Add-ons geordnet beenden (blockiert ≈ 3 s).
pub fn shutdown_all() {
    if let Some(runtime) = get() {
        runtime.shutdown_all(EXIT_BUDGET);
    }
}

/// Das App-Ende fand nicht statt (Neustart/Deinstallation gescheitert): Starts wieder zulassen und
/// die aktivierten Add-ons erneut starten (blockiert kurz; aus einem Hintergrund-Thread).
pub fn resume(app: &AppHandle) {
    let Some(runtime) = get() else {
        return;
    };
    runtime.reopen();
    if let Ok(dirs) = crate::addon_dirs(app) {
        sync_all(&dirs);
    }
}

/// Aktivierte Add-ons ≈ 2 s nach dem ersten Fenster starten (nie vor dem ersten Fenster).
pub fn schedule_autostart(app: &AppHandle) {
    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("addon-autostart".to_string())
        .spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(300);
            while app.webview_windows().is_empty() {
                if Instant::now() >= deadline {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            std::thread::sleep(AUTOSTART_DELAY);
            if get().is_some_and(Supervisor::is_closed) {
                return;
            }
            if let Ok(dirs) = crate::addon_dirs(&app) {
                sync_all(&dirs);
            }
        });
}

// ------------------------------------------------------------------ Tauri-Befehle

/// Zustand aller Code-Add-ons (auch ausgeschalteter) für die Verwaltung.
#[tauri::command]
pub async fn addons_runtime_status(app: AppHandle) -> Result<Vec<RuntimeStatus>, String> {
    let dirs = crate::addon_dirs(&app)?;
    crate::blocking(move || {
        let runtime = get();
        let mut list = Vec::new();
        for addon in dirs.list().into_iter().filter(|addon| addon.has_code) {
            let id = addon.manifest.id.clone();
            if let Some(status) = runtime.and_then(|runtime| runtime.status(&id)) {
                list.push(status);
                continue;
            }
            let Some(def) = definition(&dirs, &addon) else {
                continue;
            };
            let reason = if addon
                .manifest
                .resolve_run(&current_os(), &current_arch())
                .is_none()
            {
                Some((
                    ReasonKind::Platform,
                    "Nicht für diese Plattform verfügbar.".to_string(),
                ))
            } else if !addon.enabled || !addon.code_enabled {
                Some((ReasonKind::Disabled, "Ausgeschaltet.".to_string()))
            } else {
                None
            };
            list.push(idle_status(&def, reason));
        }
        Ok(list)
    })
    .await
}

/// Add-on von Hand neu starten (setzt die Neustart-Grenze zurück).
#[tauri::command]
pub async fn addons_restart(app: AppHandle, id: String) -> Result<(), String> {
    let dirs = crate::addon_dirs(&app)?;
    crate::blocking(move || {
        let runtime = get().ok_or_else(|| "Die Add-on-Laufzeit ist nicht bereit.".to_string())?;
        let addon = dirs.find(&id)?;
        if !wanted(&addon) {
            return Err(format!(
                "Das Add-on „{}“ ist ausgeschaltet.",
                addon.manifest.name
            ));
        }
        let def = definition(&dirs, &addon)
            .ok_or_else(|| "Das Add-on enthält keinen Programmcode.".to_string())?;
        runtime.register(def);
        runtime.restart(&id)
    })
    .await
}

/// Die letzten `lines` Zeilen (höchstens 5 000) des Add-on-Protokolls.
#[tauri::command]
pub async fn addons_log(id: String, lines: Option<usize>) -> Result<Vec<String>, String> {
    crate::blocking(move || {
        let runtime = get().ok_or_else(|| "Die Add-on-Laufzeit ist nicht bereit.".to_string())?;
        runtime.log_tail(&id, lines.unwrap_or(1000).clamp(1, 5000))
    })
    .await
}

/// Ein Add-on beenden, ohne es auszuschalten („Add-on beenden“ bei einem hängenden Befehl); danach
/// lässt es sich über „Neu starten“ wieder starten.
#[tauri::command]
pub async fn addons_stop(id: String) -> Result<(), String> {
    crate::blocking(move || {
        let runtime = get().ok_or_else(|| "Die Add-on-Laufzeit ist nicht bereit.".to_string())?;
        if !runtime.is_registered(&id) {
            return Err(format!("Add-on „{id}“ läuft nicht."));
        }
        runtime.stop(&id, StopKind::User);
        Ok(())
    })
    .await
}
