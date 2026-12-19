//! Verbindung zu VisuTeX: Anfragen an die Host-API (mit Zuordnung der Antworten), Antworten auf
//! Anfragen des Hosts und die Hauptschleife [`run`].
//!
//! Regeln (Plan R1, A.3): vor `initialized` keine Host-API-Anfragen; Befehle (`command.execute`)
//! laufen je in einem eigenen Thread, Ereignisse nacheinander in einem Ereignis-Thread – beide
//! dürfen also blockierend die Host-API aufrufen. `initialize`, `shutdown` und `$/cancelRequest`
//! laufen im Lese-Thread und dürfen die Host-API **nicht** aufrufen (sie würden auf eine Antwort
//! warten, die derselbe Thread lesen müsste).

use crate::frame::{write_line, Line, LineReader, MAX_LINE_BYTES};
use crate::rpc::{self, codes, Incoming, RpcError};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

type Reply = Result<Value, RpcError>;

/// Verbindung zum Host (thread-sicher, als `Arc<Host>` weiterreichen).
pub struct Host {
    out: Mutex<Box<dyn Write + Send>>,
    pending: Mutex<HashMap<String, SyncSender<Reply>>>,
    next_id: AtomicI64,
    initialized: AtomicBool,
    closed: AtomicBool,
}

/// Eine gesendete Anfrage, deren Antwort noch aussteht.
pub struct PendingCall {
    /// ID der Anfrage (für `$/cancelRequest` aus einem anderen Thread: [`Host::cancel`]).
    pub id: i64,
    receiver: Receiver<Reply>,
    host: Arc<Host>,
}

impl PendingCall {
    /// Auf die Antwort warten; `None` = ohne Frist. Nach Ablauf der Frist wird die Anfrage beim
    /// Host abgebrochen und `Timeout` geliefert.
    pub fn wait(self, timeout: Option<Duration>) -> Reply {
        match timeout {
            None => self.receiver.recv().unwrap_or_else(|_| Err(closed_error())),
            Some(limit) => match self.receiver.recv_timeout(limit) {
                Ok(reply) => reply,
                Err(RecvTimeoutError::Timeout) => {
                    self.host.forget(self.id);
                    self.host.cancel(self.id);
                    Err(RpcError::new(
                        codes::TIMEOUT,
                        "VisuTeX hat nicht rechtzeitig geantwortet.",
                    ))
                }
                Err(RecvTimeoutError::Disconnected) => Err(closed_error()),
            },
        }
    }
}

fn closed_error() -> RpcError {
    RpcError::new(
        codes::INTERNAL_ERROR,
        "Die Verbindung zu VisuTeX ist beendet.",
    )
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Host {
    pub fn new(out: Box<dyn Write + Send>) -> Arc<Self> {
        Arc::new(Self {
            out: Mutex::new(out),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(1),
            initialized: AtomicBool::new(false),
            closed: AtomicBool::new(false),
        })
    }

    /// Ist `initialized` schon eingetroffen (Host-API-Anfragen erlaubt)?
    pub fn is_initialized(&self) -> bool {
        self.initialized.load(Ordering::SeqCst)
    }

    /// Eine Nachricht als Zeile senden.
    pub fn send(&self, message: &Value) -> io::Result<()> {
        let mut out = lock(&self.out);
        write_line(&mut **out, message)
    }

    /// Anfrage senden, ohne zu warten.
    pub fn start(self: &Arc<Self>, method: &str, params: Value) -> Result<PendingCall, RpcError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(closed_error());
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (sender, receiver) = mpsc::sync_channel(1);
        lock(&self.pending).insert(rpc::id_key(&json!(id)), sender);
        if let Err(error) = self.send(&rpc::request(&json!(id), method, params)) {
            self.forget(id);
            return Err(RpcError::new(
                codes::INTERNAL_ERROR,
                format!("Senden an VisuTeX fehlgeschlagen: {error}"),
            ));
        }
        Ok(PendingCall {
            id,
            receiver,
            host: Arc::clone(self),
        })
    }

    /// Anfrage senden und ohne Frist auf die Antwort warten (der Host antwortet immer oder die
    /// Verbindung endet; Dialoge warten auf den Nutzer).
    pub fn call(self: &Arc<Self>, method: &str, params: Value) -> Reply {
        self.start(method, params)?.wait(None)
    }

    /// Wie [`Host::call`] mit Frist.
    pub fn call_timeout(self: &Arc<Self>, method: &str, params: Value, timeout: Duration) -> Reply {
        self.start(method, params)?.wait(Some(timeout))
    }

    /// Benachrichtigung senden (keine Antwort).
    pub fn notify(&self, method: &str, params: Value) -> io::Result<()> {
        self.send(&rpc::notification(method, params))
    }

    /// Eigene Anfrage beim Host abbrechen (`$/cancelRequest`); die Antwort kommt dann als
    /// Fehler `Cancelled`.
    pub fn cancel(&self, id: i64) {
        let _ = self.notify("$/cancelRequest", json!({ "id": id }));
    }

    /// Zeile ins Add-on-Protokoll (`$/log`; Stufe `debug`, `info`, `warn`, `error`).
    pub fn log(&self, level: &str, message: &str) {
        let _ = self.notify("$/log", json!({ "level": level, "message": message }));
    }

    /// Anfrage des Hosts beantworten.
    pub fn respond(&self, id: &Value, outcome: Reply) {
        let _ = self.send(&rpc::response(id, outcome));
    }

    fn forget(&self, id: i64) {
        lock(&self.pending).remove(&rpc::id_key(&json!(id)));
    }

    fn deliver(&self, id: &Value, outcome: Reply) {
        if let Some(sender) = lock(&self.pending).remove(&rpc::id_key(id)) {
            let _ = sender.try_send(outcome);
        }
    }

    fn fail_all(&self) {
        self.closed.store(true, Ordering::SeqCst);
        let pending: Vec<SyncSender<Reply>> = lock(&self.pending).drain().map(|(_, s)| s).collect();
        for sender in pending {
            let _ = sender.try_send(Err(closed_error()));
        }
    }

    // ---------------------------------------------------------------- bequeme Aufrufe

    /// `ui.notify` (Hinweiszeile mit dem Namen des Add-ons).
    pub fn notify_user(self: &Arc<Self>, level: &str, text: &str) -> Reply {
        self.call("ui.notify", json!({ "level": level, "text": text }))
    }

    /// `ui.statusItem` (Eintrag in der Statuszeile; `command` = eigene Befehls-ID für den Klick).
    pub fn status_item(
        self: &Arc<Self>,
        id: &str,
        text: &str,
        tooltip: Option<&str>,
        level: &str,
        command: Option<&str>,
    ) -> Reply {
        let mut params = json!({ "id": id, "text": text, "level": level });
        if let Some(tooltip) = tooltip {
            crate::setzen(&mut params, "tooltip", json!(tooltip));
        }
        if let Some(command) = command {
            crate::setzen(&mut params, "command", json!(command));
        }
        self.call("ui.statusItem", params)
    }

    /// `ui.message` (nur Text, ≤ 3 Knöpfe); Ergebnis: Index des Knopfs oder `None` (geschlossen).
    pub fn message(
        self: &Arc<Self>,
        window: Option<&str>,
        title: &str,
        text: &str,
        buttons: &[&str],
        copyable: bool,
    ) -> Result<Option<u64>, RpcError> {
        let mut params =
            json!({ "title": title, "text": text, "buttons": buttons, "copyable": copyable });
        if let Some(window) = window {
            crate::setzen(&mut params, "window", json!(window));
        }
        let result = self.call("ui.message", params)?;
        Ok(result.get("button").and_then(Value::as_u64))
    }

    /// `settings.get` (alle eigenen Einstellungen).
    pub fn settings(self: &Arc<Self>) -> Reply {
        self.call("settings.get", json!({}))
    }
}

/// Verhalten eines Add-ons. Alle Methoden haben Vorgaben; nur Benötigtes überschreiben.
pub trait Addon: Send + Sync + 'static {
    /// `initialize` (im Lese-Thread, **keine** Host-API-Aufrufe). Ergebnis: mindestens
    /// `{"apiVersion": "1.0"}`.
    fn initialize(&self, _host: &Arc<Host>, _params: &Value) -> Reply {
        Ok(json!({ "apiVersion": crate::API_VERSION }))
    }

    /// Nach `initialized` (eigener Thread): ab hier ist die Host-API nutzbar.
    fn initialized(&self, _host: &Arc<Host>) {}

    /// `command.execute` (eigener Thread je Befehl); `params` = `{command, window, args}`.
    fn command(&self, _host: &Arc<Host>, params: &Value) -> Reply {
        Err(RpcError::new(
            codes::NOT_FOUND,
            format!(
                "Unbekannter Befehl „{}“.",
                params.get("command").and_then(Value::as_str).unwrap_or("")
            ),
        ))
    }

    /// Ereignis `event.<name>` (Ereignis-Thread, nacheinander).
    fn event(&self, _host: &Arc<Host>, _name: &str, _params: &Value) {}

    /// `shutdown` (im Lese-Thread, keine Host-API-Aufrufe; kurz halten, Frist 3 s).
    fn shutdown(&self, _host: &Arc<Host>) {}

    /// Der Host bricht eine seiner Anfragen an das Add-on ab (`$/cancelRequest`, im Lese-Thread).
    fn cancelled(&self, _host: &Arc<Host>, _id: &Value) {}
}

/// Hauptschleife über stdin/stdout; endet bei `exit` oder Ende von stdin.
pub fn run<A: Addon>(addon: Arc<A>) -> io::Result<()> {
    run_with(io::stdin(), Box::new(io::stdout()), addon)
}

/// Hauptschleife über beliebige Ströme (für Tests).
pub fn run_with<A: Addon>(
    input: impl Read,
    output: Box<dyn Write + Send>,
    addon: Arc<A>,
) -> io::Result<()> {
    let host = Host::new(output);
    let (event_sender, event_receiver) = mpsc::channel::<(String, Value)>();
    {
        let host = Arc::clone(&host);
        let addon = Arc::clone(&addon);
        std::thread::Builder::new()
            .name("addon-ereignisse".into())
            .spawn(move || {
                for (name, params) in event_receiver {
                    addon.event(&host, &name, &params);
                }
            })?;
    }
    let mut reader = LineReader::new(input, MAX_LINE_BYTES);
    let result = loop {
        let line = match reader.next_line() {
            Ok(Some(Line::Text(line))) => line,
            Ok(Some(_)) => continue,
            Ok(None) => break Ok(()),
            Err(error) => break Err(error),
        };
        if line.trim().is_empty() {
            continue;
        }
        match rpc::parse(&line) {
            Incoming::Response { id, outcome } => host.deliver(&id, outcome),
            Incoming::Request { id, method, params } => match method.as_str() {
                "initialize" => {
                    let outcome = addon.initialize(&host, &params);
                    host.respond(&id, outcome);
                }
                "shutdown" => {
                    addon.shutdown(&host);
                    host.respond(&id, Ok(Value::Null));
                }
                "ping" => host.respond(&id, Ok(json!({}))),
                "command.execute" => {
                    let host = Arc::clone(&host);
                    let addon = Arc::clone(&addon);
                    let spawned = std::thread::Builder::new()
                        .name("addon-befehl".into())
                        .spawn(move || {
                            let outcome = addon.command(&host, &params);
                            host.respond(&id, outcome);
                        });
                    if let Err(error) = spawned {
                        eprintln!("Befehls-Thread konnte nicht starten: {error}");
                    }
                }
                _ => host.respond(
                    &id,
                    Err(RpcError::new(
                        codes::METHOD_NOT_FOUND,
                        format!("Unbekannte Methode „{method}“."),
                    )),
                ),
            },
            Incoming::Notification { method, params } => match method.as_str() {
                "initialized" => {
                    host.initialized.store(true, Ordering::SeqCst);
                    let host = Arc::clone(&host);
                    let addon = Arc::clone(&addon);
                    let _ = std::thread::Builder::new()
                        .name("addon-start".into())
                        .spawn(move || addon.initialized(&host));
                }
                "exit" => break Ok(()),
                "$/cancelRequest" => {
                    if let Some(id) = params.get("id") {
                        addon.cancelled(&host, id);
                    }
                }
                name => {
                    if let Some(event) = name.strip_prefix("event.") {
                        let _ = event_sender.send((event.to_string(), params));
                    }
                }
            },
            Incoming::Invalid { reason, id } => {
                eprintln!("Ungültige Nachricht von VisuTeX: {reason}");
                if let Some(id) = id {
                    host.respond(&id, Err(RpcError::new(codes::INVALID_REQUEST, reason)));
                }
            }
        }
    };
    host.fail_all();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[derive(Clone, Default)]
    struct Puffer(Arc<Mutex<Vec<u8>>>);
    impl Write for Puffer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            lock(&self.0).extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Puffer {
        fn lines(&self) -> Vec<Value> {
            String::from_utf8(lock(&self.0).clone())
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        }
    }

    struct Probe;
    impl Addon for Probe {
        fn command(&self, _host: &Arc<Host>, params: &Value) -> Reply {
            Ok(json!({ "echo": params["command"] }))
        }
    }

    #[test]
    fn lebenszyklus_und_befehl() {
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"apiVersion":"1.0"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"command.execute","params":{"command":"x"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":4,"method":"gibtsnicht"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":5,"method":"shutdown"}"#,
            "\n"
        );
        let out = Puffer::default();
        run_with(
            Cursor::new(input.to_string()),
            Box::new(out.clone()),
            Arc::new(Probe),
        )
        .unwrap();
        // Befehls-Thread kurz abwarten
        for _ in 0..100 {
            if out.lines().len() >= 5 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let lines = out.lines();
        let by_id = |id: i64| {
            lines
                .iter()
                .find(|line| line["id"] == json!(id))
                .cloned()
                .unwrap()
        };
        assert_eq!(by_id(1)["result"]["apiVersion"], "1.0");
        assert_eq!(by_id(2)["result"], json!({}));
        assert_eq!(by_id(3)["result"]["echo"], "x");
        assert_eq!(by_id(4)["error"]["code"], codes::METHOD_NOT_FOUND);
        assert_eq!(by_id(5)["result"], Value::Null);
    }

    #[test]
    fn antworten_werden_zugeordnet_und_ende_beendet_wartende() {
        let out = Puffer::default();
        let host = Host::new(Box::new(out.clone()));
        let first = host.start("app.info", json!({})).unwrap();
        let second = host.start("window.list", json!({})).unwrap();
        host.deliver(&json!(second.id), Ok(json!(["b"])));
        host.deliver(&json!(first.id), Err(RpcError::new(codes::BUSY, "x")));
        assert_eq!(second.wait(None).unwrap(), json!(["b"]));
        assert_eq!(first.wait(None).unwrap_err().code, codes::BUSY);
        let third = host.start("ping", json!({})).unwrap();
        host.fail_all();
        assert_eq!(third.wait(None).unwrap_err().code, codes::INTERNAL_ERROR);
        assert!(host.start("ping", json!({})).is_err());
        let sent = out.lines();
        assert_eq!(sent[0]["method"], "app.info");
        assert_eq!(sent[1]["method"], "window.list");
    }

    #[test]
    fn frist_bricht_beim_host_ab() {
        let out = Puffer::default();
        let host = Host::new(Box::new(out.clone()));
        let call = host.start("ui.message", json!({})).unwrap();
        let id = call.id;
        let error = call.wait(Some(Duration::from_millis(20))).unwrap_err();
        assert_eq!(error.code, codes::TIMEOUT);
        let sent = out.lines();
        assert_eq!(sent[1]["method"], "$/cancelRequest");
        assert_eq!(sent[1]["params"]["id"], id);
    }
}
