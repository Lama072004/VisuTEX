//! Integrationstests der Add-on-Prozessführung (AD-3): echte Prozesse über das Test-Add-on
//! (`src/bin/test_addon.rs`). Aufruf: `cargo test --features test-addon --test addon_runtime`.
#![cfg(feature = "test-addon")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use serde_json::Value;
use visutex_lib::addon_runtime::log::{AddonLog, LogConfig};
use visutex_lib::addon_runtime::process::{
    AddonProcess, ExitInfo, Limits, ProcessEvent, SendError, SpawnError, SpawnSpec, VisutexVars,
};

const PING: &str = r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":{}}"#;

fn test_addon() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_test_addon"))
}

fn temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "visutex-addon-rt-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_spec(id: &str, args: &[&str], dir: &Path) -> SpawnSpec {
    SpawnSpec {
        addon_id: id.to_string(),
        program: test_addon(),
        args: args.iter().map(|arg| arg.to_string()).collect(),
        cwd: dir.to_path_buf(),
        env: BTreeMap::new(),
        vars: VisutexVars {
            api_version: "1.0".into(),
            app_version: "0.0.0-test".into(),
            locale: "de".into(),
            data_dir: dir.join("data"),
        },
        limits: Limits::default(),
        log: None,
    }
}

fn spawn(spec: SpawnSpec) -> (AddonProcess, Receiver<ProcessEvent>) {
    AddonProcess::spawn(spec).expect("Start des Test-Add-ons")
}

/// Sammelt Ereignisse bis einschließlich `Exit`.
fn collect(rx: &Receiver<ProcessEvent>, timeout: Duration) -> Vec<ProcessEvent> {
    let deadline = Instant::now() + timeout;
    let mut events = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(event) => {
                let done = matches!(event, ProcessEvent::Exit(_));
                events.push(event);
                if done {
                    return events;
                }
            }
            Err(error) => panic!("Kein Exit-Ereignis ({error}); bisher: {events:?}"),
        }
    }
}

fn next_line(rx: &Receiver<ProcessEvent>) -> String {
    loop {
        match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(ProcessEvent::Line(line)) => return line,
            Ok(ProcessEvent::Exit(info)) => panic!("Prozess endete vorzeitig: {info:?}"),
            Ok(_) => {}
            Err(error) => panic!("Keine Zeile ({error})"),
        }
    }
}

fn exit_of(events: &[ProcessEvent]) -> ExitInfo {
    match events.last() {
        Some(ProcessEvent::Exit(info)) => info.clone(),
        other => panic!("Letztes Ereignis ist kein Exit: {other:?}"),
    }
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

/// Prüft, dass die Datei nach dem Beenden nicht mehr wächst (Prozess tot).
fn assert_stopped(path: &Path) {
    std::thread::sleep(Duration::from_millis(500));
    let before = size(path);
    assert!(
        before > 0,
        "{} hat nie ein Lebenszeichen geschrieben",
        path.display()
    );
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        size(path),
        before,
        "{} wächst noch – der Prozess lebt",
        path.display()
    );
}

// ---------------------------------------------------------------- Start / Echo / Ende

#[test]
fn start_und_echo_in_reihenfolge() {
    let dir = temp_dir("echo");
    let (process, rx) = spawn(make_spec("echo", &["echo"], &dir));
    assert!(process.is_running());
    let mut sent = Vec::new();
    for index in 0..300 {
        let line = format!(r#"{{"jsonrpc":"2.0","id":{index},"method":"ping","params":{{}}}}"#);
        process.send(&line).unwrap();
        sent.push(line);
    }
    // Mit abschließendem Zeilenende ist erlaubt.
    process.send(&format!("{PING}\n")).unwrap();
    sent.push(PING.to_string());
    for expected in &sent {
        assert_eq!(&next_line(&rx), expected);
    }
    // stdin schließen → EOF → Code 0, nicht erzwungen.
    let info = process.terminate(Duration::from_secs(10));
    assert!(info.success(), "{info:?}");
    assert_eq!(info.signal, None);
    assert!(!process.is_running());
    let rest = collect(&rx, Duration::from_secs(5));
    assert_eq!(exit_of(&rest), info);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shutdown_anfrage_beendet_sauber() {
    let dir = temp_dir("shutdown");
    let (process, rx) = spawn(make_spec("sd", &["echo"], &dir));
    process
        .send(r#"{"jsonrpc":"2.0","id":7,"method":"shutdown","params":{}}"#)
        .unwrap();
    let reply: Value = serde_json::from_str(&next_line(&rx)).unwrap();
    assert_eq!(reply["id"], 7);
    assert_eq!(reply["result"], Value::Null);
    let events = collect(&rx, Duration::from_secs(10));
    let info = exit_of(&events);
    assert_eq!(info.code, Some(0));
    assert!(!info.forced);
    assert_eq!(process.exit_info(), Some(info));
    // Danach nimmt der Prozess nichts mehr an.
    assert_eq!(process.send(PING), Err(SendError::Closed));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn absturz_wird_mit_code_erkannt() {
    let dir = temp_dir("crash");
    let mut spec = make_spec("crash", &["crash", "7"], &dir);
    spec.limits.forward_stderr = true;
    let base = temp_dir("crash-log");
    let log = AddonLog::open(&base, "crash", LogConfig::default()).unwrap();
    spec.log = Some(log.clone());
    let (process, rx) = spawn(spec);
    let events = collect(&rx, Duration::from_secs(10));
    assert!(events
        .iter()
        .any(|event| matches!(event, ProcessEvent::Line(line) if line.contains("about.to.crash"))));
    assert!(events.iter().any(
        |event| matches!(event, ProcessEvent::Stderr(text) if text.contains("Absturz mit Code 7"))
    ));
    let info = exit_of(&events);
    assert_eq!(info.code, Some(7));
    assert!(!info.forced);
    assert!(!info.success());
    assert!(!process.is_running());

    assert!(log.flush(Duration::from_secs(5)));
    let text = std::fs::read_to_string(log.path()).unwrap();
    assert!(text.contains("[host] Start:"), "{text}");
    assert!(text.contains("[stderr] Absturz mit Code 7"), "{text}");
    assert!(text.contains("[host] Ende: Code 7"), "{text}");
    drop(process);
    drop(log);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn haengender_prozess_wird_nach_frist_beendet() {
    let dir = temp_dir("hang");
    let (process, rx) = spawn(make_spec("hang", &["hang"], &dir));
    process.send(PING).unwrap();
    let started = Instant::now();
    let info = process.terminate(Duration::from_millis(300));
    assert!(info.forced, "{info:?}");
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(!process.is_running());
    // Exit ist das letzte Ereignis.
    let events = collect(&rx, Duration::from_secs(5));
    assert_eq!(exit_of(&events), info);
    #[cfg(unix)]
    {
        // Unix: SIGTERM an die Gruppe beendet den hängenden Prozess.
        assert_eq!(info.signal, Some(15));
        assert_eq!(info.code, None);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn kill_beendet_sofort() {
    let dir = temp_dir("kill");
    let (process, rx) = spawn(make_spec("kill", &["hang"], &dir));
    process.kill();
    let events = collect(&rx, Duration::from_secs(10));
    assert!(exit_of(&events).forced);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn uebergrosse_zeile_beendet_das_addon() {
    let dir = temp_dir("bigline");
    let mut spec = make_spec("big", &["bigline", "600000"], &dir);
    spec.limits.max_line_bytes = 100_000;
    let (_process, rx) = spawn(spec);
    let events = collect(&rx, Duration::from_secs(15));
    assert!(events.contains(&ProcessEvent::Overflow), "{events:?}");
    let info = exit_of(&events);
    assert!(info.forced);
    assert!(!info.success());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn muell_auf_stdout_wird_gemeldet_nicht_abgebrochen() {
    let dir = temp_dir("garbage");
    let base = temp_dir("garbage-log");
    let log = AddonLog::open(&base, "garbage", LogConfig::default()).unwrap();
    let mut spec = make_spec("garbage", &["garbage"], &dir);
    spec.log = Some(log.clone());
    let (process, rx) = spawn(spec);

    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline
        && !seen
            .iter()
            .any(|e| matches!(e, ProcessEvent::Line(l) if l.contains("danach")))
    {
        if let Ok(event) = rx.recv_timeout(Duration::from_millis(200)) {
            seen.push(event);
        }
    }
    let kinds: Vec<&str> = seen
        .iter()
        .map(|event| match event {
            ProcessEvent::Line(line) if line.contains("davor") => "davor",
            ProcessEvent::Line(line) if line.contains("danach") => "danach",
            ProcessEvent::Garbage { .. } => "müll",
            _ => "anderes",
        })
        .collect();
    assert_eq!(
        kinds,
        vec!["müll", "davor", "müll", "müll", "danach"],
        "{seen:?}"
    );
    // Das Add-on lebt weiter und antwortet.
    process.send(PING).unwrap();
    assert_eq!(next_line(&rx), PING);
    assert!(log.flush(Duration::from_secs(5)));
    let text = std::fs::read_to_string(log.path()).unwrap();
    assert!(text.contains("[stdout] das ist ein Debug-print"), "{text}");
    assert!(text.contains("[stdout] noch mehr Text"), "{text}");
    process.terminate(Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn stderr_flut_wird_gedrosselt_und_rotiert() {
    let dir = temp_dir("flood");
    let base = temp_dir("flood-log");
    let config = LogConfig {
        max_bytes: 64 * 1024,
        ..LogConfig::default()
    };
    let log = AddonLog::open(&base, "flood", config).unwrap();
    let mut spec = make_spec("flood", &["stderr-flood", "3000000"], &dir);
    spec.limits.stderr_bytes_per_sec = 512 * 1024;
    spec.log = Some(log.clone());
    let (process, rx) = spawn(spec);

    // Das Add-on meldet das Ende der Flut auf stdout – der Host blieb bedienbar.
    assert!(next_line(&rx).contains("flood.done"));
    process.send(PING).unwrap();
    assert_eq!(next_line(&rx), PING);
    let info = process.terminate(Duration::from_secs(10));
    assert!(info.success(), "{info:?}");

    assert!(log.flush(Duration::from_secs(10)));
    let current = size(log.path());
    let rotated = size(&log.rotated_path());
    assert!(rotated > 0, "keine Rotation (aktuell {current} Bytes)");
    // Höchstens ≈ eine Datei Größe + Sicherung (je ≤ Grenze + eine Zeile).
    assert!(
        current <= 64 * 1024 + 512 && rotated <= 64 * 1024 + 512,
        "{current} / {rotated}"
    );
    let text = std::fs::read_to_string(log.path()).unwrap();
    let all = format!(
        "{}{text}",
        std::fs::read_to_string(log.rotated_path()).unwrap_or_default()
    );
    assert!(
        all.contains("verworfen"),
        "kein Hinweis auf verworfene Zeilen"
    );
    drop(process);
    drop(log);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&base);
}

// ---------------------------------------------------------------- Prozessbaum

fn read_ready(rx: &Receiver<ProcessEvent>) {
    assert!(next_line(rx).contains("\"ready\""));
}

#[test]
fn kindprozess_baum_wird_mit_beendet() {
    let dir = temp_dir("tree");
    let work = dir.join("beats");
    let work_text = work.to_string_lossy().into_owned();
    let (process, rx) = spawn(make_spec("tree", &["tree", &work_text], &dir));
    read_ready(&rx);
    // Alle drei Prozesse leben (Hauptprozess, Kind, Enkel).
    for name in ["main.beat", "child.beat", "grand.beat"] {
        let path = work.join(name);
        assert!(
            wait_until(Duration::from_secs(5), || size(&path) >= 3),
            "{name} lebt nicht"
        );
    }
    let info = process.terminate(Duration::from_millis(200));
    assert!(info.forced, "{info:?}");
    for name in ["main.beat", "child.beat", "grand.beat"] {
        assert_stopped(&work.join(name));
    }
    let events = collect(&rx, Duration::from_secs(5));
    assert_eq!(exit_of(&events), info);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn waisen_werden_beim_ende_des_hauptprozesses_aufgeraeumt() {
    let dir = temp_dir("orphans");
    let work = dir.join("beats");
    let work_text = work.to_string_lossy().into_owned();
    let (_process, rx) = spawn(make_spec("orphans", &["tree", &work_text, "exit"], &dir));
    read_ready(&rx);
    let events = collect(&rx, Duration::from_secs(15));
    let info = exit_of(&events);
    assert_eq!(info.code, Some(0));
    assert!(!info.forced);
    // Kind und Enkel haben den Hauptprozess überlebt – VisuTeX beendet den Rest des Baums.
    assert_stopped(&work.join("child.beat"));
    assert_stopped(&work.join("grand.beat"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prozess_endet_nach_verwerfen_des_handles() {
    let dir = temp_dir("drop");
    let beat = dir.join("leben.beat");
    let beat_text = beat.to_string_lossy().into_owned();
    let (process, rx) = spawn(make_spec("drop", &["beat", &beat_text], &dir));
    assert!(wait_until(Duration::from_secs(5), || size(&beat) >= 3));
    drop(process);
    drop(rx);
    assert_stopped(&beat);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------- Schreibwarteschlange

#[test]
fn senden_blockiert_nie_und_die_warteschlange_ist_begrenzt() {
    let dir = temp_dir("queue");
    let mut spec = make_spec("queue", &["hang"], &dir);
    spec.limits.queue_messages = 20;
    spec.limits.queue_bytes = 2 * 1024 * 1024;
    let (process, _rx) = spawn(spec);
    // Zeile mit gültigem JSON-Anfang, 200 KB lang.
    let big = format!("{{\"x\":\"{}\"}}", "a".repeat(200_000));
    let mut accepted = 0usize;
    let mut refused = None;
    for _ in 0..200 {
        let started = Instant::now();
        let result = process.send(&big);
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "send hat blockiert"
        );
        match result {
            Ok(()) => accepted += 1,
            Err(error) => {
                refused = Some(error);
                break;
            }
        }
    }
    assert_eq!(
        refused,
        Some(SendError::Full),
        "nach {accepted} Nachrichten nicht voll"
    );
    assert!(accepted >= 3 && accepted <= 25, "{accepted}");
    let (messages, bytes) = process.backlog();
    assert!(messages >= 1 && bytes >= big.len());
    std::thread::sleep(Duration::from_millis(300));
    let age = process
        .oldest_pending_age()
        .expect("unzugestellte Nachrichten");
    assert!(age >= Duration::from_millis(200), "{age:?}");
    // Eine einzelne, größer als die ganze Warteschlange, wird abgewiesen.
    let huge = format!("{{\"x\":\"{}\"}}", "a".repeat(3 * 1024 * 1024));
    assert!(matches!(
        process.send(&huge),
        Err(SendError::TooLarge) | Err(SendError::Full)
    ));
    assert_eq!(process.send("a\nb"), Err(SendError::InvalidLine));
    let info = process.terminate(Duration::from_millis(200));
    assert!(info.forced);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------- Argumente und Umgebung

fn read_info(rx: &Receiver<ProcessEvent>) -> Value {
    let value: Value = serde_json::from_str(&next_line(rx)).unwrap();
    assert_eq!(value["method"], "info");
    value["params"].clone()
}

#[test]
fn argumente_werden_nicht_von_einer_shell_ausgewertet() {
    let dir = temp_dir("shell");
    let pwned = dir.join("pwned.txt");
    let injection = format!("a b & echo gehackt > \"{}\"", pwned.display());
    let args = [
        "info",
        "a b & c",
        "x;y|z",
        "%PATH%",
        "$HOME",
        "$(echo hi)",
        "`id`",
        "*.rs",
        "\"zitat\"",
        injection.as_str(),
    ];
    let (process, rx) = spawn(make_spec("shell", &args, &dir));
    let params = read_info(&rx);
    let got: Vec<String> = params["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect();
    let expected: Vec<String> = args[1..].iter().map(|arg| arg.to_string()).collect();
    assert_eq!(got, expected);
    process.terminate(Duration::from_secs(5));
    assert!(!pwned.exists(), "Shell-Einschleusung hat gewirkt");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn umgebung_ist_bereinigt_und_arbeitsordner_stimmt() {
    let dir = temp_dir("env");
    let data = dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::env::set_var("VISUTEX_TEST_SECRET_TOKEN", "geheim");
    std::env::set_var("AWS_SECRET_ACCESS_KEY", "geheim");
    std::env::set_var("PYTHONHOME", "/irgendwo");
    let mut spec = make_spec("demo-addon", &["info"], &dir);
    spec.env.insert("MEIN_WERT".into(), "42".into());
    spec.env.insert("VISUTEX_ADDON_ID".into(), "boese".into());
    let (process, rx) = spawn(spec);
    let params = read_info(&rx);
    let env: BTreeMap<String, String> = params["env"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, value)| {
            (
                key.to_ascii_uppercase(),
                value.as_str().unwrap().to_string(),
            )
        })
        .collect();
    for gone in [
        "VISUTEX_TEST_SECRET_TOKEN",
        "AWS_SECRET_ACCESS_KEY",
        "PYTHONHOME",
    ] {
        assert!(!env.contains_key(gone), "{gone} wurde vererbt");
    }
    assert!(env.contains_key("PATH"), "PATH fehlt");
    assert_eq!(env.get("MEIN_WERT").map(String::as_str), Some("42"));
    assert_eq!(
        env.get("VISUTEX_ADDON_ID").map(String::as_str),
        Some("demo-addon")
    );
    assert_eq!(
        env.get("VISUTEX_API_VERSION").map(String::as_str),
        Some("1.0")
    );
    assert_eq!(
        env.get("VISUTEX_APP_VERSION").map(String::as_str),
        Some("0.0.0-test")
    );
    assert_eq!(env.get("VISUTEX_LOCALE").map(String::as_str), Some("de"));
    assert_eq!(
        env.get("VISUTEX_DATA_DIR").map(String::as_str),
        Some(data.to_string_lossy().as_ref())
    );
    #[cfg(windows)]
    assert!(env.contains_key("SYSTEMROOT"));
    // Arbeitsordner = Add-on-Ordner.
    let cwd = PathBuf::from(params["cwd"].as_str().unwrap());
    assert_eq!(
        std::fs::canonicalize(cwd).unwrap(),
        std::fs::canonicalize(&dir).unwrap()
    );
    process.terminate(Duration::from_secs(5));
    std::env::remove_var("VISUTEX_TEST_SECRET_TOKEN");
    std::env::remove_var("AWS_SECRET_ACCESS_KEY");
    std::env::remove_var("PYTHONHOME");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------- Startfehler

#[test]
fn startfehler_sind_klar() {
    let dir = temp_dir("fehler");
    let mut spec = make_spec("x", &[], &dir);
    spec.program = dir.join("gibt-es-nicht.exe");
    assert!(matches!(
        AddonProcess::spawn(spec),
        Err(SpawnError::ProgramNotFound(_))
    ));

    let mut spec = make_spec("x", &[], &dir);
    spec.cwd = dir.join("fehlt");
    assert!(matches!(
        AddonProcess::spawn(spec),
        Err(SpawnError::WorkingDir(_))
    ));

    #[cfg(windows)]
    {
        let script = dir.join("start.bat");
        std::fs::write(&script, "@echo off\r\n").unwrap();
        let mut spec = make_spec("x", &[], &dir);
        spec.program = script;
        let error = AddonProcess::spawn(spec).unwrap_err();
        assert!(matches!(error, SpawnError::ProgramNotAllowed(_)), "{error}");
        assert!(error.to_string().contains("Batch"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = dir.join("ohne-recht");
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut spec = make_spec("x", &[], &dir);
        spec.program = file;
        assert!(matches!(AddonProcess::spawn(spec), Err(SpawnError::Os(_))));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
