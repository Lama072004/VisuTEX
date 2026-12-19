//! Fenster (F41): ein Prozess, ein Fenster je Dokument („Word-Modell“).
//!
//! - Eine zweite Instanz reicht ihre Befehlszeile über `tauri-plugin-single-instance` weiter;
//!   `handle_forwarded` verteilt die Dateien (`route`, rein und getestet).
//! - Jedes Fenster meldet seinen Zustand (`window_report`): Pfad, Name, leer, geändert, Sitzung.
//! - Zu öffnende Dateien liegen je Fenster in `launch` bereit; das Fenster holt sie mit
//!   `startup_files` ab (auch nach dem Ereignis `open-files`). Keine Dateipfade in Fenster-URLs.
//!
//! Sperren: `Registry` und `ROUTING` werden nie über einen Aufruf gehalten, der auf den
//! Haupt-Thread wartet (Fenster bauen, fokussieren, verschieben) – bis auf `ROUTING`, das der
//! Haupt-Thread selbst nie nimmt. Fenster entstehen nie in einem synchronen Befehl.

use crate::launch::{self, NewDocument};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

/// Zustand eines Fensters, von der Oberfläche gemeldet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowDoc {
    pub label: String,
    /// Gespeicherte Datei des Dokuments (`None` = unbenannt)
    pub path: Option<String>,
    /// Datei der Präsentation im Folien-Editor
    pub slides_path: Option<String>,
    pub name: String,
    /// Unbenannt, unverändert, kein Folien-Editor offen → darf ein Dokument aufnehmen
    pub empty: bool,
    pub dirty: bool,
    /// Sitzung der Oberfläche (Wiederherstellung je Fenster)
    pub session: String,
    /// Zähler der letzten Aktivierung (größer = zuletzt benutzt)
    pub last_focus: u64,
    /// Nur in Meldungen: das Fenster hat bereitliegende Dateien abgearbeitet (auch erfolglos) –
    /// die Meldung gilt dann ohne Rücksicht auf eine vorläufige Belegung.
    #[serde(skip_serializing)]
    pub settled: bool,
}

/// Wie lange eine Belegung (Dokument wird gerade geöffnet) gegen „leer“-Meldungen gilt.
const OCCUPY_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Default)]
struct RegistryState {
    /// Gemeldete bzw. belegte Fenster
    windows: HashMap<String, WindowDoc>,
    /// Aktivierungszähler je Fenster (auch für noch nicht gemeldete)
    focus: HashMap<String, u64>,
    /// Belegt seit (Dokument wird geöffnet, Meldung steht noch aus)
    occupied: HashMap<String, std::time::Instant>,
}

/// Offene Fenster (Label → Zustand).
#[derive(Default)]
pub struct Registry {
    state: Mutex<RegistryState>,
    focus_counter: AtomicU64,
}

impl Registry {
    fn lock(&self) -> std::sync::MutexGuard<'_, RegistryState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Meldung der Oberfläche übernehmen. Eine „leer“-Meldung kurz nach einer Belegung stammt
    /// noch aus der Zeit vor dem Öffnen und hebt die Belegung nicht auf.
    pub fn report(&self, label: &str, mut doc: WindowDoc) {
        let mut state = self.lock();
        doc.label = label.to_string();
        doc.last_focus = state.focus.get(label).copied().unwrap_or(0);
        let settled = std::mem::take(&mut doc.settled);
        if settled || doc.path.is_some() || doc.slides_path.is_some() || doc.dirty {
            state.occupied.remove(label);
        } else if doc.empty {
            let recent = state
                .occupied
                .get(label)
                .is_some_and(|since| since.elapsed() < OCCUPY_GRACE);
            if recent {
                if let Some(known) = state.windows.get(label) {
                    doc.empty = false;
                    doc.path = known.path.clone();
                    doc.slides_path = known.slides_path.clone();
                    doc.name = known.name.clone();
                }
            } else {
                state.occupied.remove(label);
            }
        }
        state.windows.insert(label.to_string(), doc);
    }

    pub fn focused(&self, label: &str) {
        let stamp = self.focus_counter.fetch_add(1, Ordering::Relaxed) + 1;
        let mut state = self.lock();
        state.focus.insert(label.to_string(), stamp);
        if let Some(doc) = state.windows.get_mut(label) {
            doc.last_focus = stamp;
        }
    }

    pub fn focus_of(&self, label: &str) -> u64 {
        self.lock().focus.get(label).copied().unwrap_or(0)
    }

    pub fn remove(&self, label: &str) {
        let mut state = self.lock();
        state.windows.remove(label);
        state.focus.remove(label);
        state.occupied.remove(label);
    }

    /// Fenster belegen, bevor es sein Dokument geöffnet und gemeldet hat.
    fn occupy(&self, label: &str, path: Option<&Path>) {
        let mut state = self.lock();
        let last_focus = state.focus.get(label).copied().unwrap_or(0);
        state
            .occupied
            .insert(label.to_string(), std::time::Instant::now());
        let entry = state
            .windows
            .entry(label.to_string())
            .or_insert_with(|| WindowDoc {
                label: label.to_string(),
                last_focus,
                ..WindowDoc::default()
            });
        entry.empty = false;
        if let Some(path) = path {
            let text = path.display().to_string();
            entry.name = file_name(&text);
            if is_slides(path) {
                entry.slides_path = Some(text);
            } else {
                entry.path = Some(text);
            }
        }
    }

    pub fn get(&self, label: &str) -> Option<WindowDoc> {
        self.lock().windows.get(label).cloned()
    }

    /// Alle gemeldeten Fenster, sortiert nach Entstehung (`main`, `dok-1`, `dok-2` …).
    pub fn list(&self) -> Vec<WindowDoc> {
        let mut list: Vec<WindowDoc> = self.lock().windows.values().cloned().collect();
        list.sort_by_key(|doc| label_order(&doc.label));
        list
    }
}

fn label_order(label: &str) -> (u64, String) {
    if label == "main" {
        return (0, String::new());
    }
    match label
        .strip_prefix("dok-")
        .and_then(|n| n.parse::<u64>().ok())
    {
        Some(n) => (n, String::new()),
        None => (u64::MAX, label.to_string()),
    }
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

fn extension_is(path: &Path, wanted: &str) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
}

fn is_addon(path: &Path) -> bool {
    extension_is(path, "vtxaddon")
}

fn is_slides(path: &Path) -> bool {
    extension_is(path, "vtxslides")
}

/// Wohin eine übergebene Datei geht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// Datei ist dort schon offen → Fenster nach vorn
    Focus(String),
    /// Add-on zur Installation im zuletzt benutzten Fenster anbieten
    Addon { label: String, path: PathBuf },
    /// Im (leeren) Fenster öffnen
    OpenIn { label: String, path: PathBuf },
    /// Neues Fenster für diese Datei
    NewWindow(PathBuf),
}

/// Pfadvergleich wie `history::path_key` (Windows ohne Groß-/Kleinschreibung, Trenner vereinheitlicht).
fn same_file(a: &str, b: &Path) -> bool {
    let key = |text: &str| {
        let unified = text.trim().replace('\\', "/");
        let unified = unified.trim_end_matches('/').to_string();
        if cfg!(windows) {
            unified.to_lowercase()
        } else {
            unified
        }
    };
    !a.trim().is_empty() && key(a) == key(&b.to_string_lossy())
}

/// Rein und getestet: wohin gehen übergebene Dateien? `preferred`: Fenster, das bei freier Wahl
/// zuerst ein Dokument aufnimmt (das Fenster, in dem „Öffnen“ gewählt wurde).
pub fn route(files: &[PathBuf], windows: &[WindowDoc], preferred: Option<&str>) -> Vec<Route> {
    let addon_target = windows
        .iter()
        .max_by_key(|doc| (doc.last_focus, std::cmp::Reverse(label_order(&doc.label))))
        .map(|doc| doc.label.clone())
        .unwrap_or_else(|| "main".to_string());
    // Leere Fenster: bevorzugtes zuerst, dann zuletzt benutzte. Keine Fenster gemeldet (Start):
    // das erste Fenster nimmt das Dokument auf.
    let mut empties: Vec<&WindowDoc> = windows.iter().filter(|doc| doc.empty).collect();
    empties.sort_by_key(|doc| {
        (
            Some(doc.label.as_str()) != preferred,
            std::cmp::Reverse(doc.last_focus),
            label_order(&doc.label),
        )
    });
    let mut free: Vec<String> = empties.into_iter().map(|doc| doc.label.clone()).collect();
    if windows.is_empty() {
        free.push("main".to_string());
    }
    free.reverse(); // pop() liefert das beste

    let mut routes: Vec<Route> = Vec::new();
    let mut seen: Vec<&Path> = Vec::new();
    for path in files {
        if seen
            .iter()
            .any(|known| same_file(&known.to_string_lossy(), path))
        {
            continue;
        }
        seen.push(path);
        if is_addon(path) {
            routes.push(Route::Addon {
                label: addon_target.clone(),
                path: path.clone(),
            });
            continue;
        }
        let open_in = windows.iter().find(|doc| {
            doc.path
                .as_deref()
                .is_some_and(|known| same_file(known, path))
                || doc
                    .slides_path
                    .as_deref()
                    .is_some_and(|known| same_file(known, path))
        });
        if let Some(doc) = open_in {
            let focus = Route::Focus(doc.label.clone());
            if !routes.contains(&focus) {
                routes.push(focus);
            }
            continue;
        }
        match free.pop() {
            Some(label) => routes.push(Route::OpenIn {
                label,
                path: path.clone(),
            }),
            None => routes.push(Route::NewWindow(path.clone())),
        }
    }
    routes
}

/// Verteilen und Fenster öffnen nacheinander (zwei schnelle Doppelklicks dürfen nicht dasselbe
/// leere Fenster wählen).
static ROUTING: Mutex<()> = Mutex::new(());

static NEXT_WINDOW: AtomicU64 = AtomicU64::new(1);

/// Fenster der App mit Zustand – noch nicht gemeldete (das erste Fenster beim Start) gelten als
/// leer, sofern für sie nichts bereitliegt.
fn current_windows(app: &AppHandle) -> Vec<WindowDoc> {
    let registry = app.state::<Registry>();
    let known = registry.list();
    let mut windows: Vec<WindowDoc> = Vec::new();
    for (label, _) in app.webview_windows() {
        match known.iter().find(|doc| doc.label == label) {
            Some(doc) => windows.push(doc.clone()),
            None => windows.push(WindowDoc {
                empty: !launch::has_pending(&label),
                last_focus: registry.focus_of(&label),
                label,
                ..WindowDoc::default()
            }),
        }
    }
    windows.sort_by_key(|doc| label_order(&doc.label));
    windows
}

/// Holt ein Fenster nach vorn (Vordergrund-Sperre von Windows/Wayland: dann blinkt die Taskleiste).
pub fn focus_window(app: &AppHandle, label: &str) -> Result<(), String> {
    let window = app
        .get_webview_window(label)
        .ok_or_else(|| "Das Fenster ist nicht mehr geöffnet.".to_string())?;
    let _ = window.unminimize();
    let _ = window.show();
    if window.set_focus().is_err() {
        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
    Ok(())
}

/// Dem Fenster mitteilen, dass Dateien bereitliegen.
fn notify(app: &AppHandle, label: &str) {
    let _ = app.emit_to(label, "open-files", ());
}

/// Neues Dokumentfenster (`dok-<n>`), um 32 px versetzt zum zuletzt benutzten. Die Dateien bzw.
/// das neue Dokument liegen für das Fenster bereit, bevor es lädt.
pub fn open_window(
    app: &AppHandle,
    files: Vec<PathBuf>,
    new_document: Option<NewDocument>,
) -> Result<String, String> {
    let mut label = format!("dok-{}", NEXT_WINDOW.fetch_add(1, Ordering::Relaxed));
    while app.get_webview_window(&label).is_some() {
        label = format!("dok-{}", NEXT_WINDOW.fetch_add(1, Ordering::Relaxed));
    }
    let registry = app.state::<Registry>();
    let first_document = files.iter().find(|path| !is_addon(path)).cloned();
    registry.occupy(&label, first_document.as_deref());
    launch::remember_for(&label, files);
    if let Some(request) = new_document {
        launch::remember_new_document(&label, request);
    }

    // Lage: versetzt zum zuletzt benutzten Fenster
    let anchor = registry
        .list()
        .into_iter()
        .filter(|doc| doc.label != label)
        .max_by_key(|doc| doc.last_focus)
        .and_then(|doc| app.get_webview_window(&doc.label))
        .or_else(|| app.get_webview_window("main"));
    let mut builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
        .title("VisuTeX")
        .inner_size(1400.0, 900.0)
        .min_inner_size(900.0, 600.0)
        .disable_drag_drop_handler();
    if let Some(anchor) = anchor {
        if let (Ok(position), Ok(scale)) = (anchor.outer_position(), anchor.scale_factor()) {
            let scale = if scale > 0.0 { scale } else { 1.0 };
            builder = builder.position(
                f64::from(position.x) / scale + 32.0,
                f64::from(position.y) / scale + 32.0,
            );
        }
    }
    match builder.build() {
        Ok(window) => {
            let _ = window.set_focus();
            Ok(label)
        }
        Err(error) => {
            launch::forget(&label);
            registry.remove(&label);
            Err(format!(
                "Neues Fenster konnte nicht geöffnet werden: {error}"
            ))
        }
    }
}

/// Berechnete Wege ausführen.
fn deliver(app: &AppHandle, routes: Vec<Route>) -> Vec<String> {
    let registry = app.state::<Registry>();
    let mut targets = Vec::new();
    let mut new_windows = Vec::new();
    for route in routes {
        match route {
            Route::Focus(label) => {
                let _ = focus_window(app, &label);
                targets.push(label);
            }
            Route::Addon { label, path } => {
                launch::remember_for(&label, vec![path]);
                notify(app, &label);
                let _ = focus_window(app, &label);
                targets.push(label);
            }
            Route::OpenIn { label, path } => {
                registry.occupy(&label, Some(&path));
                launch::remember_for(&label, vec![path]);
                notify(app, &label);
                let _ = focus_window(app, &label);
                targets.push(label);
            }
            Route::NewWindow(path) => new_windows.push(path),
        }
    }
    for path in new_windows {
        if let Ok(label) = open_window(app, vec![path], None) {
            targets.push(label);
        }
    }
    targets
}

/// Befehlszeile einer zweiten Instanz (aus dem Plugin). Die Argumente sind Eingaben eines
/// anderen Prozesses: nur vorhandene Dateien mit bekannter Endung, keine Schalter.
pub fn handle_forwarded(app: &AppHandle, argv: Vec<String>, cwd: String) {
    let app = app.clone();
    // Nicht im Plugin-Callback (Windows: Haupt-Thread) Fenster bauen.
    std::thread::spawn(move || {
        let _guard = ROUTING
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let args = argv.into_iter().map(OsString::from);
        let files = launch::file_arguments_in(args, Path::new(&cwd));
        if files.is_empty() {
            // Programm erneut gestartet: zuletzt benutztes Fenster nach vorn
            let windows = current_windows(&app);
            if let Some(doc) = windows.iter().max_by_key(|doc| doc.last_focus) {
                let _ = focus_window(&app, &doc.label);
            }
            return;
        }
        let windows = current_windows(&app);
        let routes = route(&files, &windows, None);
        deliver(&app, routes);
    });
}

/// Fensterereignisse: Aktivierung merken, geschlossene Fenster austragen.
pub fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    let app = window.app_handle();
    let label = window.label();
    match event {
        tauri::WindowEvent::Focused(true) => app.state::<Registry>().focused(label),
        tauri::WindowEvent::Destroyed => {
            app.state::<Registry>().remove(label);
            launch::forget(label);
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- Befehle

/// Was ein Fenster beim Start bzw. nach `open-files` öffnen soll.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartFiles {
    pub documents: Vec<String>,
    pub addons: Vec<String>,
    pub new_document: Option<NewDocument>,
}

/// Bereitliegende Dateien dieses Fensters – einmalig. Ein Fenster öffnet höchstens **ein**
/// Dokument; liegen mehrere bereit (Start mit mehreren Dateien), gehen die weiteren in neue
/// bzw. leere andere Fenster.
#[tauri::command]
pub async fn startup_files(
    app: AppHandle,
    window: tauri::WebviewWindow,
) -> Result<StartFiles, String> {
    let label = window.label().to_string();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = ROUTING
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let start = launch::take_for(&label);
        let (addons, mut documents): (Vec<PathBuf>, Vec<PathBuf>) =
            start.files.into_iter().partition(|path| is_addon(path));
        let rest = if documents.len() > 1 {
            documents.split_off(1)
        } else {
            Vec::new()
        };
        if let Some(first) = documents.first() {
            app.state::<Registry>().occupy(&label, Some(first));
        }
        if !rest.is_empty() {
            let windows = current_windows(&app);
            let routes = route(&rest, &windows, None);
            deliver(&app, routes);
        }
        let text = |list: Vec<PathBuf>| {
            list.into_iter()
                .map(|path| path.display().to_string())
                .collect()
        };
        Ok(StartFiles {
            documents: text(documents),
            addons: text(addons),
            new_document: start.new_document,
        })
    })
    .await
    .map_err(|error| format!("Interner Fehler: {error}"))?
}

/// Zustand dieses Fensters (bei jeder Änderung von Dokument/Änderungsstand/Folien-Editor).
#[tauri::command]
pub async fn window_report(app: AppHandle, window: tauri::WebviewWindow, doc: WindowDoc) {
    app.state::<Registry>().report(window.label(), doc);
}

/// „Öffnen“/„Neu“ aus der App: `"here"` = dieses Fenster öffnet selbst, sonst das Label des
/// Fensters, das es übernimmt. Leere `paths` = neues Dokument (`new_document`).
#[tauri::command]
pub async fn open_documents(
    app: AppHandle,
    window: tauri::WebviewWindow,
    paths: Vec<String>,
    new_document: Option<NewDocument>,
) -> Result<String, String> {
    let label = window.label().to_string();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = ROUTING
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let windows = current_windows(&app);
        let this_empty = windows
            .iter()
            .find(|doc| doc.label == label)
            .is_some_and(|doc| doc.empty);
        if paths.is_empty() {
            if this_empty {
                return Ok("here".to_string());
            }
            return open_window(&app, Vec::new(), new_document);
        }
        let files: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        // Nicht (mehr) vorhandene Dateien meldet das eigene Fenster wie bisher
        if files
            .iter()
            .any(|path| !path.is_absolute() || !path.is_file() || is_addon(path))
        {
            return Ok("here".to_string());
        }
        let routes = route(&files, &windows, Some(&label));
        let here = routes.iter().all(|route| match route {
            Route::Focus(target) | Route::OpenIn { label: target, .. } => *target == label,
            _ => false,
        });
        if here {
            return Ok("here".to_string());
        }
        let targets = deliver(&app, routes);
        Ok(targets
            .into_iter()
            .find(|target| *target != label)
            .unwrap_or_else(|| "here".to_string()))
    })
    .await
    .map_err(|error| format!("Interner Fehler: {error}"))?
}

/// Neues leeres Fenster (Ansicht › Fenster › Neues Fenster).
#[tauri::command]
pub async fn window_new(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = ROUTING
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        open_window(&app, Vec::new(), None)
    })
    .await
    .map_err(|error| format!("Interner Fehler: {error}"))?
}

/// Offene Fenster für die Fensterliste.
#[tauri::command]
pub async fn windows_list(app: AppHandle) -> Vec<WindowDoc> {
    current_windows(&app)
}

#[tauri::command]
pub async fn window_focus(app: AppHandle, label: String) -> Result<(), String> {
    focus_window(&app, &label)
}

/// Zwei Fenster je auf eine Hälfte des Bildschirms von `left`.
#[tauri::command]
pub async fn windows_side_by_side(
    app: AppHandle,
    left: String,
    right: String,
) -> Result<(), String> {
    arrange_side_by_side(&app, &left, &right)
}

pub fn arrange_side_by_side(app: &AppHandle, left: &str, right: &str) -> Result<(), String> {
    if left == right {
        return Err("Bitte zwei verschiedene Fenster wählen.".into());
    }
    let missing = || "Das Fenster ist nicht mehr geöffnet.".to_string();
    let left_window = app.get_webview_window(left).ok_or_else(missing)?;
    let right_window = app.get_webview_window(right).ok_or_else(missing)?;
    let monitor = left_window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| left_window.primary_monitor().ok().flatten())
        .ok_or("Kein Bildschirm gefunden.")?;
    let area = monitor.work_area();
    let (x, y) = (area.position.x, area.position.y);
    let (width, height) = (area.size.width, area.size.height);
    let half = width / 2;
    for (window, offset, part_width) in [
        (&left_window, 0u32, half),
        (&right_window, half, width - half),
    ] {
        let _ = window.unminimize();
        let _ = window.unmaximize();
        let position = tauri::PhysicalPosition::new(x + offset as i32, y);
        window
            .set_position(position)
            .map_err(|error| format!("Fenster konnte nicht verschoben werden: {error}"))?;
        window
            .set_size(tauri::PhysicalSize::new(part_width, height))
            .map_err(|error| format!("Fenstergröße konnte nicht gesetzt werden: {error}"))?;
        // Rahmen/Titelleiste: äußere Größe auf die Hälfte bringen
        if let (Ok(outer), Ok(inner)) = (window.outer_size(), window.inner_size()) {
            let extra_w = outer.width.saturating_sub(inner.width);
            let extra_h = outer.height.saturating_sub(inner.height);
            if extra_w > 0 || extra_h > 0 {
                let _ = window.set_size(tauri::PhysicalSize::new(
                    part_width.saturating_sub(extra_w),
                    height.saturating_sub(extra_h),
                ));
            }
        }
    }
    let _ = left_window.set_focus();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(label: &str, path: Option<&str>, empty: bool, last_focus: u64) -> WindowDoc {
        WindowDoc {
            label: label.into(),
            path: path.map(String::from),
            name: path.map(file_name).unwrap_or_default(),
            empty,
            dirty: !empty && path.is_some(),
            last_focus,
            ..WindowDoc::default()
        }
    }

    fn p(text: &str) -> PathBuf {
        PathBuf::from(text)
    }

    #[test]
    fn routes_files_to_windows() {
        let base = if cfg!(windows) {
            "C:\\Daten\\"
        } else {
            "/daten/"
        };
        let path = |name: &str| format!("{base}{name}");
        let windows = vec![
            doc("main", Some(&path("bericht.visutex")), false, 3),
            doc("dok-1", None, true, 1),
            doc("dok-2", Some(&path("folien.tex")), false, 5),
        ];
        struct Case {
            name: &'static str,
            files: Vec<PathBuf>,
            windows: Vec<WindowDoc>,
            preferred: Option<&'static str>,
            expected: Vec<Route>,
        }
        let cases = vec![
            Case {
                name: "schon offen",
                files: vec![p(&path("bericht.visutex"))],
                windows: windows.clone(),
                preferred: None,
                expected: vec![Route::Focus("main".into())],
            },
            Case {
                name: "leeres Fenster",
                files: vec![p(&path("neu.tex"))],
                windows: windows.clone(),
                preferred: None,
                expected: vec![Route::OpenIn {
                    label: "dok-1".into(),
                    path: p(&path("neu.tex")),
                }],
            },
            Case {
                name: "nur belegte Fenster",
                files: vec![p(&path("neu.tex"))],
                windows: vec![windows[0].clone(), windows[2].clone()],
                preferred: None,
                expected: vec![Route::NewWindow(p(&path("neu.tex")))],
            },
            Case {
                name: "Add-on an das zuletzt benutzte Fenster",
                files: vec![p(&path("Werkzeug.VTXADDON"))],
                windows: windows.clone(),
                preferred: None,
                expected: vec![Route::Addon {
                    label: "dok-2".into(),
                    path: p(&path("Werkzeug.VTXADDON")),
                }],
            },
            Case {
                name: "gemischt: höchstens ein leeres Fenster",
                files: vec![
                    p(&path("a.tex")),
                    p(&path("x.vtxaddon")),
                    p(&path("b.visutex")),
                    p(&path("a.tex")),
                ],
                windows: windows.clone(),
                preferred: None,
                expected: vec![
                    Route::OpenIn {
                        label: "dok-1".into(),
                        path: p(&path("a.tex")),
                    },
                    Route::Addon {
                        label: "dok-2".into(),
                        path: p(&path("x.vtxaddon")),
                    },
                    Route::NewWindow(p(&path("b.visutex"))),
                ],
            },
            Case {
                name: "Start: keine Fenster gemeldet",
                files: vec![p(&path("a.tex")), p(&path("b.tex")), p(&path("c.vtxaddon"))],
                windows: Vec::new(),
                preferred: None,
                expected: vec![
                    Route::OpenIn {
                        label: "main".into(),
                        path: p(&path("a.tex")),
                    },
                    Route::NewWindow(p(&path("b.tex"))),
                    Route::Addon {
                        label: "main".into(),
                        path: p(&path("c.vtxaddon")),
                    },
                ],
            },
            Case {
                name: "bevorzugtes leeres Fenster",
                files: vec![p(&path("a.tex"))],
                windows: vec![doc("main", None, true, 9), doc("dok-1", None, true, 1)],
                preferred: Some("dok-1"),
                expected: vec![Route::OpenIn {
                    label: "dok-1".into(),
                    path: p(&path("a.tex")),
                }],
            },
            Case {
                name: "mehrere Dateien im selben Fenster: einmal nach vorn",
                files: vec![p(&path("bericht.visutex")), p(&path("folien.vtxslides"))],
                windows: vec![WindowDoc {
                    slides_path: Some(path("folien.vtxslides")),
                    ..windows[0].clone()
                }],
                preferred: None,
                expected: vec![Route::Focus("main".into())],
            },
        ];
        for case in cases {
            assert_eq!(
                route(&case.files, &case.windows, case.preferred),
                case.expected,
                "{}",
                case.name
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_ignore_case_and_separators() {
        let windows = vec![doc("dok-3", Some("C:\\Daten\\Bericht.visutex"), false, 0)];
        let routes = route(&[p("c:/daten/BERICHT.visutex")], &windows, None);
        assert_eq!(routes, vec![Route::Focus("dok-3".into())]);
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_paths_keep_case() {
        let windows = vec![doc("dok-3", Some("/daten/Bericht.visutex"), false, 0)];
        let routes = route(&[p("/daten/bericht.visutex")], &windows, None);
        assert_eq!(routes, vec![Route::NewWindow(p("/daten/bericht.visutex"))]);
    }

    #[test]
    fn registry_keeps_focus_and_order() {
        let registry = Registry::default();
        registry.report("dok-10", doc("x", None, true, 0));
        registry.report("dok-2", doc("y", Some("/a.tex"), false, 0));
        registry.report("main", doc("z", None, true, 0));
        registry.focused("dok-2");
        registry.report("dok-2", doc("y", Some("/b.tex"), false, 0));
        let list = registry.list();
        let labels: Vec<&str> = list.iter().map(|doc| doc.label.as_str()).collect();
        assert_eq!(labels, ["main", "dok-2", "dok-10"]);
        assert_eq!(list[1].path.as_deref(), Some("/b.tex"));
        assert!(list[1].last_focus > 0, "Meldung behält die Aktivierung");
        registry.occupy("main", Some(Path::new("/c.vtxslides")));
        let main = registry.get("main").unwrap();
        assert!(!main.empty);
        assert_eq!(main.slides_path.as_deref(), Some("/c.vtxslides"));
        registry.remove("dok-2");
        assert_eq!(registry.list().len(), 2);
        // Aktivierung vor der ersten Meldung legt kein Fenster an (gilt dann als leer)
        registry.focused("dok-7");
        assert!(registry.get("dok-7").is_none());
        assert!(registry.focus_of("dok-7") > 0);
    }

    #[test]
    fn late_empty_report_keeps_occupation() {
        let registry = Registry::default();
        registry.report("main", doc("x", None, true, 0));
        registry.occupy("main", Some(Path::new("/a.tex")));
        // Meldung aus der Zeit vor dem Öffnen
        registry.report("main", doc("x", None, true, 0));
        let main = registry.get("main").unwrap();
        assert!(!main.empty);
        assert_eq!(main.path.as_deref(), Some("/a.tex"));
        // Öffnen gescheitert: die abschließende Meldung gibt das Fenster wieder frei
        registry.occupy("main", Some(Path::new("/kaputt.tex")));
        registry.report(
            "main",
            WindowDoc {
                settled: true,
                ..doc("x", None, true, 0)
            },
        );
        assert!(registry.get("main").unwrap().empty);
        assert!(!registry.get("main").unwrap().settled);
        registry.occupy("main", Some(Path::new("/a.tex")));
        // Dokument geöffnet und gemeldet → Belegung erledigt; späteres „leer“ gilt wieder
        registry.report("main", doc("x", Some("/a.tex"), false, 0));
        registry.report("main", doc("x", None, true, 0));
        assert!(registry.get("main").unwrap().empty);
    }

    #[test]
    fn strange_input_does_not_panic() {
        let windows = vec![
            doc("", Some(""), true, u64::MAX),
            doc("dok-x", Some("   "), false, 0),
        ];
        let files = vec![p(""), p("."), p("ä/ö.TEX"), p("..vtxaddon")];
        let routes = route(&files, &windows, Some("nicht-da"));
        assert_eq!(routes.len(), 4);
        assert_eq!(label_order("dok-"), (u64::MAX, "dok-".into()));
    }
}
