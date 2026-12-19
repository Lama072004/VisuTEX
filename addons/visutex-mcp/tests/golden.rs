//! Golden-Tests des MCP-Servers (Plan D.1 „MCP-Add-on“): `initialize` je Protokollversion,
//! `tools/list` gegen eingecheckte Schemata, `ping`, `tools/call` (Erfolg, Host-Fehler, nicht
//! freigegeben, nur lesen, VisuTeX fehlt). Die erwarteten Antworten liegen in `tests/golden/`.
//!
//! Neu schreiben (nach einer gewollten Änderung, danach Unterschiede prüfen!):
//! `VISUTEX_GOLDEN=neu cargo test --test golden`

use serde_json::{json, Value};
use std::path::PathBuf;
use visutex_addon::rpc::{codes, RpcError};
use visutex_mcp::ausfuehren::{ausfuehren, Einstellungen, HostApi, Zugriff};
use visutex_mcp::mcp::{Ausgang, Protokollversion, Sitzung};

fn golden(name: &str, wert: &Value) {
    let pfad = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(format!("{name}.json"));
    let text = format!("{}\n", serde_json::to_string_pretty(wert).unwrap());
    if std::env::var("VISUTEX_GOLDEN").as_deref() == Ok("neu") {
        std::fs::create_dir_all(pfad.parent().unwrap()).unwrap();
        std::fs::write(&pfad, &text).unwrap();
        return;
    }
    let erwartet = std::fs::read_to_string(&pfad)
        .unwrap_or_else(|_| panic!("{} fehlt (VISUTEX_GOLDEN=neu)", pfad.display()))
        .replace("\r\n", "\n");
    assert_eq!(
        text,
        erwartet,
        "Abweichung von {} – gewollt? Dann VISUTEX_GOLDEN=neu",
        pfad.display()
    );
}

fn initialisiert(version: &str) -> (Sitzung, Value) {
    let mut sitzung = Sitzung::new();
    let anfrage = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": version,
            "capabilities": {},
            "clientInfo": { "name": "Golden-Client", "version": "1.0" }
        }
    });
    let ausgaenge = sitzung.verarbeiten(&anfrage.to_string());
    let Some(Ausgang::Senden(antwort)) = ausgaenge.first().cloned() else {
        panic!("{ausgaenge:?}")
    };
    assert_eq!(ausgaenge.get(1), Some(&Ausgang::Verbinden));
    (sitzung, antwort)
}

#[test]
fn initialize_und_tools_list_je_version() {
    for version in Protokollversion::ALLE {
        let (mut sitzung, antwort) = initialisiert(version.text());
        golden(&format!("initialize_{}", version.text()), &antwort);
        let liste = sitzung.verarbeiten(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        let Some(Ausgang::Senden(liste)) = liste.first().cloned() else {
            panic!()
        };
        golden(&format!("tools_list_{}", version.text()), &liste);
    }
    // unbekannte Version → neueste
    let (_, antwort) = initialisiert("2099-01-01");
    assert_eq!(
        antwort["result"]["protocolVersion"],
        Protokollversion::ALLE[0].text()
    );
}

#[test]
fn ping_und_fehlerfaelle_des_protokolls() {
    let mut sitzung = Sitzung::new();
    let mut eine = |zeile: &str| match sitzung.verarbeiten(zeile).first().cloned() {
        Some(Ausgang::Senden(antwort)) => antwort,
        andere => panic!("{andere:?}"),
    };
    let antworten = json!({
        "ping_vor_initialize": eine(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#),
        "tools_list_vor_initialize": eine(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#),
        "kein_json": eine("{kaputt"),
        "batch": eine("[1,2]"),
    });
    let _ = sitzung.verarbeiten(
        r#"{"jsonrpc":"2.0","id":3,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    );
    let mut eine = |zeile: &str| match sitzung.verarbeiten(zeile).first().cloned() {
        Some(Ausgang::Senden(antwort)) => antwort,
        andere => panic!("{andere:?}"),
    };
    let weitere = json!({
        "unbekannte_methode": eine(r#"{"jsonrpc":"2.0","id":4,"method":"resources/list"}"#),
        "unbekanntes_werkzeug": eine(r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"shell"}}"#),
        "ping": eine(r#"{"jsonrpc":"2.0","id":6,"method":"ping"}"#),
    });
    golden(
        "protokoll_fehler",
        &json!({ "vorher": antworten, "nachher": weitere }),
    );
}

/// Host-Attrappe mit festen Antworten.
struct Host;

impl HostApi for Host {
    fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            "document.info" => Ok(json!({
                "window": "main", "revision": 5, "mode": "visual", "saved": true, "dirty": false,
                "language": "de", "documentClass": "article", "blockCount": 2, "wordCount": 4,
                "outline": [{ "block": 0, "level": 1, "title": "Einleitung" }]
            })),
            "document.editLatex" => {
                Ok(json!({ "revision": params["revision"].as_u64().unwrap() + 1, "warnings": [] }))
            }
            "project.read" => Err(RpcError::new(
                codes::PATH_NOT_ALLOWED,
                "Pfad liegt außerhalb des Projektordners.",
            )
            .with_data(json!({ "path": params["path"] }))),
            _ => Err(RpcError::new(codes::METHOD_NOT_FOUND, "unbekannt")),
        }
    }
}

fn werkzeug(version: &str, zugriff: Zugriff, name: &str, arguments: Value) -> Value {
    let (mut sitzung, _) = initialisiert(version);
    let anfrage = json!({
        "jsonrpc": "2.0", "id": 9, "method": "tools/call",
        "params": { "name": name, "arguments": arguments }
    });
    let ausgaenge = sitzung.verarbeiten(&anfrage.to_string());
    let Some(Ausgang::Aufruf {
        schluessel,
        name,
        arguments,
    }) = ausgaenge.first().cloned()
    else {
        panic!("{ausgaenge:?}")
    };
    let ergebnis = ausfuehren(&name, &arguments, zugriff, &Einstellungen::default(), &Host);
    sitzung.ergebnis(&schluessel, ergebnis.antwort).unwrap()
}

#[test]
fn tools_call_ergebnisse() {
    let faelle = json!({
        "erfolg_outline": werkzeug("2025-06-18", Zugriff::Voll, "visutex_get_document", json!({})),
        "erfolg_edit": werkzeug("2025-06-18", Zugriff::Voll, "visutex_edit_latex",
            json!({ "revision": 5, "oldText": "alt", "newText": "neu" })),
        "erfolg_alte_version_ohne_strukturiert": werkzeug("2025-03-26", Zugriff::Voll, "visutex_get_document", json!({})),
        "host_fehler_pfad": werkzeug("2025-06-18", Zugriff::NurLesen, "visutex_read_project_file", json!({ "path": "../x" })),
        "nicht_freigegeben": werkzeug("2025-06-18", Zugriff::Ausstehend, "visutex_get_document", json!({})),
        "nur_lesen": werkzeug("2025-06-18", Zugriff::NurLesen, "visutex_edit_latex",
            json!({ "revision": 5, "oldText": "alt", "newText": "neu" })),
        "argument_fehlt": werkzeug("2025-06-18", Zugriff::Voll, "visutex_edit_latex", json!({ "oldText": "alt" })),
        "projektdatei_schreiben_aus": werkzeug("2025-06-18", Zugriff::Voll, "visutex_write_project_file",
            json!({ "path": "kapitel.tex", "content": "x" })),
    });
    golden("tools_call", &faelle);
}

#[test]
fn tools_call_ohne_visutex() {
    let leer = std::env::temp_dir().join(format!("vtx-mcp-golden-leer-{}", std::process::id()));
    let eingabe = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"Golden","version":"1"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"visutex_get_document","arguments":{}}}"#,
        "\n"
    );
    #[derive(Clone, Default)]
    struct Puffer(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Puffer {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let ausgabe = Puffer::default();
    visutex_mcp::bruecke::laufen(
        std::io::Cursor::new(eingabe.as_bytes().to_vec()),
        Box::new(ausgabe.clone()),
        Some(leer),
    )
    .unwrap();
    let text = String::from_utf8(ausgabe.0.lock().unwrap().clone()).unwrap();
    let zeilen: Vec<Value> = text
        .lines()
        .map(|z| serde_json::from_str(z).unwrap())
        .collect();
    golden("tools_call_ohne_visutex", &zeilen[1]);
}
