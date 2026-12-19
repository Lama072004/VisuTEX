//! Integrationstests des Add-on-Supervisors (AD-4) mit echten Prozessen über das Test-Add-on
//! (`src/bin/test_addon.rs`, Betriebsart `rpc`). Aufruf:
//! `cargo test --features test-addon --test addon_supervisor`.
//!
//! Fristen sind verkürzt (Konfiguration), das Verhalten ist das der App.
#![cfg(feature = "test-addon")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use visutex_lib::addon_runtime::dispatch::{HostDispatch, Unavailable, WindowList};
use visutex_lib::addon_runtime::supervisor::{
    AddonDefinition, HostServices, ReasonKind, RunState, RuntimeStatus, StopKind, Supervisor,
    SupervisorConfig,
};
use visutex_lib::core::addon::AddonManifest;
use visutex_lib::core::addon_protocol::WindowInfo;

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "test_addon.exe"
    } else {
        "test_addon"
    }
}

fn temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "visutex-addon-sup-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Add-on-Ordner mit Kopie des Test-Add-ons unter `bin/` und Manifest.
fn make_addon(folder: &Path, id: &str, version: &str, args: &[&str], extra: &str) {
    std::fs::create_dir_all(folder.join("bin")).unwrap();
    std::fs::copy(
        env!("CARGO_BIN_EXE_test_addon"),
        folder.join("bin").join(exe_name()),
    )
    .unwrap();
    let args: Vec<String> = args
        .iter()
        .map(|arg| format!("\"{}\"", arg.replace('\\', "\\\\")))
        .collect();
    let manifest = format!(
        r#"{{ "id": "{id}", "name": "Test {id}", "version": "{version}", "apiVersion": "1.0",
             "run": {{ "default": {{ "command": "bin/test_addon${{exe}}", "args": [{}] }} }}
             {extra} }}"#,
        args.join(",")
    );
    std::fs::write(folder.join("addon.json"), manifest).unwrap();
}

fn definition(base: &Path, id: &str, args: &[&str], extra: &str) -> AddonDefinition {
    let folder = base.join("addons").join(id);
    make_addon(&folder, id, "1.0.0", args, extra);
    let text = std::fs::read_to_string(folder.join("addon.json")).unwrap();
    let manifest: AddonManifest = serde_json::from_str(&text).unwrap();
    AddonDefinition::from_manifest(manifest, folder, base.join("addons-data").join(id))
}

struct FixedWindows;

impl WindowList for FixedWindows {
    fn windows(&self) -> Vec<WindowInfo> {
        vec![WindowInfo {
            window: "main".into(),
            title: "Unbenannt".into(),
            mode: "visual".into(),
            active: true,
            ..WindowInfo::default()
        }]
    }
}

#[derive(Default)]
struct Recorder {
    stopped: Mutex<Vec<String>>,
}

impl HostDispatch for Recorder {
    fn dispatch(
        &self,
        ctx: &visutex_lib::addon_runtime::dispatch::RequestContext,
        request: visutex_lib::addon_runtime::dispatch::Request,
        reply: visutex_lib::addon_runtime::dispatch::ReplySender,
    ) {
        Unavailable.dispatch(ctx, request, reply);
    }

    fn addon_stopped(&self, addon_id: &str) {
        self.stopped.lock().unwrap().push(addon_id.to_string());
    }
}

struct Harness {
    supervisor: Supervisor,
    base: PathBuf,
    statuses: Arc<Mutex<Vec<RuntimeStatus>>>,
    recorder: Arc<Recorder>,
}

fn config(base: &Path) -> SupervisorConfig {
    SupervisorConfig {
        init_timeout: Duration::from_secs(2),
        shutdown_timeout: Duration::from_secs(1),
        exit_grace: Duration::from_secs(1),
        restart_delays: vec![Duration::from_millis(100)],
        restart_window: Duration::from_secs(600),
        max_restarts: 3,
        hang_after: Duration::from_secs(1),
        rate_limit: 500,
        rate_seconds: 1,
        tick: Duration::from_millis(20),
        log_dir: Some(base.join("logs")),
        ..SupervisorConfig::default()
    }
}

fn harness(name: &str) -> Harness {
    let base = temp_dir(name);
    let statuses: Arc<Mutex<Vec<RuntimeStatus>>> = Arc::default();
    let recorder: Arc<Recorder> = Arc::default();
    let sink = Arc::clone(&statuses);
    let host = HostServices {
        dispatch: recorder.clone(),
        windows: Arc::new(FixedWindows),
        on_status: Some(Arc::new(move |status: &RuntimeStatus| {
            sink.lock().unwrap().push(status.clone());
        })),
    };
    Harness {
        supervisor: Supervisor::new(config(&base), host),
        base,
        statuses,
        recorder,
    }
}

fn wait_state(h: &Harness, id: &str, state: RunState, seconds: u64) -> RuntimeStatus {
    h.supervisor
        .wait_for(id, Duration::from_secs(seconds), |status| {
            status.state == state
        })
        .unwrap_or_else(|| {
            panic!(
                "Zustand {state:?} nicht erreicht; zuletzt {:?}",
                h.supervisor.status(id)
            )
        })
}

fn command(h: &Harness, id: &str, name: &str) -> Result<Value, i64> {
    h.supervisor
        .execute_command(id, name, Some("main"), Map::new())
        .map_err(|error| error.code)?
        .wait(Duration::from_secs(5))
        .map_err(|error| error.code)
}

fn size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    condition()
}

/// Die Datei wächst nicht mehr (Prozess tot).
fn assert_stopped(path: &Path) {
    std::thread::sleep(Duration::from_millis(400));
    let before = size(path);
    assert!(before > 0, "{} hat nie gelebt", path.display());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        size(path),
        before,
        "{} wächst noch – Prozess lebt",
        path.display()
    );
}

fn assert_alive(path: &Path) {
    assert!(
        wait_until(Duration::from_secs(10), || size(path) >= 2),
        "{} lebt nicht",
        path.display()
    );
    let before = size(path);
    assert!(
        wait_until(Duration::from_secs(5), || size(path) > before),
        "{} wächst nicht",
        path.display()
    );
}

// ---------------------------------------------------------------- Lebenszyklus

#[test]
fn start_initialize_befehle_ereignisse_und_shutdown() {
    let h = harness("ok");
    let def = definition(
        &h.base,
        "gut",
        &["rpc", "ok"],
        r#", "events": ["documentChanged", "documentSaved"]"#,
    );
    h.supervisor.start(def).unwrap();
    let running = wait_state(&h, "gut", RunState::Running, 10);
    assert!(running.pid.is_some());
    assert_eq!(running.start, "onActivate");

    // Befehl, eingebaute Host-Methoden, Weiterleitung an HostDispatch
    let echo = command(&h, "gut", "echo").unwrap();
    assert_eq!(echo["command"], "echo");
    assert_eq!(echo["params"]["window"], "main");
    let info = command(&h, "gut", "info").unwrap();
    assert_eq!(info["result"]["apiVersion"], "1.0");
    assert_eq!(info["result"]["version"], env!("CARGO_PKG_VERSION"));
    let ping = command(&h, "gut", "ping").unwrap();
    assert_eq!(ping["result"], json!({}));
    let windows = command(&h, "gut", "windows").unwrap();
    assert_eq!(windows["result"][0]["window"], "main");
    let doc = command(&h, "gut", "doc").unwrap();
    assert_eq!(doc["error"]["code"], -32023, "Unsupported bis AD-7: {doc}");
    command(&h, "gut", "log").unwrap();

    // Ereignisse nur, wenn abonniert
    h.supervisor.send_event(
        "documentChanged",
        json!({"window": "main", "revision": 3, "mode": "visual"}),
    );
    h.supervisor
        .send_event("compileFinished", json!({"window": "main", "ok": true}));
    h.supervisor.send_event(
        "documentSaved",
        json!({"window": "main", "path": "a.tex", "kind": "tex"}),
    );
    let events = command(&h, "gut", "events").unwrap();
    assert_eq!(
        events["events"],
        json!(["documentChanged", "documentSaved"])
    );

    // Protokoll
    let log = h.supervisor.log_tail("gut", 200).unwrap();
    assert!(
        log.iter().any(|line| line.contains("Hallo Protokoll")),
        "{log:?}"
    );
    assert!(log.iter().any(|line| line.contains("Start:")));

    // Geordnetes Ende
    let started = Instant::now();
    h.supervisor.stop("gut", StopKind::User);
    let stopped = h.supervisor.status("gut").unwrap();
    assert_eq!(stopped.state, RunState::Stopped);
    assert_eq!(stopped.reason_kind, Some(ReasonKind::User));
    assert_eq!(stopped.exit_code, Some(0));
    assert!(stopped.pid.is_none());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "shutdown dauerte {:?}",
        started.elapsed()
    );
    assert!(h
        .recorder
        .stopped
        .lock()
        .unwrap()
        .contains(&"gut".to_string()));
    // Zustandswechsel wurden gemeldet
    let seen: Vec<RunState> = h
        .statuses
        .lock()
        .unwrap()
        .iter()
        .map(|status| status.state)
        .collect();
    for state in [
        RunState::Starting,
        RunState::Running,
        RunState::Stopping,
        RunState::Stopped,
    ] {
        assert!(seen.contains(&state), "{state:?} fehlt in {seen:?}");
    }
}

#[test]
fn absturz_neustart_bis_zur_grenze_dann_failed() {
    let h = harness("crash");
    h.supervisor
        .start(definition(
            &h.base,
            "crash",
            &["rpc", "crash-later", "150"],
            "",
        ))
        .unwrap();
    let failed = h
        .supervisor
        .wait_for("crash", Duration::from_secs(30), |status| {
            status.state == RunState::Failed && status.restart_at.is_none() && status.restarts == 3
        })
        .unwrap_or_else(|| panic!("keine Grenze: {:?}", h.supervisor.status("crash")));
    assert_eq!(failed.reason_kind, Some(ReasonKind::Crashed));
    assert!(failed.reason.unwrap().contains("nicht mehr von selbst"));
    assert_eq!(failed.exit_code, Some(7));
    let runs = h
        .statuses
        .lock()
        .unwrap()
        .iter()
        .filter(|status| status.state == RunState::Running)
        .count();
    assert_eq!(runs, 4, "1 Start + 3 automatische Neustarts");
    // Bleibt failed (kein weiterer Neustart)
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        h.supervisor.status("crash").unwrap().state,
        RunState::Failed
    );
    // Von Hand neu starten setzt die Grenze zurück
    h.supervisor.restart("crash").unwrap();
    wait_state(&h, "crash", RunState::Running, 10);
    h.supervisor.stop("crash", StopKind::User);
}

#[test]
fn absturz_beim_start_und_falsche_api_starten_nicht_neu() {
    let h = harness("init");
    h.supervisor
        .start(definition(
            &h.base,
            "initcrash",
            &["rpc", "crash-on-init"],
            "",
        ))
        .unwrap();
    h.supervisor
        .start(definition(&h.base, "alt", &["rpc", "old-api"], ""))
        .unwrap();
    let crash = wait_state(&h, "initcrash", RunState::Failed, 10);
    assert_eq!(crash.reason_kind, Some(ReasonKind::InitFailed));
    let old = wait_state(&h, "alt", RunState::Failed, 10);
    assert_eq!(old.reason_kind, Some(ReasonKind::Incompatible));
    assert!(old.reason.unwrap().contains("9.0"));
    std::thread::sleep(Duration::from_millis(500));
    for id in ["initcrash", "alt"] {
        let status = h.supervisor.status(id).unwrap();
        assert_eq!(status.state, RunState::Failed);
        assert!(status.restart_at.is_none());
        assert_eq!(status.restarts, 0);
    }
}

#[test]
fn keine_antwort_auf_initialize_wird_nach_frist_beendet() {
    let h = harness("hanginit");
    let started = Instant::now();
    h.supervisor
        .start(definition(&h.base, "stumm", &["rpc", "hang-init"], ""))
        .unwrap();
    let failed = wait_state(&h, "stumm", RunState::Failed, 10);
    let elapsed = started.elapsed();
    assert_eq!(failed.reason_kind, Some(ReasonKind::InitTimeout));
    assert!(
        elapsed >= Duration::from_millis(1600) && elapsed < Duration::from_secs(5),
        "Frist 2 s, gemessen {elapsed:?}"
    );
    assert!(failed.restart_at.is_none());
}

#[test]
fn startfehler_sind_klar() {
    let h = harness("spawn");
    let mut def = definition(&h.base, "fehlt", &["rpc", "ok"], "");
    std::fs::remove_file(def.addon_dir.join("bin").join(exe_name())).unwrap();
    let error = h.supervisor.start(def.clone()).unwrap_err();
    assert!(error.contains("test_addon"), "{error}");
    let status = h.supervisor.status("fehlt").unwrap();
    assert_eq!(status.state, RunState::Failed);
    assert_eq!(status.reason_kind, Some(ReasonKind::SpawnFailed));
    def.manifest.requires = vec![serde_json::from_value(json!({
        "command": "gibt-es-nicht-visutex-xyz", "name": "Python 9"
    }))
    .unwrap()];
    let error = h.supervisor.start(def).unwrap_err();
    assert!(error.contains("Python 9"), "{error}");
    assert_eq!(
        h.supervisor.status("fehlt").unwrap().reason_kind,
        Some(ReasonKind::Requirement)
    );
}

#[test]
fn haengendes_addon_das_nicht_liest_wird_beendet() {
    let h = harness("block");
    h.supervisor
        .start(definition(&h.base, "block", &["rpc", "ok"], ""))
        .unwrap();
    wait_state(&h, "block", RunState::Running, 10);
    // Danach liest das Add-on stdin nicht mehr.
    command(&h, "block", "block").unwrap();
    // Große Befehle füllen die Pipe; die älteste Nachricht altert → hängt.
    let mut args = Map::new();
    args.insert("ballast".into(), Value::String("x".repeat(512 * 1024)));
    for _ in 0..8 {
        let _ = h
            .supervisor
            .execute_command("block", "echo", None, args.clone());
    }
    let failed = h
        .supervisor
        .wait_for("block", Duration::from_secs(15), |status| {
            status.state == RunState::Failed && status.reason_kind == Some(ReasonKind::Hung)
        })
        .unwrap_or_else(|| {
            panic!(
                "nicht als hängend erkannt: {:?}",
                h.supervisor.status("block")
            )
        });
    assert!(
        failed.restart_at.is_some(),
        "Hängen zählt als Absturz (Neustart-Regel)"
    );
    // Neustart läuft wieder an
    wait_state(&h, "block", RunState::Running, 10);
    h.supervisor.stop("block", StopKind::User);
}

#[test]
fn haengender_befehl_laesst_sich_abbrechen() {
    let h = harness("cancel");
    h.supervisor
        .start(definition(&h.base, "langsam", &["rpc", "ok"], ""))
        .unwrap();
    wait_state(&h, "langsam", RunState::Running, 10);
    let pending = h
        .supervisor
        .execute_command("langsam", "hang", Some("main"), Map::new())
        .unwrap();
    let error = pending.wait(Duration::from_millis(300)).unwrap_err();
    assert_eq!(error.code, -32021, "Timeout beim Warten");
    let status = h
        .supervisor
        .wait_for("langsam", Duration::from_secs(2), |status| {
            status.oldest_request_ms.is_some_and(|ms| ms >= 300)
        })
        .unwrap();
    assert_eq!(status.pending_requests, 1);
    assert!(h.supervisor.cancel_request("langsam", pending.request_id()));
    let error = pending.wait(Duration::from_secs(5)).unwrap_err();
    assert_eq!(error.code, -32800);
    assert_eq!(h.supervisor.status("langsam").unwrap().pending_requests, 0);
    h.supervisor.stop("langsam", StopKind::User);
}

#[test]
fn ignoriertes_shutdown_wird_nach_fristen_hart_beendet() {
    let h = harness("ignore");
    h.supervisor
        .start(definition(&h.base, "stur", &["rpc", "ignore-shutdown"], ""))
        .unwrap();
    wait_state(&h, "stur", RunState::Running, 10);
    let started = Instant::now();
    h.supervisor.stop("stur", StopKind::User);
    let elapsed = started.elapsed();
    let status = h.supervisor.status("stur").unwrap();
    assert_eq!(status.state, RunState::Stopped);
    assert_eq!(status.reason_kind, Some(ReasonKind::User));
    // shutdown 1 s + Frist 1 s (+ unter Unix SIGTERM-Frist)
    assert!(
        elapsed >= Duration::from_millis(1800) && elapsed < Duration::from_secs(8),
        "{elapsed:?}"
    );
}

#[test]
fn selbst_beendet_mit_code_0_ist_aus_ohne_neustart() {
    let h = harness("exit0");
    h.supervisor
        .start(definition(&h.base, "fertig", &["rpc", "exit-0"], ""))
        .unwrap();
    let status = h
        .supervisor
        .wait_for("fertig", Duration::from_secs(10), |status| {
            status.state == RunState::Stopped && status.reason_kind == Some(ReasonKind::SelfExit)
        })
        .unwrap();
    assert!(status.restart_at.is_none());
}

#[test]
fn flutendes_addon_wird_beendet() {
    let h = harness("flood");
    h.supervisor
        .start(definition(&h.base, "flut", &["rpc", "flood"], ""))
        .unwrap();
    let status = h
        .supervisor
        .wait_for("flut", Duration::from_secs(15), |status| {
            status.reason_kind == Some(ReasonKind::Flooding)
        })
        .unwrap_or_else(|| panic!("kein Fluten erkannt: {:?}", h.supervisor.status("flut")));
    assert_eq!(status.state, RunState::Failed);
    h.supervisor.stop("flut", StopKind::User);
}

#[test]
fn on_command_startet_erst_beim_befehl() {
    let h = harness("oncommand");
    let mut def = definition(&h.base, "spaet", &["rpc", "ok"], "");
    if let Some(run) = def.manifest.run.as_mut() {
        run.start = "onCommand".into();
    }
    assert!(def.starts_on_command());
    h.supervisor.register(def);
    assert_eq!(
        h.supervisor.status("spaet").unwrap().state,
        RunState::Stopped
    );
    let echo = command(&h, "spaet", "echo").unwrap();
    assert_eq!(echo["command"], "echo");
    assert_eq!(
        h.supervisor.status("spaet").unwrap().state,
        RunState::Running
    );
    h.supervisor.stop("spaet", StopKind::User);
}

// ---------------------------------------------------------------- Prozessbaum

#[test]
fn deaktivieren_beendet_den_ganzen_baum() {
    let h = harness("disable");
    let work = h.base.join("beats");
    let work_text = work.to_string_lossy().into_owned();
    h.supervisor
        .start(definition(
            &h.base,
            "baum",
            &["rpc", "tree", &work_text],
            "",
        ))
        .unwrap();
    wait_state(&h, "baum", RunState::Running, 10);
    assert_alive(&work.join("child.beat"));
    assert_alive(&work.join("grand.beat"));
    h.supervisor.forget("baum", StopKind::Disabled);
    assert!(h.supervisor.status("baum").is_none());
    assert_stopped(&work.join("child.beat"));
    assert_stopped(&work.join("grand.beat"));
}

#[test]
fn app_ende_beendet_alle_parallel() {
    let h = harness("exit");
    let mut beats = Vec::new();
    for id in ["eins", "zwei"] {
        let work = h.base.join(format!("beats-{id}"));
        let work_text = work.to_string_lossy().into_owned();
        h.supervisor
            .start(definition(&h.base, id, &["rpc", "tree", &work_text], ""))
            .unwrap();
        beats.push(work);
    }
    let stur = h.base.join("beats-stur");
    h.supervisor
        .start(definition(&h.base, "stur", &["rpc", "ignore-shutdown"], ""))
        .unwrap();
    for id in ["eins", "zwei", "stur"] {
        wait_state(&h, id, RunState::Running, 10);
    }
    for work in &beats {
        assert_alive(&work.join("grand.beat"));
    }
    let started = Instant::now();
    h.supervisor.shutdown_all(Duration::from_secs(3));
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(6),
        "App-Ende dauerte {elapsed:?}"
    );
    for id in ["eins", "zwei", "stur"] {
        let status = h.supervisor.status(id).unwrap();
        assert_eq!(status.state, RunState::Stopped, "{id}: {status:?}");
        assert_eq!(status.reason_kind, Some(ReasonKind::AppExit));
    }
    for work in &beats {
        assert_stopped(&work.join("child.beat"));
        assert_stopped(&work.join("grand.beat"));
    }
    // Nach dem App-Ende startet nichts mehr
    assert!(h
        .supervisor
        .start(definition(&h.base, "danach", &["rpc", "ok"], ""))
        .is_err());
    let _ = stur;
}

// ---------------------------------------------------------------- Verwaltung (addons.rs-Hooks)

#[test]
fn update_und_entfernen_beenden_vorher() {
    use visutex_lib::addon_runtime::app;
    use visutex_lib::addons::AddonDirs;

    let h = harness("update");
    // Den Supervisor als den der „App“ einsetzen (einziger Test, der das tut).
    let base = h.base.clone();
    assert!(app::install(h.supervisor), "Laufzeit schon gesetzt");
    let runtime = app::get().unwrap();
    let dirs = AddonDirs {
        user: base.join("addons"),
        builtin: None,
    };
    let work = base.join("beats");
    let work_text = work.to_string_lossy().into_owned();
    let source = base.join("quelle-1");
    make_addon(&source, "upd", "1.0.0", &["rpc", "tree", &work_text], "");
    dirs.install(&source).unwrap();
    // Nach der Installation aus; Code einschalten startet den Prozess
    app::sync(&dirs, "upd");
    assert!(!runtime.is_registered("upd"));
    dirs.set_code_enabled("upd", true).unwrap();
    app::sync(&dirs, "upd");
    let first = runtime
        .wait_for("upd", Duration::from_secs(10), |status| {
            status.state == RunState::Running
        })
        .unwrap();
    assert_alive(&work.join("grand.beat"));

    // Update: Hook beendet vor dem Ersetzen (sonst unter Windows: laufende EXE gesperrt)
    let source2 = base.join("quelle-2");
    make_addon(&source2, "upd", "1.1.0", &["rpc", "tree", &work_text], "");
    dirs.install(&source2).unwrap();
    assert_eq!(
        runtime.status("upd").unwrap().reason_kind,
        Some(ReasonKind::Update)
    );
    assert_eq!(dirs.find("upd").unwrap().manifest.version, "1.1.0");
    app::after_install(&dirs, Some("upd"));
    let second = runtime
        .wait_for("upd", Duration::from_secs(10), |status| {
            status.state == RunState::Running
        })
        .unwrap();
    assert_ne!(first.pid, second.pid);

    // Ausschalten (Hauptschalter) beendet
    dirs.set_enabled("upd", false).unwrap();
    app::sync(&dirs, "upd");
    assert!(!runtime.is_registered("upd"));
    assert_stopped(&work.join("grand.beat"));
    dirs.set_enabled("upd", true).unwrap();
    app::sync(&dirs, "upd");
    runtime
        .wait_for("upd", Duration::from_secs(10), |status| {
            status.state == RunState::Running
        })
        .unwrap();

    // Entfernen beendet vorher und vergisst das Add-on
    dirs.remove("upd").unwrap();
    assert!(!runtime.is_registered("upd"));
    assert!(!base.join("addons").join("upd").exists());
    assert_stopped(&work.join("child.beat"));
    let _ = h.statuses;
    let _ = h.recorder;
}

// ---------------------------------------------------------------- Host-API (AD-9/AD-10) mit Fenster-Attrappe

mod host_api {
    use super::*;
    use visutex_lib::addon_runtime::bridge::{Bridge, WindowCandidate, WindowPort};
    use visutex_lib::addon_runtime::host::{Host, HostEnv, UiItem};

    /// Fenster „main“: beantwortet die Primitive wie das Frontend, Dialoge bleiben offen.
    struct ScriptedWindow {
        bridge: &'static Bridge,
        project: PathBuf,
        sent: Mutex<Vec<Value>>,
        cancels: Mutex<Vec<String>>,
    }

    impl WindowPort for ScriptedWindow {
        fn windows(&self) -> Vec<WindowCandidate> {
            vec![WindowCandidate {
                label: "main".into(),
                last_focus: 1,
            }]
        }

        fn emit_request(&self, _label: &str, envelope: &Value) -> Result<(), String> {
            self.sent.lock().unwrap().push(envelope.clone());
            let project = self.project.to_string_lossy().into_owned();
            let main = self
                .project
                .join("haupt.tex")
                .to_string_lossy()
                .into_owned();
            let result = match envelope["method"].as_str().unwrap_or_default() {
                "snapshot" => Some(json!({
                    "revision": 3, "mode": "visual", "slidesOpen": false, "saved": true, "dirty": false,
                    "settings": {}, "path": main, "projectRoot": project,
                    "doc": {"type": "doc", "content": [
                        {"type": "heading", "attrs": {"level": 1}, "content": [{"type": "text", "text": "Einleitung"}]},
                        {"type": "paragraph", "content": [{"type": "text", "text": "Hallo Welt."}]}
                    ]}
                })),
                "projectInfo" => Some(json!({ "projectRoot": project, "path": main })),
                "uiNotify" => Some(json!({})),
                _ => None,
            };
            if let Some(result) = result {
                let id = envelope["requestId"].as_str().unwrap().to_string();
                let bridge = self.bridge;
                std::thread::spawn(move || {
                    let _ = bridge.respond("main", &id, &json!({"ok": true, "result": result}));
                });
            }
            Ok(())
        }

        fn emit_cancel(&self, _label: &str, request_id: &str) {
            self.cancels.lock().unwrap().push(request_id.to_string());
        }
    }

    struct Env {
        window: ScriptedWindow,
        commands: Mutex<Vec<(String, usize)>>,
    }

    impl HostEnv for Env {
        fn port(&self) -> &dyn WindowPort {
            &self.window
        }
        fn ui_items_changed(&self, items: &[UiItem]) {
            let _ = items;
        }
        fn commands_changed(&self, addon_id: &str, commands: &[Value]) {
            self.commands
                .lock()
                .unwrap()
                .push((addon_id.to_string(), commands.len()));
        }
    }

    fn call(
        h: &Harness,
        id: &str,
        method: &str,
        params: Value,
        cancel_after: Option<u64>,
    ) -> Value {
        let mut args = Map::new();
        args.insert("method".into(), json!(method));
        args.insert("params".into(), params);
        if let Some(ms) = cancel_after {
            args.insert("cancelAfterMs".into(), json!(ms));
        }
        h.supervisor
            .execute_command(id, "call", Some("main"), args)
            .unwrap()
            .wait(Duration::from_secs(10))
            .unwrap()
    }

    #[test]
    fn echtes_addon_nutzt_dokument_projekt_oberflaeche_einstellungen_und_befehle() {
        let base = temp_dir("host");
        let project = base.join("projekt");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("haupt.tex"), "Haupt").unwrap();
        std::fs::write(project.join("daten.csv"), "a;b").unwrap();
        std::fs::write(base.join("geheim.txt"), "geheim").unwrap();
        let bridge: &'static Bridge =
            Box::leak(Box::new(Bridge::with_timeout(Duration::from_secs(5))));
        bridge.set_ready("main", true);
        let env = Arc::new(Env {
            window: ScriptedWindow {
                bridge,
                project: project.clone(),
                sent: Mutex::new(Vec::new()),
                cancels: Mutex::new(Vec::new()),
            },
            commands: Mutex::new(Vec::new()),
        });
        let host = Arc::new(Host::new(bridge, env.clone() as Arc<dyn HostEnv>));
        let services = HostServices {
            dispatch: host.clone(),
            windows: Arc::new(FixedWindows),
            on_status: None,
        };
        let h = Harness {
            supervisor: Supervisor::new(config(&base), services),
            base: base.clone(),
            statuses: Arc::default(),
            recorder: Arc::default(),
        };
        let def = definition(
            &h.base,
            "werkzeug",
            &["rpc", "ok"],
            r#", "events": ["settingsChanged", "documentChanged"],
                 "settings": [{"key": "grenze", "type": "number", "label": "Grenze", "default": 2, "min": 1, "max": 9}]"#,
        );
        h.supervisor.start(def).unwrap();
        wait_state(&h, "werkzeug", RunState::Running, 10);

        // Dokument über die Brücke
        let doc = call(&h, "werkzeug", "document.get", json!({}), None);
        assert_eq!(doc["result"]["blocks"][1]["text"], "Hallo Welt.", "{doc}");
        assert_eq!(doc["result"]["revision"], 3);
        // Projektdateien mit Pfadgrenzen
        let read = call(
            &h,
            "werkzeug",
            "project.read",
            json!({"path": "daten.csv"}),
            None,
        );
        assert_eq!(read["result"]["content"], "a;b", "{read}");
        let outside = call(
            &h,
            "werkzeug",
            "project.read",
            json!({"path": "../geheim.txt"}),
            None,
        );
        assert_eq!(
            outside["error"]["code"], -32017,
            "PathNotAllowed: {outside}"
        );
        let main = call(
            &h,
            "werkzeug",
            "project.write",
            json!({"path": "haupt.tex", "content": "x"}),
            None,
        );
        assert_eq!(main["error"]["code"], -32018, "FileIsOpenDocument: {main}");
        assert_eq!(
            std::fs::read_to_string(project.join("haupt.tex")).unwrap(),
            "Haupt"
        );
        // Hinweiszeile
        let notify = call(
            &h,
            "werkzeug",
            "ui.notify",
            json!({"text": "Fertig."}),
            None,
        );
        assert_eq!(notify["result"], json!({}), "{notify}");
        // Dialog, den das Add-on per $/cancelRequest abbricht → Fenster bekommt addon-cancel
        let started = Instant::now();
        let confirm = call(
            &h,
            "werkzeug",
            "ui.confirm",
            json!({"title": "Sicher?", "text": "?"}),
            Some(200),
        );
        assert_eq!(confirm["error"]["code"], -32800, "{confirm}");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(env.window.cancels.lock().unwrap().len(), 1);
        let dialog = env
            .window
            .sent
            .lock()
            .unwrap()
            .iter()
            .find(|envelope| envelope["method"] == "uiDialog")
            .cloned()
            .unwrap();
        assert_eq!(dialog["params"]["addon"]["name"], "Test werkzeug");
        // Einstellungen: Typprüfung, speichern
        let bad = call(
            &h,
            "werkzeug",
            "settings.set",
            json!({"values": {"grenze": "viel"}}),
            None,
        );
        assert_eq!(bad["error"]["code"], -32602);
        let good = call(
            &h,
            "werkzeug",
            "settings.set",
            json!({"values": {"grenze": 4}}),
            None,
        );
        assert_eq!(good["result"]["settings"]["grenze"], 4);
        let get = call(
            &h,
            "werkzeug",
            "settings.get",
            json!({"key": "grenze"}),
            None,
        );
        assert_eq!(get["result"]["value"], 4);
        // Einstellungen aus der Verwaltung → settingsChanged nur an dieses Add-on
        h.supervisor.send_event_to(
            "werkzeug",
            "settingsChanged",
            json!({"settings": {"grenze": 5}}),
        );
        h.supervisor
            .send_event_to("anderes", "documentChanged", json!({"window": "main"}));
        let events = command(&h, "werkzeug", "eventData").unwrap();
        assert_eq!(
            events["events"],
            json!([{"event": "settingsChanged", "params": {"settings": {"grenze": 5}}}])
        );
        // Statuszeile, dynamische Befehle
        let status = call(
            &h,
            "werkzeug",
            "ui.statusItem",
            json!({"id": "s", "text": "verbunden"}),
            None,
        );
        assert_eq!(status["result"], json!({}), "{status}");
        assert_eq!(host.ui_items().len(), 1);
        let register = call(
            &h,
            "werkzeug",
            "commands.register",
            json!({"id": "zaehlen", "title": "Zählen", "icon": "Σ"}),
            None,
        );
        assert_eq!(
            register["result"]["command"]["places"],
            json!(["ribbon", "palette"]),
            "{register}"
        );
        assert_eq!(h.supervisor.dynamic_commands("werkzeug").len(), 1);
        let invalid = call(
            &h,
            "werkzeug",
            "commands.register",
            json!({"id": "x", "icon": "a.svg"}),
            None,
        );
        assert_eq!(invalid["error"]["code"], -32602);
        // Prozessende: Statuszeile leer, dynamische Befehle weg
        h.supervisor.stop("werkzeug", StopKind::User);
        // `addon_stopped` läuft nach dem Zustandswechsel auf dem Aufsichts-Thread
        assert!(wait_until(Duration::from_secs(3), || host
            .ui_items()
            .is_empty()));
        assert!(wait_until(Duration::from_secs(3), || env
            .commands
            .lock()
            .unwrap()
            .last()
            .is_some_and(|(_, count)| *count == 0)));
        assert!(h.supervisor.dynamic_commands("werkzeug").is_empty());
        let commands = env.commands.lock().unwrap().clone();
        assert_eq!(commands.last(), Some(&("werkzeug".to_string(), 0)));
        assert!(commands.contains(&("werkzeug".to_string(), 1)));
        let _ = std::fs::remove_dir_all(&base);
    }
}
