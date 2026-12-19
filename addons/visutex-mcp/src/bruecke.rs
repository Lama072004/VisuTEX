//! Betriebsart **Brücke** (Plan B.1, B.3.3): vom MCP-Client gestartet, ist der MCP-Server über
//! stdio und reicht Werkzeugaufrufe über den lokalen Endpunkt an den Dienst weiter.
//!
//! - `initialize`, `ping` und `tools/list` beantwortet die Brücke selbst (die Werkzeugliste ist
//!   fest im Programm), damit der Client auch ohne laufendes VisuTeX startet.
//! - Nach `initialize` und bei jedem Werkzeugaufruf ohne Verbindung wird verbunden (kein
//!   Dauerwiederholen im Hintergrund). Ohne Dienst → `isError` mit verständlichem Text.
//! - Die Brücke sendet nichts an den Endpunkt, bevor er sich mit dem Schlüssel ausgewiesen hat
//!   ([`crate::schluessel`]).

use crate::endpunkt::{self, Trenner, VerbindFehler};
use crate::innen::{AnBruecke, AnDienst, MAX_ZEILE};
use crate::mcp::{werkzeug_ergebnis, Ausgang, Sitzung};
use crate::schluessel::{self, Rolle, Verbindungsdaten};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use visutex_addon::frame::{write_line, Line, LineReader, MAX_LINE_BYTES};

/// Gesamtfrist für Verbinden + Handschlag (aus Sicht der Hauptschleife).
const VERBINDEN_FRIST: Duration = Duration::from_secs(5);
/// Teilfristen darin (Review R10 N20): Warten auf eine freie Instanz, dann der Handschlag. Beide
/// zusammen liegen unter [`VERBINDEN_FRIST`], damit kein „Phantom“ nach Fristablauf weiterläuft.
const ENDPUNKT_FRIST: Duration = Duration::from_secs(2);
const HANDSCHLAG_FRIST: Duration = Duration::from_secs(2);
/// So lange wird nach „Abgelehnt“/„Getrennt“ nicht neu verbunden (kein Dialog-Sperrfeuer).
const SPERRE: Duration = Duration::from_secs(30);

/// Text, wenn kein Dienst erreichbar ist (Plan B.3.3).
pub const NICHT_ERREICHBAR: &str = "VisuTeX läuft nicht oder das Add-on „MCP-Dienst“ ist nicht aktiviert. Bitte VisuTeX starten und das Add-on in der Add-on-Verwaltung einschalten. / VisuTeX is not running or the add-on “MCP-Dienst” is not enabled. Please start VisuTeX and enable the add-on in the add-on manager.";

enum Ereignis {
    Client(Option<String>),
    Dienst {
        generation: u64,
        nachricht: Option<AnBruecke>,
    },
}

struct Verbunden {
    generation: u64,
    schreiben: Box<dyn Write + Send>,
    trenner: Trenner,
}

/// Gescheiterter Verbindungsversuch: Code + Text für das Modell.
#[derive(Debug, Clone, PartialEq)]
pub struct NichtVerbunden {
    pub code: &'static str,
    pub text: String,
}

fn nicht_laeuft() -> NichtVerbunden {
    NichtVerbunden {
        code: "VisuTeXNotRunning",
        text: NICHT_ERREICHBAR.into(),
    }
}

type Aufgebaut = (
    Box<dyn Write + Send>,
    Trenner,
    LineReader<Box<dyn Read + Send>>,
);

/// Verbinden und gegenseitiger Handschlag (blockierend).
pub fn verbinden(
    daten: &Path,
    client_name: &str,
    client_version: &str,
) -> Result<Aufgebaut, NichtVerbunden> {
    let verbindungsdaten = match Verbindungsdaten::laden(daten) {
        Ok(Some(daten)) => daten,
        Ok(None) => return Err(nicht_laeuft()),
        Err(error) => {
            return Err(NichtVerbunden {
                code: "VisuTeXNotRunning",
                text: format!("{NICHT_ERREICHBAR} ({error})"),
            })
        }
    };
    let verbindung = match endpunkt::verbinden(&verbindungsdaten.endpunkt, ENDPUNKT_FRIST) {
        Ok(verbindung) => verbindung,
        Err(VerbindFehler::NichtDa) => return Err(nicht_laeuft()),
        Err(VerbindFehler::Fremd(text)) => {
            return Err(NichtVerbunden {
                code: "SecurityCheckFailed",
                text: format!("Sicherheitsprüfung des lokalen Endpunkts fehlgeschlagen – es wurde nichts gesendet: {text} / Security check of the local endpoint failed; nothing was sent."),
            })
        }
        Err(VerbindFehler::Io(error)) => {
            return Err(NichtVerbunden {
                code: "VisuTeXNotRunning",
                text: format!("{NICHT_ERREICHBAR} ({error})"),
            })
        }
    };
    let mut schreiben = verbindung.schreiben;
    let trenner = verbindung.trenner;
    let mut leser = LineReader::new(verbindung.lesen, MAX_ZEILE);
    // Wächter: hängt der Handschlag, wird getrennt (Lesen endet dann sofort).
    let fertig = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let fertig = std::sync::Arc::clone(&fertig);
        let trenner = trenner.clone();
        let _ = std::thread::Builder::new()
            .name("mcp-handschlag-frist".into())
            .spawn(move || {
                std::thread::sleep(HANDSCHLAG_FRIST);
                if !fertig.load(std::sync::atomic::Ordering::SeqCst) {
                    trenner.trennen();
                }
            });
    }
    let ergebnis = handschlag(
        &mut schreiben,
        &trenner,
        &mut leser,
        &verbindungsdaten.schluessel,
        client_name,
        client_version,
    );
    fertig.store(true, std::sync::atomic::Ordering::SeqCst);
    ergebnis.map(|()| (schreiben, trenner, leser))
}

fn handschlag(
    schreiben: &mut Box<dyn Write + Send>,
    trenner: &Trenner,
    leser: &mut LineReader<Box<dyn Read + Send>>,
    schluessel: &[u8],
    client_name: &str,
    client_version: &str,
) -> Result<(), NichtVerbunden> {
    let scheitern = |trenner: &Trenner, code: &'static str, text: String| {
        trenner.trennen();
        NichtVerbunden { code, text }
    };
    let nonce_bruecke = schluessel::nonce().map_err(|error| NichtVerbunden {
        code: "InternalError",
        text: error.to_string(),
    })?;
    // Nur der Zufallswert – Client-Angaben erst, wenn der Dienst sich ausgewiesen hat.
    let hallo = AnDienst::Hallo {
        nonce: nonce_bruecke.clone(),
    };
    if write_line(&mut *schreiben, &hallo.als_json()).is_err() {
        return Err(scheitern(
            trenner,
            "VisuTeXNotRunning",
            NICHT_ERREICHBAR.into(),
        ));
    }
    let antwort = naechste(leser);
    let (nonce_dienst, beweis) = match antwort {
        Some(AnBruecke::Hallo { nonce, beweis }) => (nonce, beweis),
        Some(AnBruecke::Fehler { text, .. }) => {
            return Err(scheitern(trenner, "Refused", crate::einzeilig(&text, 300)))
        }
        _ => {
            return Err(scheitern(
                trenner,
                "SecurityCheckFailed",
                "Der lokale Endpunkt antwortet nicht wie der MCP-Dienst – es wurde nichts gesendet. / The local endpoint did not answer like the MCP service.".into(),
            ))
        }
    };
    if !schluessel::nonce_gueltig(&nonce_dienst)
        || !schluessel::beweis_pruefen(
            schluessel,
            Rolle::Dienst,
            &nonce_bruecke,
            &nonce_dienst,
            &beweis,
        )
    {
        return Err(scheitern(
            trenner,
            "SecurityCheckFailed",
            "Der lokale Endpunkt konnte sich nicht mit dem Schlüssel ausweisen – es wurde nichts gesendet. Läuft VisuTeX neu, die Verbindung bitte erneut versuchen. / The local endpoint failed the key check; nothing was sent.".into(),
        ));
    }
    let eigener = schluessel::beweis(schluessel, Rolle::Bruecke, &nonce_bruecke, &nonce_dienst);
    let beweis = AnDienst::Beweis {
        beweis: eigener,
        client_name: crate::einzeilig(client_name, 60),
        client_version: crate::einzeilig(client_version, 30),
    };
    if write_line(&mut *schreiben, &beweis.als_json()).is_err() {
        return Err(scheitern(
            trenner,
            "VisuTeXNotRunning",
            NICHT_ERREICHBAR.into(),
        ));
    }
    match naechste(leser) {
        Some(AnBruecke::Bereit { .. }) => Ok(()),
        Some(AnBruecke::Fehler { text, .. }) => {
            Err(scheitern(trenner, "Refused", crate::einzeilig(&text, 300)))
        }
        _ => Err(scheitern(
            trenner,
            "VisuTeXNotRunning",
            NICHT_ERREICHBAR.into(),
        )),
    }
}

fn naechste(leser: &mut LineReader<Box<dyn Read + Send>>) -> Option<AnBruecke> {
    loop {
        match leser.next_line() {
            Ok(Some(Line::Text(zeile))) if zeile.trim().is_empty() => continue,
            Ok(Some(Line::Text(zeile))) => return AnBruecke::aus_zeile(&zeile),
            // Zu lange Antwort (Review R10 N9): nicht stillschweigend übergehen, sonst wartet der
            // Aufruf ewig – als Fehler melden, die Verbindung wird dann beendet.
            Ok(Some(Line::TooLong)) => {
                return Some(AnBruecke::Fehler {
                    code: "ZuGross".into(),
                    text: "Die Antwort von VisuTeX war größer als 32 MB – bitte in kleineren Teilen lesen. / The answer exceeded 32 MB; read in smaller parts.".into(),
                })
            }
            Ok(Some(Line::InvalidUtf8)) => continue,
            Ok(None) | Err(_) => return None,
        }
    }
}

/// Die Brücke über beliebige Ströme (stdio im Betrieb, Puffer im Test).
pub struct Bruecke {
    daten: Option<PathBuf>,
    sitzung: Sitzung,
    ausgabe: Box<dyn Write + Send>,
    sender: Sender<Ereignis>,
    verbunden: Option<Verbunden>,
    generation: u64,
    naechste_id: u64,
    /// innere ID → Schlüssel der MCP-Anfrage
    offen: HashMap<u64, String>,
    /// Bis wann keine neue Verbindung, mit Fehlercode und Text (nach Ablehnen/Trennen).
    gesperrt: Option<(Instant, &'static str, String)>,
    letzter_fehler: Option<String>,
}

impl Bruecke {
    fn antworten(&mut self, nachricht: &Value) -> io::Result<()> {
        write_line(&mut *self.ausgabe, nachricht)
    }

    fn werkzeugfehler(&mut self, schluessel: &str, code: &str, text: &str) -> io::Result<()> {
        let result = werkzeug_ergebnis(
            format!("Fehler ({code}): {text}"),
            Some(json!({ "error": { "code": code } })),
            true,
        );
        if let Some(antwort) = self.sitzung.ergebnis(schluessel, result) {
            self.antworten(&antwort)?;
        }
        Ok(())
    }

    fn verbinden(&mut self) -> Result<(), NichtVerbunden> {
        if self.verbunden.is_some() {
            return Ok(());
        }
        let Some(daten) = self.daten.clone() else {
            return Err(nicht_laeuft());
        };
        let (name, version) = {
            let (name, version) = self.sitzung.client();
            (name.to_string(), version.to_string())
        };
        let (sender, empfaenger) = mpsc::channel();
        let gestartet = std::thread::Builder::new()
            .name("mcp-verbinden".into())
            .spawn(move || {
                // Hat die Hauptschleife schon aufgegeben, die Verbindung gleich wieder schließen.
                if let Err(mpsc::SendError(Ok((_, trenner, _)))) =
                    sender.send(verbinden(&daten, &name, &version))
                {
                    trenner.trennen();
                }
            });
        if gestartet.is_err() {
            return Err(nicht_laeuft());
        }
        let (schreiben, trenner, mut leser) = match empfaenger.recv_timeout(VERBINDEN_FRIST) {
            Ok(ergebnis) => ergebnis?,
            Err(_) => return Err(NichtVerbunden {
                code: "Timeout",
                text:
                    "VisuTeX hat nicht rechtzeitig geantwortet. / VisuTeX did not answer in time."
                        .into(),
            }),
        };
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        let sender = self.sender.clone();
        let gestartet = std::thread::Builder::new()
            .name("mcp-dienst-lesen".into())
            .spawn(move || loop {
                let nachricht = naechste(&mut leser);
                let ende = nachricht.is_none();
                if sender
                    .send(Ereignis::Dienst {
                        generation,
                        nachricht,
                    })
                    .is_err()
                    || ende
                {
                    return;
                }
            });
        if gestartet.is_err() {
            trenner.trennen();
            return Err(nicht_laeuft());
        }
        self.letzter_fehler = None;
        self.verbunden = Some(Verbunden {
            generation,
            schreiben,
            trenner,
        });
        Ok(())
    }

    fn an_dienst(&mut self, nachricht: &AnDienst) -> bool {
        let Some(verbunden) = self.verbunden.as_mut() else {
            return false;
        };
        if write_line(&mut *verbunden.schreiben, &nachricht.als_json()).is_ok() {
            return true;
        }
        verbunden.trenner.trennen();
        false
    }

    fn gesperrt(&mut self) -> Option<(&'static str, String)> {
        match &self.gesperrt {
            Some((bis, code, text)) if Instant::now() < *bis => Some((code, text.clone())),
            Some(_) => {
                self.gesperrt = None;
                None
            }
            None => None,
        }
    }

    fn ausgang(&mut self, ausgang: Ausgang) -> io::Result<()> {
        match ausgang {
            Ausgang::Senden(nachricht) => self.antworten(&nachricht),
            Ausgang::Verbinden => {
                if self.gesperrt().is_none() {
                    let _ = self.verbinden();
                }
                Ok(())
            }
            Ausgang::Aufruf {
                schluessel,
                name,
                arguments,
            } => {
                if let Some((code, text)) = self.gesperrt() {
                    return self.werkzeugfehler(&schluessel, code, &text);
                }
                if let Err(fehler) = self.verbinden() {
                    return self.werkzeugfehler(&schluessel, fehler.code, &fehler.text);
                }
                self.naechste_id = self.naechste_id.saturating_add(1);
                let id = self.naechste_id;
                let aufruf = AnDienst::Aufruf {
                    id,
                    tool: name,
                    arguments,
                };
                if serde_json::to_string(&aufruf.als_json()).map_or(0, |text| text.len())
                    >= MAX_ZEILE
                {
                    return self.werkzeugfehler(
                        &schluessel,
                        "TooLarge",
                        "Die Argumente sind zu groß (über 32 MB) – bitte in kleineren Teilen arbeiten. / Arguments too large.",
                    );
                }
                self.offen.insert(id, schluessel.clone());
                let gesendet = self.an_dienst(&aufruf);
                if !gesendet {
                    self.offen.remove(&id);
                    return self.werkzeugfehler(
                        &schluessel,
                        "Disconnected",
                        "Die Verbindung zu VisuTeX ist abgebrochen – bitte erneut versuchen. / The connection to VisuTeX was lost; please retry.",
                    );
                }
                Ok(())
            }
            Ausgang::Abbruch { schluessel } => {
                let id = self
                    .offen
                    .iter()
                    .find(|(_, offen)| **offen == schluessel)
                    .map(|(id, _)| *id);
                if let Some(id) = id {
                    self.offen.remove(&id);
                    let _ = self.an_dienst(&AnDienst::Abbruch(id));
                }
                // Laufenden Eintrag der MCP-Sitzung auflösen (abgebrochen → keine Antwort).
                let _ = self.sitzung.ergebnis(&schluessel, json!({}));
                Ok(())
            }
        }
    }

    fn dienst(&mut self, generation: u64, nachricht: Option<AnBruecke>) -> io::Result<()> {
        if self.verbunden.as_ref().map(|v| v.generation) != Some(generation) {
            return Ok(());
        }
        match nachricht {
            Some(AnBruecke::Ergebnis { id, result }) => {
                if let Some(schluessel) = self.offen.remove(&id) {
                    if let Some(antwort) = self.sitzung.ergebnis(&schluessel, result) {
                        self.antworten(&antwort)?;
                    }
                }
            }
            Some(AnBruecke::Zugriff(zugriff)) if zugriff == "denied" => {
                let text = "Der Nutzer hat den Zugriff in VisuTeX abgelehnt. / The user denied access in VisuTeX.".to_string();
                self.gesperrt = Some((Instant::now() + SPERRE, "Denied", text));
            }
            Some(AnBruecke::Fehler { code, text }) => {
                let text = crate::einzeilig(&text, 300);
                let endet = match code.as_str() {
                    "Abgelehnt" => {
                        self.gesperrt = Some((Instant::now() + SPERRE, "Denied", text.clone()));
                        true
                    }
                    "Getrennt" => {
                        self.gesperrt =
                            Some((Instant::now() + SPERRE, "DisconnectedByUser", text.clone()));
                        true
                    }
                    "ZuGross" => true,
                    _ => false,
                };
                self.letzter_fehler = Some(text);
                if endet {
                    // Selbst schließen, statt auf das Trennen des Dienstes zu warten (N1).
                    self.verbindung_beenden()?;
                }
            }
            Some(_) => {}
            None => self.verbindung_beenden()?,
        }
        Ok(())
    }

    /// Verbindung schließen und offene Aufrufe mit dem letzten Grund beantworten.
    fn verbindung_beenden(&mut self) -> io::Result<()> {
        if let Some(verbunden) = self.verbunden.take() {
            verbunden.trenner.trennen();
        }
        let grund = self.letzter_fehler.take().unwrap_or_else(|| {
            "Die Verbindung zu VisuTeX wurde beendet. / The connection to VisuTeX was closed."
                .into()
        });
        let offen: Vec<String> = self.offen.drain().map(|(_, s)| s).collect();
        for schluessel in offen {
            self.werkzeugfehler(&schluessel, "Disconnected", &grund)?;
        }
        Ok(())
    }
}

/// Hauptschleife der Brücke; endet, wenn der Client stdin schließt.
pub fn laufen(
    eingabe: impl Read + Send + 'static,
    ausgabe: Box<dyn Write + Send>,
    daten: Option<PathBuf>,
) -> io::Result<()> {
    let (sender, empfaenger): (Sender<Ereignis>, Receiver<Ereignis>) = mpsc::channel();
    {
        let sender = sender.clone();
        std::thread::Builder::new()
            .name("mcp-client-lesen".into())
            .spawn(move || {
                let mut leser = LineReader::new(eingabe, MAX_LINE_BYTES);
                loop {
                    match leser.next_line() {
                        Ok(Some(Line::Text(zeile))) => {
                            if sender.send(Ereignis::Client(Some(zeile))).is_err() {
                                return;
                            }
                        }
                        Ok(Some(Line::TooLong)) => {
                            eprintln!("Zu lange Zeile vom Client verworfen.")
                        }
                        Ok(Some(Line::InvalidUtf8)) => {
                            eprintln!("Zeile ohne gültiges UTF-8 verworfen.")
                        }
                        Ok(None) | Err(_) => {
                            let _ = sender.send(Ereignis::Client(None));
                            return;
                        }
                    }
                }
            })?;
    }
    let mut bruecke = Bruecke {
        daten,
        sitzung: Sitzung::new(),
        ausgabe,
        sender,
        verbunden: None,
        generation: 0,
        naechste_id: 0,
        offen: HashMap::new(),
        gesperrt: None,
        letzter_fehler: None,
    };
    let ergebnis = loop {
        let Ok(ereignis) = empfaenger.recv() else {
            break Ok(());
        };
        let schritt = match ereignis {
            Ereignis::Client(None) => break Ok(()),
            Ereignis::Client(Some(zeile)) => {
                if zeile.trim().is_empty() {
                    continue;
                }
                let mut ergebnis = Ok(());
                for ausgang in bruecke.sitzung.verarbeiten(&zeile) {
                    ergebnis = bruecke.ausgang(ausgang);
                    if ergebnis.is_err() {
                        break;
                    }
                }
                ergebnis
            }
            Ereignis::Dienst {
                generation,
                nachricht,
            } => bruecke.dienst(generation, nachricht),
        };
        if let Err(error) = schritt {
            // stdout geschlossen → der Client ist weg
            break Err(error);
        }
    };
    if let Some(verbunden) = bruecke.verbunden.take() {
        verbunden.trenner.trennen();
    }
    ergebnis
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Puffer(Arc<Mutex<Vec<u8>>>);
    impl Write for Puffer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn ohne_dienst_antwortet_die_bruecke_selbst() {
        let leer = std::env::temp_dir().join(format!("vtx-mcp-leer-{}", std::process::id()));
        let eingabe = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"Test","version":"1"}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"visutex_list_windows","arguments":{}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":4,"method":"ping"}"#,
            "\n"
        );
        let ausgabe = Puffer::default();
        laufen(
            io::Cursor::new(eingabe.as_bytes().to_vec()),
            Box::new(ausgabe.clone()),
            Some(leer),
        )
        .unwrap();
        let text = String::from_utf8(ausgabe.0.lock().unwrap().clone()).unwrap();
        let zeilen: Vec<Value> = text
            .lines()
            .map(|zeile| serde_json::from_str(zeile).unwrap())
            .collect();
        assert_eq!(zeilen.len(), 4, "{text}");
        assert_eq!(zeilen[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(zeilen[1]["result"]["tools"].as_array().unwrap().len(), 16);
        assert_eq!(zeilen[2]["id"], 3);
        assert_eq!(zeilen[2]["result"]["isError"], true);
        assert!(zeilen[2]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("VisuTeX läuft nicht"));
        assert_eq!(
            zeilen[2]["result"]["structuredContent"]["error"]["code"],
            "VisuTeXNotRunning"
        );
        assert_eq!(zeilen[3]["result"], json!({}));
    }
}
