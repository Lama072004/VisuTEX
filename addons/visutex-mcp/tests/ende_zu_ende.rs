//! Ende-zu-Ende mit echten Prozessen: `visutex-mcp dienst` gegen einen Probe-Host (dieser Test
//! spricht die Host-API über stdio wie VisuTeX) und `visutex-mcp bridge` als MCP-Server, den der
//! Test wie ein MCP-Client bedient. Eigener Endpunkt je Testlauf (`VISUTEX_MCP_ENDPUNKT`), damit
//! eine laufende VisuTeX-Instanz nicht gestört wird.

use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PROGRAMM: &str = env!("CARGO_BIN_EXE_visutex-mcp");

fn adresse(was: &str) -> String {
    if cfg!(windows) {
        format!(r"\\.\pipe\visutex-mcp-e2e-{was}-{}", std::process::id())
    } else {
        format!("/tmp/vtx-mcp-sock-{was}-{}/mcp.sock", std::process::id())
    }
}

fn datenordner(was: &str) -> PathBuf {
    let ordner = std::env::temp_dir().join(format!("vtx-mcp-e2e-{was}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ordner);
    std::fs::create_dir_all(&ordner).unwrap();
    ordner
}

/// Was der Probe-Host vom Dienst bekommen hat.
#[derive(Default)]
struct Mitschrift {
    anfragen: Vec<(String, Value)>,
    dialoge: VecDeque<Value>,
    status: Vec<String>,
    hinweise: Vec<String>,
}

/// Probe-Host: startet den Dienst, beantwortet Host-API-Anfragen aus einer Tabelle;
/// Freigabedialoge bleiben offen, bis der Test [`ProbeHost::knopf`] aufruft.
struct ProbeHost {
    kind: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    mitschrift: Arc<Mutex<Mitschrift>>,
}

fn senden(stdin: &Arc<Mutex<ChildStdin>>, wert: &Value) {
    let mut stdin = stdin.lock().unwrap();
    let _ = writeln!(stdin, "{wert}");
    let _ = stdin.flush();
}

impl ProbeHost {
    fn starten(daten: &Path, endpunkt: &str) -> Self {
        let mut kind = Command::new(PROGRAMM)
            .arg("dienst")
            .env("VISUTEX_MCP_ENDPUNKT", endpunkt)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdin = Arc::new(Mutex::new(kind.stdin.take().unwrap()));
        let stdout = kind.stdout.take().unwrap();
        let mitschrift = Arc::new(Mutex::new(Mitschrift::default()));
        {
            let stdin = Arc::clone(&stdin);
            let mitschrift = Arc::clone(&mitschrift);
            std::thread::spawn(move || {
                for zeile in BufReader::new(stdout).lines() {
                    let Ok(zeile) = zeile else { return };
                    let nachricht: Value = serde_json::from_str(&zeile).unwrap();
                    let Some(methode) = nachricht["method"].as_str() else {
                        continue; // Antworten auf unsere Anfragen (initialize, shutdown)
                    };
                    let params = nachricht["params"].clone();
                    let id = nachricht.get("id").cloned();
                    let antwort = {
                        let mut m = mitschrift.lock().unwrap();
                        m.anfragen.push((methode.to_string(), params.clone()));
                        match methode {
                            "ui.message" => {
                                m.dialoge.push_back(nachricht.clone());
                                None
                            }
                            "ui.statusItem" => {
                                m.status.push(params["text"].as_str().unwrap_or("").into());
                                Some(Ok(json!({})))
                            }
                            "ui.notify" => {
                                m.hinweise
                                    .push(params["text"].as_str().unwrap_or("").into());
                                Some(Ok(json!({})))
                            }
                            "$/cancelRequest" => {
                                let ziel = params["id"].clone();
                                m.dialoge.retain(|d| d["id"] != ziel);
                                None
                            }
                            "window.list" => Some(Ok(
                                json!([{ "window": "main", "title": "a.tex", "mode": "visual", "dirty": false, "active": true, "slidesOpen": false }]),
                            )),
                            "document.info" => Some(Ok(
                                json!({ "window": "main", "revision": 5, "mode": "visual", "blockCount": 2, "outline": [] }),
                            )),
                            "document.editLatex" => {
                                if params["revision"] == 5 {
                                    Some(Ok(json!({ "revision": 6, "warnings": [] })))
                                } else {
                                    Some(Err(
                                        json!({ "code": -32012, "message": "Revision veraltet.", "data": { "revision": 5 } }),
                                    ))
                                }
                            }
                            "project.read" => Some(Err(
                                json!({ "code": -32017, "message": "Pfad nicht erlaubt." }),
                            )),
                            _ if id.is_none() => None,
                            _ => Some(Err(json!({ "code": -32601, "message": "unbekannt" }))),
                        }
                    };
                    if let (Some(id), Some(antwort)) = (id, antwort) {
                        let wert = match antwort {
                            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                            Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
                        };
                        senden(&stdin, &wert);
                    }
                }
            });
        }
        let host = Self {
            kind,
            stdin,
            mitschrift,
        };
        host.senden(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "apiVersion": "1.0",
                "app": { "version": "0.3.0", "os": "test", "arch": "x64", "locale": "de", "theme": "light" },
                "addon": { "id": "visutex-mcp", "version": "0.1.0", "addonDir": daten, "dataDir": daten },
                "settings": { "schreiben": true },
                "windows": []
            }
        }));
        host.senden(&json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }));
        host
    }

    fn senden(&self, wert: &Value) {
        senden(&self.stdin, wert);
    }

    fn warten<T>(&self, was: &str, mut pruefen: impl FnMut(&Mitschrift) -> Option<T>) -> T {
        let ende = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(wert) = pruefen(&self.mitschrift.lock().unwrap()) {
                return wert;
            }
            assert!(Instant::now() < ende, "Zeitüberschreitung: {was}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Ältesten offenen Dialog mit Knopf `index` beantworten; liefert dessen Text.
    fn knopf(&self, index: u64) -> String {
        let dialog = self.warten("Freigabedialog", |m| m.dialoge.front().cloned());
        self.mitschrift.lock().unwrap().dialoge.pop_front();
        self.senden(
            &json!({ "jsonrpc": "2.0", "id": dialog["id"], "result": { "button": index } }),
        );
        dialog["params"]["text"].as_str().unwrap().to_string()
    }

    fn beenden(mut self) {
        self.senden(&json!({ "jsonrpc": "2.0", "id": 99, "method": "shutdown" }));
        self.senden(&json!({ "jsonrpc": "2.0", "method": "exit" }));
        let ende = Instant::now() + Duration::from_secs(5);
        while Instant::now() < ende {
            if let Ok(Some(_)) = self.kind.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.kind.kill();
        panic!("Dienst endet nicht nach shutdown/exit");
    }
}

/// MCP-Client-Seite: startet die Brücke.
struct Client {
    kind: Child,
    stdin: ChildStdin,
    antworten: Receiver<Value>,
    naechste: u64,
}

impl Client {
    fn starten(daten: &Path) -> Self {
        let mut kind = Command::new(PROGRAMM)
            .arg("bridge")
            .arg("--daten")
            .arg(daten)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdin = kind.stdin.take().unwrap();
        let stdout = kind.stdout.take().unwrap();
        let (sender, antworten) = mpsc::channel();
        std::thread::spawn(move || {
            for zeile in BufReader::new(stdout).lines() {
                let Ok(zeile) = zeile else { return };
                let _ = sender.send(serde_json::from_str(&zeile).unwrap());
            }
        });
        let mut client = Self {
            kind,
            stdin,
            antworten,
            naechste: 0,
        };
        let antwort = client.anfrage(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "E2E-Client", "version": "1" } }),
        );
        assert_eq!(antwort["result"]["protocolVersion"], "2025-06-18");
        writeln!(
            client.stdin,
            r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
        )
        .unwrap();
        client
    }

    fn anfrage(&mut self, methode: &str, params: Value) -> Value {
        self.naechste += 1;
        let id = self.naechste;
        writeln!(
            self.stdin,
            "{}",
            json!({ "jsonrpc": "2.0", "id": id, "method": methode, "params": params })
        )
        .unwrap();
        self.stdin.flush().unwrap();
        loop {
            let antwort = self
                .antworten
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_else(|_| panic!("keine Antwort auf {methode}"));
            if antwort["id"] == id {
                return antwort;
            }
        }
    }

    /// Werkzeug aufrufen; liefert `(isError, Fehlercode oder "ok", Ergebnis)`.
    fn werkzeug(&mut self, name: &str, arguments: Value) -> (bool, String, Value) {
        let antwort = self.anfrage(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        );
        let result = antwort["result"].clone();
        let fehler = result["isError"].as_bool().unwrap();
        let code = result["structuredContent"]["error"]["code"]
            .as_str()
            .unwrap_or("ok")
            .to_string();
        (fehler, code, result)
    }

    fn beenden(mut self) {
        drop(self.stdin);
        let ende = Instant::now() + Duration::from_secs(5);
        while Instant::now() < ende {
            if let Ok(Some(status)) = self.kind.try_wait() {
                assert!(status.success());
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.kind.kill();
        panic!("Brücke endet nicht, wenn der Client stdin schließt");
    }
}

fn bereit(host: &ProbeHost, daten: &Path) {
    host.warten("Statuszeile „wartet“", |m| {
        m.status.iter().any(|s| s == "MCP: wartet").then_some(())
    });
    assert!(daten.join("mcp-schluessel").exists());
}

#[test]
fn freigabe_erlauben_lesen_aendern_und_pfadgrenze() {
    let daten = datenordner("erlauben");
    let host = ProbeHost::starten(&daten, &adresse("erlauben"));
    bereit(&host, &daten);
    let mut client = Client::starten(&daten);
    let liste = client.anfrage("tools/list", json!({}));
    assert_eq!(liste["result"]["tools"].as_array().unwrap().len(), 16);

    // vor der Freigabe: nicht freigegeben, kein Host-Aufruf
    let (fehler, code, _) = client.werkzeug("visutex_get_document", json!({}));
    assert!(fehler);
    assert_eq!(code, "NotApproved");
    assert!(!host
        .mitschrift
        .lock()
        .unwrap()
        .anfragen
        .iter()
        .any(|(m, _)| m.starts_with("document.")));

    let text = host.knopf(0); // Erlauben
    assert!(
        text.contains("„E2E-Client“ (Angabe des Programms)"),
        "{text}"
    );
    let ende = Instant::now() + Duration::from_secs(5);
    let ergebnis = loop {
        let (fehler, code, ergebnis) = client.werkzeug("visutex_get_document", json!({}));
        if !fehler {
            break ergebnis;
        }
        assert_eq!(code, "NotApproved");
        assert!(Instant::now() < ende, "Freigabe kommt nicht an");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(ergebnis["structuredContent"]["revision"], 5);
    host.warten("Statuszeile „verbunden“", |m| {
        m.status
            .iter()
            .any(|s| s == "MCP: verbunden (E2E-Client)")
            .then_some(())
    });

    let (fehler, code, ergebnis) = client.werkzeug(
        "visutex_edit_latex",
        json!({ "revision": 5, "oldText": "alt", "newText": "neu" }),
    );
    assert!(!fehler, "{ergebnis}");
    assert_eq!(code, "ok");
    assert_eq!(ergebnis["structuredContent"]["revision"], 6);
    let gesendet = host.warten("document.editLatex", |m| {
        m.anfragen
            .iter()
            .find(|(methode, _)| methode == "document.editLatex")
            .map(|(_, p)| p.clone())
    });
    assert_eq!(
        gesendet,
        json!({ "revision": 5, "oldText": "alt", "newText": "neu" })
    );
    // veraltete Revision → Werkzeugfehler mit aktueller Revision
    let (fehler, code, ergebnis) = client.werkzeug(
        "visutex_edit_latex",
        json!({ "revision": 4, "oldText": "alt", "newText": "neu" }),
    );
    assert!(fehler);
    assert_eq!(code, "RevisionConflict");
    assert_eq!(
        ergebnis["structuredContent"]["error"]["data"]["revision"],
        5
    );
    // Pfadgrenze kommt vom Host durch
    let (fehler, code, _) = client.werkzeug("visutex_read_project_file", json!({ "path": "../x" }));
    assert!(fehler);
    assert_eq!(code, "PathNotAllowed");
    // Projektdateien schreiben ist standardmäßig aus – ohne Host-Aufruf
    let (_, code, _) = client.werkzeug(
        "visutex_write_project_file",
        json!({ "path": "a.tex", "content": "x" }),
    );
    assert_eq!(code, "Disabled");
    assert!(!host
        .mitschrift
        .lock()
        .unwrap()
        .anfragen
        .iter()
        .any(|(m, _)| m == "project.write"));

    // Protokoll ohne Inhalte
    let log = std::fs::read_to_string(daten.join("mcp.log")).unwrap();
    assert!(log.contains("\tvisutex_edit_latex\t"), "{log}");
    assert!(!log.contains("alt") && !log.contains("neu"), "{log}");

    // Client schließt → Freigabe endet, Statuszeile zurück auf „wartet“
    client.beenden();
    host.warten("Statuszeile nach Trennen", |m| {
        (m.status.last().map(String::as_str) == Some("MCP: wartet")).then_some(())
    });
    host.beenden();
    assert!(
        !daten.join("mcp-schluessel").exists(),
        "Schlüsseldatei bleibt liegen"
    );
    let _ = std::fs::remove_dir_all(&daten);
}

#[test]
fn nur_lesen_und_ablehnen() {
    let daten = datenordner("lesen");
    let host = ProbeHost::starten(&daten, &adresse("lesen"));
    bereit(&host, &daten);

    let mut client = Client::starten(&daten);
    // Befehl, während der Freigabedialog offen ist: Hinweis statt Blockieren (N19)
    host.warten("Freigabedialog offen", |m| m.dialoge.front().map(|_| ()));
    host.senden(&json!({
        "jsonrpc": "2.0", "id": 50, "method": "command.execute",
        "params": { "command": "verbindungen", "window": "main", "args": {} }
    }));
    host.warten("Hinweis „Dialog offen“", |m| {
        m.hinweise
            .iter()
            .any(|h| h.contains("bereits ein MCP-Dialog offen"))
            .then_some(())
    });
    assert_eq!(host.mitschrift.lock().unwrap().dialoge.len(), 1);
    host.knopf(1); // Nur lesen
    let ende = Instant::now() + Duration::from_secs(5);
    while client.werkzeug("visutex_list_windows", json!({})).0 {
        assert!(Instant::now() < ende);
        std::thread::sleep(Duration::from_millis(50));
    }
    let (fehler, code, _) = client.werkzeug(
        "visutex_edit_latex",
        json!({ "revision": 5, "oldText": "a", "newText": "b" }),
    );
    assert!(fehler);
    assert_eq!(code, "ReadOnly");
    let (_, code, _) = client.werkzeug("visutex_compile", json!({}));
    assert_eq!(code, "ReadOnly");
    assert!(!host
        .mitschrift
        .lock()
        .unwrap()
        .anfragen
        .iter()
        .any(|(m, _)| m == "document.editLatex" || m == "compile.run"));
    client.beenden();

    // Ablehnen: Verbindung endet, weitere Aufrufe werden ohne neuen Dialog abgewiesen
    let mut client = Client::starten(&daten);
    host.knopf(2);
    let ende = Instant::now() + Duration::from_secs(5);
    loop {
        let (fehler, code, _) = client.werkzeug("visutex_list_windows", json!({}));
        assert!(fehler);
        if code == "Denied" || code == "Disconnected" {
            break;
        }
        assert_eq!(code, "NotApproved");
        assert!(Instant::now() < ende);
        std::thread::sleep(Duration::from_millis(50));
    }
    let (_, code, _) = client.werkzeug("visutex_list_windows", json!({}));
    assert_eq!(code, "Denied");
    std::thread::sleep(Duration::from_millis(200));
    assert!(host.mitschrift.lock().unwrap().dialoge.is_empty());
    client.beenden();
    host.beenden();
    let _ = std::fs::remove_dir_all(&daten);
}

#[test]
fn falscher_schluessel_und_zweite_instanz() {
    let daten = datenordner("schluessel");
    let endpunkt = adresse("schluessel");
    let host = ProbeHost::starten(&daten, &endpunkt);
    bereit(&host, &daten);

    // Schlüsseldatei mit falschem Schlüssel → die Brücke lehnt den Endpunkt ab, sendet nichts
    let falsch = datenordner("schluessel-falsch");
    let mut inhalt: Value =
        serde_json::from_str(&std::fs::read_to_string(daten.join("mcp-schluessel")).unwrap())
            .unwrap();
    inhalt["schluessel"] = json!("00".repeat(32));
    std::fs::write(falsch.join("mcp-schluessel"), inhalt.to_string()).unwrap();
    let fehler = visutex_mcp::bruecke::verbinden(&falsch, "Fremd", "1")
        .err()
        .expect("darf nicht verbinden");
    assert_eq!(fehler.code, "SecurityCheckFailed");
    // Ein Client ohne gültigen Beweis wird vom Dienst getrennt
    // in einem eigenen Thread mit Frist, damit der Test nie hängt (Review R10 M1)
    let ziel = endpunkt.clone();
    let (sender, empfaenger) = mpsc::channel();
    std::thread::spawn(move || {
        let verbindung = visutex_mcp::endpunkt::verbinden(&ziel, Duration::from_secs(3)).unwrap();
        let mut schreiben = verbindung.schreiben;
        let mut lesen = BufReader::new(verbindung.lesen);
        let nonce = visutex_mcp::schluessel::nonce().unwrap();
        writeln!(schreiben, "{}", json!({ "hello": 1, "nonce": nonce })).unwrap();
        let mut erste = String::new();
        lesen.read_line(&mut erste).unwrap();
        writeln!(schreiben, "{}", json!({ "proof": "00".repeat(32) })).unwrap();
        let mut zweite = String::new();
        lesen.read_line(&mut zweite).unwrap();
        let mut rest = String::new();
        let ende = lesen.read_line(&mut rest).unwrap_or(0);
        let _ = sender.send((erste, zweite, ende));
    });
    let (erste, zweite, ende) = empfaenger
        .recv_timeout(Duration::from_secs(10))
        .expect("Handschlag mit falschem Beweis hängt");
    assert!(erste.contains("\"proof\""));
    assert!(zweite.contains("FalscherSchluessel"), "{zweite}");
    assert_eq!(ende, 0, "Verbindung bleibt offen");
    assert!(host.mitschrift.lock().unwrap().dialoge.is_empty());

    // zweite Instanz mit demselben Endpunkt: Hinweis + „nicht verfügbar“, Schlüssel bleibt
    let daten2 = datenordner("schluessel-zwei");
    let zweiter = ProbeHost::starten(&daten2, &endpunkt);
    zweiter.warten("Hinweis zweite Instanz", |m| {
        m.hinweise
            .iter()
            .any(|h| h.contains("bereits in einer anderen VisuTeX-Instanz"))
            .then_some(())
    });
    zweiter.warten("Status nicht verfügbar", |m| {
        m.status
            .iter()
            .any(|s| s == "MCP: nicht verfügbar")
            .then_some(())
    });
    assert!(!daten2.join("mcp-schluessel").exists());
    zweiter.beenden();
    host.beenden();
    for ordner in [daten, daten2, falsch] {
        let _ = std::fs::remove_dir_all(ordner);
    }
}
