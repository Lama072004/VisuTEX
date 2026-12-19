//! `visutex-mcp` – Einstieg: `dienst` (von VisuTeX gestartet) oder `bridge` (vom MCP-Client).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use visutex_mcp::{bruecke, dienst};

const HILFE: &str = "visutex-mcp – MCP-Schnittstelle für VisuTeX (Add-on)

Aufruf:
  visutex-mcp bridge [--daten <Ordner>]   MCP-Server über stdio (für den MCP-Client)
  visutex-mcp dienst                      Dienst (startet VisuTeX selbst, nicht von Hand)
  visutex-mcp --version

Einrichtung: in VisuTeX das Add-on „MCP-Dienst“ einschalten und den Befehl
„MCP einrichten …“ ausführen – er zeigt die fertige Konfiguration.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("bridge") => bruecke_starten(args.get(1..).unwrap_or_default()),
        Some("dienst") => {
            let addon = Arc::new(dienst::Dienst::new());
            let ergebnis = visutex_addon::host::run(Arc::clone(&addon));
            addon.aufraeumen();
            match ergebnis {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("Verbindung zu VisuTeX: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("--version") | Some("-V") => {
            println!("visutex-mcp {}", visutex_mcp::VERSION);
            ExitCode::SUCCESS
        }
        Some("--help") | Some("-h") | Some("hilfe") => {
            println!("{HILFE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{HILFE}");
            ExitCode::from(2)
        }
    }
}

fn bruecke_starten(rest: &[String]) -> ExitCode {
    let mut daten: Option<PathBuf> = None;
    let mut teile = rest.iter();
    while let Some(arg) = teile.next() {
        match arg.as_str() {
            "--daten" | "--data" => match teile.next() {
                Some(ordner) => daten = Some(PathBuf::from(ordner)),
                None => {
                    eprintln!("--daten braucht einen Ordner.");
                    return ExitCode::from(2);
                }
            },
            other => {
                eprintln!("Unbekanntes Argument „{other}“.\n\n{HILFE}");
                return ExitCode::from(2);
            }
        }
    }
    let daten = daten.or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|programm| dienst::daten_aus_programm(&programm))
    });
    match bruecke::laufen(std::io::stdin(), Box::new(std::io::stdout()), daten) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("MCP-Client nicht mehr erreichbar: {error}");
            ExitCode::FAILURE
        }
    }
}
