//! Test-Add-on-Programm für `tests/addon_runtime.rs` (nur mit Feature `test-addon`).
//!
//! Verhält sich je nach erstem Argument (oder Umgebungsvariable `TEST_ADDON_MODE`) wie ein gutes, ein
//! hängendes, ein abstürzendes, ein flutendes Add-on usw. Nur Standardbibliothek + `serde_json`.
//!
//! Betriebsarten:
//! - `echo` (Vorgabe): jede Zeile von stdin zurück auf stdout; `shutdown`-Anfrage wird beantwortet und
//!   beendet mit Code 0; EOF auf stdin beendet mit Code 0.
//! - `hang`: liest nichts, antwortet nie, läuft „ewig“.
//! - `crash [code]`: schreibt eine Zeile und beendet mit `code` (Vorgabe 3).
//! - `bigline <bytes>`: schreibt eine JSON-artige Zeile dieser Länge ohne Zeilenende, dann hängt es.
//! - `stderr-flood <bytes>`: schreibt so viele Bytes in Zeilen auf stderr, meldet `flood.done` auf stdout,
//!   danach wie `echo`.
//! - `garbage`: Müll auf stdout (Text, ungültiges UTF-8), dazwischen gültige Zeilen, danach `echo`.
//! - `info [args…]`: meldet Argumente, Arbeitsordner und Umgebung als eine JSON-Zeile, danach `echo`.
//! - `beat <datei>`: hängt alle 50 ms ein Byte an die Datei (Lebenszeichen), läuft ewig.
//! - `tree <ordner> [exit]`: startet `tree-child` (und dieses `beat`), schreibt selbst `main.beat`,
//!   meldet `ready`; mit `exit` beendet es sich danach sofort mit Code 0 (Kinder bleiben zurück).
//! - `tree-child <ordner>`: startet `beat <ordner>/grand.beat`, schreibt `child.beat`.
//! - `rpc <verhalten> …`: regelkonformes JSON-RPC-Add-on für die Supervisor-Tests (siehe [`rpc`]).

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn out(line: &str) -> bool {
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "{line}").is_ok() && stdout.flush().is_ok()
}

fn sleep_forever() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

/// Zahl hinter `"id":` (roh, bis `,` oder `}`).
fn extract_id(line: &str) -> String {
    let Some(start) = line.find("\"id\":") else {
        return "null".to_string();
    };
    line.get(start + 5..)
        .map(|rest| {
            rest.chars()
                .take_while(|c| *c != ',' && *c != '}')
                .collect::<String>()
        })
        .unwrap_or_else(|| "null".to_string())
}

fn echo() -> ! {
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.contains("\"method\":\"shutdown\"") {
            let id = extract_id(&line);
            out(&format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":null}}"
            ));
            std::process::exit(0);
        }
        if !out(&line) {
            std::process::exit(2);
        }
    }
    std::process::exit(0);
}

fn beat(path: &Path) -> ! {
    loop {
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = file.write_all(b".");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wait_for(path: &Path, seconds: u64) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline {
        if path.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("test_addon"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args
        .first()
        .cloned()
        .or_else(|| std::env::var("TEST_ADDON_MODE").ok())
        .unwrap_or_else(|| "echo".to_string());
    let arg = |index: usize| args.get(index).cloned();

    match mode.as_str() {
        "echo" => echo(),
        "rpc" => rpc(&args),
        "hang" => sleep_forever(),
        "crash" => {
            out("{\"jsonrpc\":\"2.0\",\"method\":\"about.to.crash\",\"params\":{}}");
            let code = arg(1)
                .and_then(|text| text.parse::<i32>().ok())
                .unwrap_or(3);
            eprintln!("Absturz mit Code {code}");
            std::process::exit(code);
        }
        "bigline" => {
            let size = arg(1)
                .and_then(|text| text.parse::<usize>().ok())
                .unwrap_or(1_000_000);
            let mut stdout = std::io::stdout().lock();
            let _ = stdout.write_all(b"{\"x\":\"");
            let chunk = vec![b'a'; 64 * 1024];
            let mut written = 0usize;
            while written < size {
                let take = chunk.len().min(size - written);
                if stdout.write_all(&chunk[..take]).is_err() {
                    break;
                }
                written += take;
            }
            let _ = stdout.flush();
            drop(stdout);
            sleep_forever();
        }
        "stderr-flood" => {
            let total = arg(1)
                .and_then(|text| text.parse::<usize>().ok())
                .unwrap_or(1_000_000);
            let line = format!("{}\n", "f".repeat(99));
            let mut stderr = std::io::stderr().lock();
            let mut written = 0usize;
            while written < total {
                if stderr.write_all(line.as_bytes()).is_err() {
                    break;
                }
                written += line.len();
            }
            drop(stderr);
            out("{\"jsonrpc\":\"2.0\",\"method\":\"flood.done\",\"params\":{}}");
            echo();
        }
        "garbage" => {
            out("das ist ein Debug-print");
            out("{\"jsonrpc\":\"2.0\",\"method\":\"davor\",\"params\":{}}");
            {
                let mut stdout = std::io::stdout().lock();
                let _ = stdout.write_all(&[0xFF, 0xFE, 0xFD, b'\n']);
                let _ = stdout.flush();
            }
            out("noch mehr Text");
            out("{\"jsonrpc\":\"2.0\",\"method\":\"danach\",\"params\":{}}");
            echo();
        }
        "info" => {
            let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
            let cwd = std::env::current_dir()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default();
            let info = serde_json::json!({
                "jsonrpc": "2.0",
                "method": "info",
                "params": { "args": args.get(1..).unwrap_or(&[]), "cwd": cwd, "env": env }
            });
            out(&info.to_string());
            echo();
        }
        "beat" => match arg(1) {
            Some(path) => beat(Path::new(&path)),
            None => std::process::exit(64),
        },
        "tree" => {
            let Some(dir) = arg(1).map(PathBuf::from) else {
                std::process::exit(64);
            };
            let _ = std::fs::create_dir_all(&dir);
            // Kind erbt stdout/stderr (hält die Pipes offen, solange es lebt).
            let spawned = Command::new(exe())
                .arg("tree-child")
                .arg(&dir)
                .stdin(Stdio::null())
                .spawn();
            if spawned.is_err() {
                std::process::exit(65);
            }
            wait_for(&dir.join("child.beat"), 10);
            wait_for(&dir.join("grand.beat"), 10);
            out("{\"jsonrpc\":\"2.0\",\"method\":\"ready\",\"params\":{}}");
            if arg(2).as_deref() == Some("exit") {
                // Gleich beenden: Kind und Enkel bleiben als Waisen zurück.
                std::process::exit(0);
            }
            beat(&dir.join("main.beat"));
        }
        "tree-child" => {
            let Some(dir) = arg(1).map(PathBuf::from) else {
                std::process::exit(64);
            };
            let grand = dir.join("grand.beat");
            let _ = Command::new(exe())
                .arg("beat")
                .arg(&grand)
                .stdin(Stdio::null())
                .spawn();
            beat(&dir.join("child.beat"));
        }
        other => {
            eprintln!("unbekannte Betriebsart: {other}");
            std::process::exit(64);
        }
    }
}

// ---------------------------------------------------------------- regelkonformes Add-on (AD-4)

fn send(value: &serde_json::Value) {
    if !out(&value.to_string()) {
        std::process::exit(2);
    }
}

fn respond(id: &serde_json::Value, result: serde_json::Value) {
    send(&serde_json::json!({"jsonrpc": "2.0", "id": id, "result": result}));
}

/// `rpc <verhalten> [arg]`: spricht JSON-RPC wie ein echtes Add-on (Supervisor-Tests).
/// Verhalten: `ok` (Vorgabe), `crash-on-init`, `crash-later <ms>`, `hang-init`, `exit-0`,
/// `ignore-shutdown`, `flood`, `old-api`, `tree <ordner>` (wie `ok`, startet Kind + Enkel).
/// Befehle (`command.execute`): `info` (fragt `app.info`), `ping` (fragt `ping`), `windows`
/// (`window.list`), `doc` (`document.get`), `log` (`$/log`), `echo`, `events` (bisher erhaltene
/// Ereignisse), `hang` (antwortet nie; `$/cancelRequest` → Fehler -32800), `block` (liest danach
/// stdin nicht mehr), `call` (Argumente `{method, params, cancelAfterMs?}`: beliebige Host-Methode
/// aufrufen, optional danach `$/cancelRequest` senden; Ergebnis `{method, result, error}`),
/// `eventData` (erhaltene Ereignisse samt Daten).
fn rpc(args: &[String]) -> ! {
    use serde_json::{json, Value};
    let behavior = args.get(1).cloned().unwrap_or_else(|| "ok".to_string());
    let arg = args.get(2).cloned();
    if behavior == "tree" {
        if let Some(dir) = arg.clone().map(PathBuf::from) {
            let _ = std::fs::create_dir_all(&dir);
            let _ = Command::new(exe())
                .arg("tree-child")
                .arg(&dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    }
    let mut events: Vec<String> = Vec::new();
    let mut event_data: Vec<Value> = Vec::new();
    // Befehle, die auf die Antwort des Hosts warten: Host-Anfrage-ID → (Befehls-ID, Host-Methode)
    let mut waiting: std::collections::HashMap<String, (Value, String)> =
        std::collections::HashMap::new();
    let mut hanging: Vec<Value> = Vec::new();
    let mut host_id = 0u64;
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let id = message.get("id").cloned();
        match (method, id) {
            ("initialize", Some(id)) => match behavior.as_str() {
                "crash-on-init" => std::process::exit(3),
                "hang-init" => {}
                "old-api" => respond(&id, json!({"apiVersion": "9.0"})),
                _ => respond(&id, json!({"apiVersion": "1.0", "commands": []})),
            },
            ("initialized", None) => match behavior.as_str() {
                "exit-0" => std::process::exit(0),
                "crash-later" => {
                    let ms = arg
                        .as_deref()
                        .and_then(|text| text.parse::<u64>().ok())
                        .unwrap_or(200);
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(ms));
                        eprintln!("Absturz wie bestellt");
                        std::process::exit(7);
                    });
                }
                "flood" => loop {
                    send(
                        &json!({"jsonrpc": "2.0", "method": "$/log", "params": {"level": "debug", "message": "flut"}}),
                    );
                },
                _ => {}
            },
            ("shutdown", Some(id)) => {
                if behavior != "ignore-shutdown" {
                    respond(&id, Value::Null);
                }
            }
            ("exit", None) => {
                if behavior != "ignore-shutdown" {
                    std::process::exit(0);
                }
            }
            ("$/cancelRequest", None) => {
                let target = message
                    .pointer("/params/id")
                    .cloned()
                    .unwrap_or(Value::Null);
                if let Some(pos) = hanging.iter().position(|id| *id == target) {
                    let id = hanging.remove(pos);
                    send(
                        &json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32800, "message": "abgebrochen"}}),
                    );
                }
            }
            ("command.execute", Some(id)) => {
                let command = message
                    .pointer("/params/command")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let host_method = match command.as_str() {
                    "info" => Some("app.info"),
                    "ping" => Some("ping"),
                    "windows" => Some("window.list"),
                    "doc" => Some("document.get"),
                    _ => None,
                };
                if let Some(host_method) = host_method {
                    host_id += 1;
                    let host_request = format!("h{host_id}");
                    send(
                        &json!({"jsonrpc": "2.0", "id": host_request, "method": host_method, "params": {}}),
                    );
                    waiting.insert(host_request, (id, host_method.to_string()));
                    continue;
                }
                if command == "call" {
                    let args = message
                        .pointer("/params/args")
                        .cloned()
                        .unwrap_or(Value::Null);
                    let host_method = args
                        .get("method")
                        .and_then(Value::as_str)
                        .unwrap_or("ping")
                        .to_string();
                    let params = args.get("params").cloned().unwrap_or_else(|| json!({}));
                    host_id += 1;
                    let host_request = format!("h{host_id}");
                    send(
                        &json!({"jsonrpc": "2.0", "id": host_request, "method": host_method, "params": params}),
                    );
                    if let Some(ms) = args.get("cancelAfterMs").and_then(Value::as_u64) {
                        let target = host_request.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(ms));
                            send(
                                &json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": target}}),
                            );
                        });
                    }
                    waiting.insert(host_request, (id, host_method));
                    continue;
                }
                match command.as_str() {
                    "log" => {
                        send(
                            &json!({"jsonrpc": "2.0", "method": "$/log", "params": {"level": "warn", "message": "Hallo Protokoll"}}),
                        );
                        respond(&id, json!({}));
                    }
                    "events" => respond(&id, json!({ "events": events })),
                    "eventData" => respond(&id, json!({ "events": event_data })),
                    "hang" => hanging.push(id),
                    "block" => {
                        respond(&id, json!({}));
                        sleep_forever();
                    }
                    _ => respond(
                        &id,
                        json!({ "command": command, "params": message.get("params") }),
                    ),
                }
            }
            (name, None) if name.starts_with("event.") => {
                let event = name.trim_start_matches("event.").to_string();
                event_data.push(json!({ "event": event, "params": message.get("params") }));
                events.push(event);
            }
            ("", Some(answer_id)) => {
                // Antwort des Hosts auf eine Anfrage des Add-ons
                let key = answer_id.as_str().unwrap_or_default().to_string();
                if let Some((command_id, host_method)) = waiting.remove(&key) {
                    respond(
                        &command_id,
                        json!({
                            "method": host_method,
                            "result": message.get("result"),
                            "error": message.get("error"),
                        }),
                    );
                }
            }
            _ => {}
        }
    }
    if behavior == "ignore-shutdown" {
        sleep_forever();
    }
    std::process::exit(0);
}
