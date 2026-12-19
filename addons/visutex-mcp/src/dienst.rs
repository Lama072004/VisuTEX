//! Betriebsart **Dienst** (Plan B.1, B.6): von VisuTeX als Add-on gestartet, spricht die Host-API
//! über stdio und öffnet den lokalen Endpunkt für Brücken.
//!
//! Je Brückenverbindung: gegenseitiger Handschlag mit dem Schlüssel ([`crate::schluessel`]),
//! danach Freigabedialog im aktiven Fenster („Erlauben“ / „Nur lesen“ / „Ablehnen“). Bis zur
//! Antwort liefert jedes Werkzeug „nicht freigegeben“. Die Freigabe endet mit der Verbindung, beim
//! Deaktivieren des Add-ons und beim Beenden von VisuTeX (es gibt kein „immer erlauben“).
//! Werkzeugaufrufe laufen je in einem eigenen Thread über [`crate::ausfuehren`]; Inhalte werden
//! nie protokolliert. Das Add-on schreibt nie selbst in Projektdateien – nur in seinen
//! Daten-Ordner (Schlüsseldatei, `mcp.log`).

use crate::ausfuehren::{ausfuehren, Einstellungen, HostApi, Zugriff};
use crate::endpunkt::{self, BindFehler, Server, Trenner, Verbindung};
use crate::innen::{AnBruecke, AnDienst, MAX_ZEILE};
use crate::protokoll::{Eintrag, Protokoll};
use crate::schluessel::{self, Rolle, Verbindungsdaten};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use visutex_addon::frame::{write_line, Line, LineReader};
use visutex_addon::host::{Addon, Host};
use visutex_addon::rpc::{codes, RpcError};

/// Höchstens so viele Brücken gleichzeitig (Plan B.3.2).
pub const MAX_SITZUNGEN: usize = 4;
/// Höchstens so viele gleichzeitige Werkzeugaufrufe je Brücke.
pub const MAX_AUFRUFE: usize = 8;
/// Frist für den Handschlag einer neuen Verbindung.
const HANDSCHLAG_FRIST: Duration = Duration::from_secs(10);
/// Kennung des Statuszeilen-Eintrags.
const STATUS_ID: &str = "mcp";
/// Befehle aus dem Manifest.
pub const BEFEHL_EINRICHTEN: &str = "einrichten";
pub const BEFEHL_VERBINDUNGEN: &str = "verbindungen";
pub const BEFEHL_TRENNEN: &str = "trennen";

fn sperren<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Zustand des Endpunkts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpunktzustand {
    Startet,
    Bereit,
    /// Eine andere VisuTeX-Instanz hat den Endpunkt (Plan B.3.4).
    Belegt,
    Fehler(String),
}

/// Ein laufender Werkzeugaufruf (für Abbrechen).
#[derive(Default)]
struct Aufruf {
    host_id: Mutex<Option<i64>>,
    abgebrochen: AtomicBool,
}

/// Eine Brückenverbindung.
struct Sitzung {
    nr: u64,
    client: String,
    zugriff: Mutex<Zugriff>,
    trenner: Trenner,
    schreiber: Mutex<Box<dyn Write + Send>>,
    aufrufe: Mutex<HashMap<u64, Arc<Aufruf>>>,
    dialog: Mutex<Option<i64>>,
    beendet: AtomicBool,
}

impl Sitzung {
    fn senden(&self, nachricht: &AnBruecke) {
        let mut schreiber = sperren(&self.schreiber);
        if write_line(&mut **schreiber, &nachricht.als_json()).is_err() {
            self.trenner.trennen();
        }
    }
}

struct Konfig {
    addon_dir: PathBuf,
    data_dir: PathBuf,
    englisch: bool,
    einstellungen: Einstellungen,
}

#[derive(Default)]
struct Zustand {
    host: OnceLock<Arc<Host>>,
    konfig: Mutex<Option<Konfig>>,
    sitzungen: Mutex<Vec<Arc<Sitzung>>>,
    naechste_nr: Mutex<u64>,
    /// Immer nur ein eigener Dialog (der Host erlaubt einen je Add-on).
    dialog: Mutex<()>,
    stopper: Mutex<Option<Trenner>>,
    /// Zeitpunkt des letzten `visutex_select` (Drossel, N8).
    letzte_auswahl: Mutex<Option<Instant>>,
    verbindungsdaten: Mutex<Option<Verbindungsdaten>>,
    endpunkt: Mutex<Option<Endpunktzustand>>,
    protokoll: OnceLock<Protokoll>,
}

/// Das Add-on (Betriebsart Dienst).
#[derive(Default)]
pub struct Dienst {
    zustand: Arc<Zustand>,
}

impl Dienst {
    pub fn new() -> Self {
        Self::default()
    }

    /// Nach dem Ende der Host-Verbindung: Endpunkt schließen, Sitzungen trennen, Schlüsseldatei
    /// entfernen (falls sie noch zu diesem Dienst gehört).
    pub fn aufraeumen(&self) {
        aufraeumen(&self.zustand);
    }
}

fn aufraeumen(zustand: &Arc<Zustand>) {
    if let Some(stopper) = sperren(&zustand.stopper).take() {
        stopper.trennen();
    }
    let sitzungen: Vec<Arc<Sitzung>> = sperren(&zustand.sitzungen).drain(..).collect();
    for sitzung in sitzungen {
        sitzung.beendet.store(true, Ordering::SeqCst);
        sitzung.trenner.trennen();
    }
    let daten = sperren(&zustand.konfig)
        .as_ref()
        .map(|konfig| konfig.data_dir.clone());
    if let (Some(daten), Some(verbindung)) = (daten, sperren(&zustand.verbindungsdaten).take()) {
        verbindung.entfernen(&daten);
    }
}

impl Zustand {
    fn englisch(&self) -> bool {
        sperren(&self.konfig)
            .as_ref()
            .is_some_and(|konfig| konfig.englisch)
    }

    fn t(&self, de: &str, en: &str) -> String {
        if self.englisch() { en } else { de }.to_string()
    }

    fn einstellungen(&self) -> Einstellungen {
        sperren(&self.konfig)
            .as_ref()
            .map(|konfig| konfig.einstellungen.clone())
            .unwrap_or_default()
    }

    fn protokoll(&self) -> &Protokoll {
        self.protokoll.get_or_init(Protokoll::aus)
    }

    fn status_aktualisieren(&self) {
        let Some(host) = self.host.get() else {
            return;
        };
        let zustand = sperren(&self.endpunkt)
            .clone()
            .unwrap_or(Endpunktzustand::Startet);
        let sitzungen: Vec<(String, Zugriff)> = sperren(&self.sitzungen)
            .iter()
            .map(|sitzung| (sitzung.client.clone(), *sperren(&sitzung.zugriff)))
            .collect();
        let (text, tooltip, level) = statuszeile(&zustand, &sitzungen, self.englisch());
        let _ = host.status_item(
            STATUS_ID,
            &text,
            Some(&tooltip),
            level,
            Some(BEFEHL_VERBINDUNGEN),
        );
    }
}

/// Anzeigename eines Clients (unvertraut: nur Text, gekürzt, mit Herkunftshinweis).
pub fn client_anzeige(client: &str, englisch: bool) -> String {
    let name = crate::einzeilig(client, 60);
    match (name.is_empty(), englisch) {
        (true, false) => "unbekanntes Programm".into(),
        (true, true) => "unknown program".into(),
        (false, false) => format!("„{name}“ (Angabe des Programms)"),
        (false, true) => format!("“{name}” (as reported by the program)"),
    }
}

/// Text, Tooltip und Stufe der Statuszeile (rein, getestet).
pub fn statuszeile(
    zustand: &Endpunktzustand,
    sitzungen: &[(String, Zugriff)],
    englisch: bool,
) -> (String, String, &'static str) {
    let t = |de: &str, en: &str| if englisch { en } else { de }.to_string();
    match zustand {
        Endpunktzustand::Startet => (t("MCP: startet", "MCP: starting"), String::new(), "info"),
        Endpunktzustand::Belegt => (
            t("MCP: nicht verfügbar", "MCP: unavailable"),
            t(
                "Der MCP-Dienst läuft bereits in einer anderen VisuTeX-Instanz.",
                "The MCP service is already running in another VisuTeX instance.",
            ),
            "warning",
        ),
        Endpunktzustand::Fehler(text) => (
            t("MCP: Fehler", "MCP: error"),
            crate::einzeilig(text, 200),
            "error",
        ),
        Endpunktzustand::Bereit => match sitzungen {
            [] => (
                t("MCP: wartet", "MCP: waiting"),
                t(
                    "Kein Programm verbunden. Klick: Verbindungen anzeigen.",
                    "No program connected. Click: show connections.",
                ),
                "info",
            ),
            [(client, zugriff)] => {
                let name = crate::einzeilig(client, 18);
                let name = if name.is_empty() {
                    "?".to_string()
                } else {
                    name
                };
                let text = match zugriff {
                    Zugriff::Voll => t("MCP: verbunden", "MCP: connected"),
                    Zugriff::NurLesen => t("MCP: nur lesen", "MCP: read only"),
                    Zugriff::Ausstehend => t("MCP: Freigabe offen", "MCP: approval pending"),
                };
                (
                    crate::einzeilig(&format!("{text} ({name})"), 40),
                    format!(
                        "{} – {}",
                        client_anzeige(client, englisch),
                        t(
                            "Klick: Verbindungen anzeigen/trennen.",
                            "Click: show/disconnect connections."
                        )
                    ),
                    if *zugriff == Zugriff::Ausstehend {
                        "warning"
                    } else {
                        "info"
                    },
                )
            }
            mehrere => (
                if englisch {
                    format!("MCP: {} connections", mehrere.len())
                } else {
                    format!("MCP: {} Verbindungen", mehrere.len())
                },
                t(
                    "Klick: Verbindungen anzeigen/trennen.",
                    "Click: show/disconnect connections.",
                ),
                "info",
            ),
        },
    }
}

/// Daten-Ordner, den die Brücke aus dem Pfad ihres Programms ableitet:
/// `<App-Daten>/addons/<id>/bin/<exe>` → `<App-Daten>/addons-data/<id>`.
pub fn daten_aus_programm(programm: &Path) -> Option<PathBuf> {
    let addon = programm.parent()?.parent()?;
    let basis = addon.parent()?.parent()?;
    Some(basis.join("addons-data").join(crate::ADDON_ID))
}

/// Pfad zur Anzeige (ohne `\\?\`-Präfix unter Windows).
pub fn anzeige_pfad(pfad: &Path) -> String {
    let text = pfad.to_string_lossy().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.get(1..2) == Some(":") => rest.to_string(),
        _ => text,
    }
}

fn gleicher_ordner(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Fertige MCP-Konfiguration für den Client (Plan B.7), JSON-korrekt maskiert.
pub fn konfiguration(programm: &Path, daten: &Path) -> String {
    let mut args = vec![json!("bridge")];
    let abgeleitet = daten_aus_programm(programm);
    if !abgeleitet.is_some_and(|abgeleitet| gleicher_ordner(&abgeleitet, daten)) {
        args.push(json!("--daten"));
        args.push(json!(anzeige_pfad(daten)));
    }
    // von Hand eingerückt, damit „command“ vor „args“ steht (serde_json sortiert Schlüssel)
    let text = |wert: &Value| serde_json::to_string(wert).unwrap_or_default();
    format!(
        "{{
  \"mcpServers\": {{
    \"visutex\": {{
      \"command\": {},
      \"args\": {}
    }}
  }}
}}",
        text(&json!(anzeige_pfad(programm))),
        text(&Value::Array(args))
    )
}

/// Knopf des Freigabedialogs → Zugriff (`None` = abgelehnt oder geschlossen).
pub fn freigabe_aus_knopf(knopf: Option<u64>) -> Option<Zugriff> {
    match knopf {
        Some(0) => Some(Zugriff::Voll),
        Some(1) => Some(Zugriff::NurLesen),
        _ => None,
    }
}

impl Addon for Dienst {
    fn initialize(&self, _host: &Arc<Host>, params: &Value) -> Result<Value, RpcError> {
        let addon = params.get("addon");
        let pfad = |key: &str| {
            addon
                .and_then(|addon| addon.get(key))
                .and_then(Value::as_str)
                .map(PathBuf::from)
        };
        let Some(data_dir) = pfad("dataDir") else {
            return Err(RpcError::new(
                codes::INVALID_PARAMS,
                "„addon.dataDir“ fehlt.",
            ));
        };
        let addon_dir = pfad("addonDir").unwrap_or_else(|| data_dir.clone());
        let locale = params
            .get("app")
            .and_then(|app| app.get("locale"))
            .and_then(Value::as_str)
            .unwrap_or("de");
        let einstellungen =
            Einstellungen::aus_werten(params.get("settings").unwrap_or(&Value::Null));
        let _ = self.zustand.protokoll.set(Protokoll::new(&data_dir));
        *sperren(&self.zustand.konfig) = Some(Konfig {
            addon_dir,
            data_dir,
            englisch: !locale.starts_with("de"),
            einstellungen,
        });
        Ok(json!({ "apiVersion": visutex_addon::API_VERSION }))
    }

    fn initialized(&self, host: &Arc<Host>) {
        let _ = self.zustand.host.set(Arc::clone(host));
        starten(&self.zustand);
    }

    fn command(&self, host: &Arc<Host>, params: &Value) -> Result<Value, RpcError> {
        let fenster = params.get("window").and_then(Value::as_str);
        match params.get("command").and_then(Value::as_str).unwrap_or("") {
            BEFEHL_EINRICHTEN => einrichten(&self.zustand, host, fenster),
            BEFEHL_VERBINDUNGEN => verbindungen(&self.zustand, host, fenster),
            BEFEHL_TRENNEN => {
                let anzahl = alle_trennen(&self.zustand);
                let text = if self.zustand.englisch() {
                    format!("{anzahl} connection(s) disconnected.")
                } else {
                    format!("{anzahl} Verbindung(en) getrennt.")
                };
                let _ = host.notify_user("info", &text);
                Ok(json!({}))
            }
            other => Err(RpcError::new(
                codes::NOT_FOUND,
                format!("Unbekannter Befehl „{}“.", crate::einzeilig(other, 40)),
            )),
        }
    }

    fn event(&self, _host: &Arc<Host>, name: &str, params: &Value) {
        if name == "settingsChanged" {
            let werte = params.get("settings").unwrap_or(&Value::Null);
            if let Some(konfig) = sperren(&self.zustand.konfig).as_mut() {
                konfig.einstellungen = Einstellungen::aus_werten(werte);
            }
        }
    }

    fn shutdown(&self, _host: &Arc<Host>) {
        aufraeumen(&self.zustand);
    }
}

fn starten(zustand: &Arc<Zustand>) {
    let Some(host) = zustand.host.get().cloned() else {
        return;
    };
    let Some(daten) = sperren(&zustand.konfig)
        .as_ref()
        .map(|konfig| konfig.data_dir.clone())
    else {
        return;
    };
    let fehler = |text: String| {
        *sperren(&zustand.endpunkt) = Some(Endpunktzustand::Fehler(text.clone()));
        let meldung = if zustand.englisch() {
            format!("MCP service could not start: {text}")
        } else {
            format!("Der MCP-Dienst konnte nicht starten: {text}")
        };
        let _ = host.notify_user("error", &crate::einzeilig(&meldung, 480));
        zustand.status_aktualisieren();
    };
    let adresse = match endpunkt::standard_adresse(&daten) {
        Ok(adresse) => adresse,
        Err(error) => return fehler(error.to_string()),
    };
    let schluessel = match schluessel::zufall(schluessel::LAENGE) {
        Ok(schluessel) => schluessel,
        Err(error) => return fehler(error.to_string()),
    };
    let server = match Server::binden_mit_ausweich(&adresse) {
        Ok(server) => Arc::new(server),
        Err(BindFehler::Belegt) => {
            *sperren(&zustand.endpunkt) = Some(Endpunktzustand::Belegt);
            let _ = host.notify_user(
                "warning",
                &zustand.t(
                    "MCP-Dienst läuft bereits in einer anderen VisuTeX-Instanz.",
                    "The MCP service is already running in another VisuTeX instance.",
                ),
            );
            zustand.status_aktualisieren();
            return;
        }
        Err(BindFehler::Fremd(text)) => {
            return fehler(if zustand.englisch() {
                format!("the MCP endpoint is occupied by another user account ({text}).")
            } else {
                format!("Der MCP-Endpunkt ist von einem anderen Benutzerkonto belegt ({text}).")
            })
        }
        Err(other) => return fehler(other.to_string()),
    };
    let verbindung = Verbindungsdaten {
        schluessel,
        endpunkt: server.adresse().to_string(),
        pid: std::process::id(),
    };
    if let Err(error) = verbindung.speichern(&daten) {
        return fehler(format!("Schlüsseldatei: {error}"));
    }
    *sperren(&zustand.verbindungsdaten) = Some(verbindung);
    *sperren(&zustand.stopper) = Some(server.stopper());
    *sperren(&zustand.endpunkt) = Some(Endpunktzustand::Bereit);
    zustand.status_aktualisieren();
    host.log(
        "info",
        &format!("MCP-Endpunkt bereit: {}", server.adresse()),
    );
    let zustand = Arc::clone(zustand);
    let gestartet = std::thread::Builder::new()
        .name("mcp-annehmen".into())
        .spawn(move || annehmen(&zustand, &server));
    if let Err(error) = gestartet {
        eprintln!("Annahme-Thread konnte nicht starten: {error}");
    }
}

fn annehmen(zustand: &Arc<Zustand>, server: &Server) {
    let mut fehler_in_folge = 0_u32;
    loop {
        match server.annehmen() {
            Ok(Some(verbindung)) => {
                fehler_in_folge = 0;
                let zustand = Arc::clone(zustand);
                let trenner = verbindung.trenner.clone();
                let gestartet = std::thread::Builder::new()
                    .name("mcp-sitzung".into())
                    .spawn(move || sitzung_fuehren(&zustand, verbindung));
                if gestartet.is_err() {
                    trenner.trennen();
                }
            }
            Ok(None) => return,
            Err(error) => {
                fehler_in_folge = fehler_in_folge.saturating_add(1);
                eprintln!("Endpunkt: {error}");
                if fehler_in_folge > 20 {
                    *sperren(&zustand.endpunkt) = Some(Endpunktzustand::Fehler(error.to_string()));
                    zustand.status_aktualisieren();
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    }
}

/// Nächste Zeile von der Brücke; `Err(())` = Zeile zu lang (die Sitzung wird dann beendet, damit
/// kein Aufruf ewig auf eine Antwort wartet; Review R10 N9).
#[allow(clippy::result_unit_err)]
fn naechste_textzeile(
    leser: &mut LineReader<Box<dyn std::io::Read + Send>>,
) -> Result<Option<String>, ()> {
    loop {
        match leser.next_line() {
            Ok(Some(Line::Text(zeile))) if zeile.trim().is_empty() => continue,
            Ok(Some(Line::Text(zeile))) => return Ok(Some(zeile)),
            Ok(Some(Line::TooLong)) => return Err(()),
            Ok(Some(Line::InvalidUtf8)) => continue,
            Ok(None) | Err(_) => return Ok(None),
        }
    }
}

/// Erst die letzte Nachricht abliefern lassen, dann trennen (Windows verwirft beim Trennen
/// Ungelesenes; Review R10 N1). Die Brücke schließt nach `Abgelehnt`/`Getrennt` meist selbst.
fn spaeter_trennen(trenner: &Trenner) {
    let spaeter = trenner.clone();
    let gestartet = std::thread::Builder::new()
        .name("mcp-trennen".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            spaeter.trennen();
        });
    if gestartet.is_err() {
        trenner.trennen();
    }
}

/// Handschlag; `Some(client)` bei Erfolg (Client-Angaben kommen erst mit dem Beweis der Brücke).
fn handschlag(
    zustand: &Zustand,
    leser: &mut LineReader<Box<dyn std::io::Read + Send>>,
    schreiber: &mut dyn Write,
) -> Option<String> {
    let fehler = |schreiber: &mut dyn Write, code: &str, text: &str| {
        let _ = write_line(
            schreiber,
            &AnBruecke::Fehler {
                code: code.into(),
                text: text.into(),
            }
            .als_json(),
        );
    };
    let Some(AnDienst::Hallo {
        nonce: nonce_bruecke,
    }) = naechste_textzeile(leser)
        .ok()
        .flatten()
        .and_then(|zeile| AnDienst::aus_zeile(&zeile))
    else {
        fehler(schreiber, "Handschlag", "Erwartet: hello");
        return None;
    };
    if !schluessel::nonce_gueltig(&nonce_bruecke) {
        fehler(schreiber, "Handschlag", "Ungültiger Zufallswert");
        return None;
    }
    let schluessel = sperren(&zustand.verbindungsdaten)
        .as_ref()
        .map(|daten| daten.schluessel.clone())?;
    let nonce_dienst = schluessel::nonce().ok()?;
    let beweis = schluessel::beweis(&schluessel, Rolle::Dienst, &nonce_bruecke, &nonce_dienst);
    write_line(
        schreiber,
        &AnBruecke::Hallo {
            nonce: nonce_dienst.clone(),
            beweis,
        }
        .als_json(),
    )
    .ok()?;
    let Some(AnDienst::Beweis {
        beweis,
        client_name,
        ..
    }) = naechste_textzeile(leser)
        .ok()
        .flatten()
        .and_then(|zeile| AnDienst::aus_zeile(&zeile))
    else {
        fehler(schreiber, "Handschlag", "Erwartet: proof");
        return None;
    };
    if !schluessel::beweis_pruefen(
        &schluessel,
        Rolle::Bruecke,
        &nonce_bruecke,
        &nonce_dienst,
        &beweis,
    ) {
        fehler(
            schreiber,
            "FalscherSchluessel",
            "Falscher Schlüssel – bitte die Brücke neu starten (VisuTeX wurde evtl. neu gestartet).",
        );
        return None;
    }
    Some(crate::einzeilig(&client_name, 60))
}

fn sitzung_fuehren(zustand: &Arc<Zustand>, verbindung: Verbindung) {
    let Verbindung {
        lesen,
        mut schreiben,
        trenner,
    } = verbindung;
    let mut leser = LineReader::new(lesen, MAX_ZEILE);
    // Wächter: hängt der Handschlag, wird getrennt.
    let fertig = Arc::new(AtomicBool::new(false));
    {
        let fertig = Arc::clone(&fertig);
        let trenner = trenner.clone();
        let _ = std::thread::Builder::new()
            .name("mcp-waechter".into())
            .spawn(move || {
                std::thread::sleep(HANDSCHLAG_FRIST);
                if !fertig.load(Ordering::SeqCst) {
                    trenner.trennen();
                }
            });
    }
    let client = handschlag(zustand, &mut leser, &mut *schreiben);
    fertig.store(true, Ordering::SeqCst);
    let Some(client) = client else {
        trenner.trennen();
        return;
    };
    let sitzung = {
        let mut sitzungen = sperren(&zustand.sitzungen);
        if sitzungen.len() >= MAX_SITZUNGEN {
            drop(sitzungen);
            let _ = write_line(
                &mut *schreiben,
                &AnBruecke::Fehler {
                    code: "ZuVieleVerbindungen".into(),
                    text: zustand.t(
                        "Es sind bereits 4 Programme mit VisuTeX verbunden.",
                        "4 programs are already connected to VisuTeX.",
                    ),
                }
                .als_json(),
            );
            trenner.trennen();
            return;
        }
        let nr = {
            let mut naechste = sperren(&zustand.naechste_nr);
            *naechste = naechste.saturating_add(1);
            *naechste
        };
        let sitzung = Arc::new(Sitzung {
            nr,
            client,
            zugriff: Mutex::new(Zugriff::Ausstehend),
            trenner: trenner.clone(),
            schreiber: Mutex::new(schreiben),
            aufrufe: Mutex::new(HashMap::new()),
            dialog: Mutex::new(None),
            beendet: AtomicBool::new(false),
        });
        sitzungen.push(Arc::clone(&sitzung));
        sitzung
    };
    sitzung.senden(&AnBruecke::Bereit {
        zugriff: Zugriff::Ausstehend.text().into(),
    });
    zustand.status_aktualisieren();
    {
        let zustand = Arc::clone(zustand);
        let sitzung = Arc::clone(&sitzung);
        let _ = std::thread::Builder::new()
            .name("mcp-freigabe".into())
            .spawn(move || freigabe_erfragen(&zustand, &sitzung));
    }
    loop {
        let zeile = match naechste_textzeile(&mut leser) {
            Ok(Some(zeile)) => zeile,
            Ok(None) => break,
            Err(()) => {
                sitzung.senden(&AnBruecke::Fehler {
                    code: "ZuGross".into(),
                    text: zustand.t(
                        "Die Nachricht war größer als 32 MB und wurde verworfen – bitte in kleineren Teilen arbeiten.",
                        "The message exceeded 32 MB and was dropped; please work in smaller parts.",
                    ),
                });
                spaeter_trennen(&sitzung.trenner);
                break;
            }
        };
        match AnDienst::aus_zeile(&zeile) {
            Some(AnDienst::Aufruf {
                id,
                tool,
                arguments,
            }) => aufruf_starten(zustand, &sitzung, id, tool, arguments),
            Some(AnDienst::Abbruch(id)) => {
                let aufruf = sperren(&sitzung.aufrufe).get(&id).cloned();
                if let Some(aufruf) = aufruf {
                    abbrechen(zustand, &aufruf);
                }
            }
            _ => {}
        }
    }
    sitzung_beenden(zustand, &sitzung);
}

fn abbrechen(zustand: &Zustand, aufruf: &Aufruf) {
    aufruf.abgebrochen.store(true, Ordering::SeqCst);
    if let (Some(host), Some(id)) = (zustand.host.get(), *sperren(&aufruf.host_id)) {
        host.cancel(id);
    }
}

fn sitzung_beenden(zustand: &Arc<Zustand>, sitzung: &Arc<Sitzung>) {
    sitzung.beendet.store(true, Ordering::SeqCst);
    let aufrufe: Vec<Arc<Aufruf>> = sperren(&sitzung.aufrufe).values().cloned().collect();
    for aufruf in aufrufe {
        abbrechen(zustand, &aufruf);
    }
    if let (Some(host), Some(id)) = (zustand.host.get(), *sperren(&sitzung.dialog)) {
        host.cancel(id);
    }
    sperren(&zustand.sitzungen).retain(|andere| andere.nr != sitzung.nr);
    sitzung.trenner.trennen();
    zustand.status_aktualisieren();
}

fn freigabe_erfragen(zustand: &Arc<Zustand>, sitzung: &Arc<Sitzung>) {
    let Some(host) = zustand.host.get().cloned() else {
        return;
    };
    let _dialog = sperren(&zustand.dialog);
    if sitzung.beendet.load(Ordering::SeqCst) {
        return;
    }
    let englisch = zustand.englisch();
    let client = client_anzeige(&sitzung.client, englisch);
    let (titel, text, knoepfe) = if englisch {
        (
            "MCP: access to VisuTeX".to_string(),
            format!(
                "A program wants to control VisuTeX through the MCP interface:\n\n{client}\n\nAllow: read and edit the open documents (every change can be undone with Ctrl+Z).\nRead only: read, search and show places only.\nDeny: no access.\n\nThe approval applies to this connection only."
            ),
            ["Allow", "Read only", "Deny"],
        )
    } else {
        (
            "MCP: Zugriff auf VisuTeX".to_string(),
            format!(
                "Ein Programm möchte VisuTeX über die MCP-Schnittstelle steuern:\n\n{client}\n\nErlauben: Lesen und Ändern der geöffneten Dokumente (jede Änderung ist mit Strg+Z rückgängig).\nNur lesen: nur Lesen, Suchen und Stellen zeigen.\nAblehnen: kein Zugriff.\n\nDie Freigabe gilt nur für diese Verbindung."
            ),
            ["Erlauben", "Nur lesen", "Ablehnen"],
        )
    };
    let knopf = match host.start(
        "ui.message",
        json!({ "title": titel, "text": text, "buttons": knoepfe }),
    ) {
        Ok(anfrage) => {
            *sperren(&sitzung.dialog) = Some(anfrage.id);
            if sitzung.beendet.load(Ordering::SeqCst) {
                host.cancel(anfrage.id);
            }
            let ergebnis = anfrage.wait(None);
            *sperren(&sitzung.dialog) = None;
            ergebnis
                .ok()
                .and_then(|wert| wert.get("button").and_then(Value::as_u64))
        }
        Err(_) => None,
    };
    if sitzung.beendet.load(Ordering::SeqCst) {
        return;
    }
    match freigabe_aus_knopf(knopf) {
        Some(zugriff) => {
            *sperren(&sitzung.zugriff) = zugriff;
            sitzung.senden(&AnBruecke::Zugriff(zugriff.text().into()));
            zustand.status_aktualisieren();
        }
        None => {
            sitzung.senden(&AnBruecke::Zugriff("denied".into()));
            sitzung.senden(&AnBruecke::Fehler {
                code: "Abgelehnt".into(),
                text: zustand.t(
                    "Der Nutzer hat den Zugriff in VisuTeX abgelehnt.",
                    "The user denied access in VisuTeX.",
                ),
            });
            spaeter_trennen(&sitzung.trenner);
        }
    }
}

/// Host-Zugang eines Werkzeugaufrufs (merkt sich die Anfrage-ID für das Abbrechen).
struct HostAufruf<'a> {
    host: &'a Arc<Host>,
    aufruf: &'a Aufruf,
}

impl HostApi for HostAufruf<'_> {
    fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        if self.aufruf.abgebrochen.load(Ordering::SeqCst) {
            return Err(RpcError::new(codes::CANCELLED, "Abgebrochen."));
        }
        let anfrage = self.host.start(method, params)?;
        *sperren(&self.aufruf.host_id) = Some(anfrage.id);
        if self.aufruf.abgebrochen.load(Ordering::SeqCst) {
            self.host.cancel(anfrage.id);
        }
        let ergebnis = anfrage.wait(None);
        *sperren(&self.aufruf.host_id) = None;
        ergebnis
    }
}

fn aufruf_starten(
    zustand: &Arc<Zustand>,
    sitzung: &Arc<Sitzung>,
    id: u64,
    tool: String,
    arguments: Value,
) {
    let aufruf = Arc::new(Aufruf::default());
    {
        let mut aufrufe = sperren(&sitzung.aufrufe);
        if aufrufe.len() >= MAX_AUFRUFE || aufrufe.contains_key(&id) {
            drop(aufrufe);
            let text = zustand.t(
                "Zu viele gleichzeitige Aufrufe – bitte nacheinander arbeiten.",
                "Too many concurrent calls; please work sequentially.",
            );
            sitzung.senden(&AnBruecke::Ergebnis {
                id,
                result: crate::mcp::werkzeug_ergebnis(
                    format!("Fehler (Busy): {text}"),
                    Some(json!({ "error": { "code": "Busy" } })),
                    true,
                ),
            });
            return;
        }
        aufrufe.insert(id, Arc::clone(&aufruf));
    }
    let zustand = Arc::clone(zustand);
    let sitzung_t = Arc::clone(sitzung);
    let gestartet = std::thread::Builder::new()
        .name("mcp-werkzeug".into())
        .spawn(move || {
            let sitzung = sitzung_t;
            let Some(host) = zustand.host.get().cloned() else {
                return;
            };
            let beginn = Instant::now();
            let zugriff = *sperren(&sitzung.zugriff);
            let einstellungen = zustand.einstellungen();
            let api = HostAufruf {
                host: &host,
                aufruf: &aufruf,
            };
            let ergebnis = match auswahl_drosseln(&zustand, &tool, zugriff) {
                Some(gedrosselt) => gedrosselt,
                None => ausfuehren(&tool, &arguments, zugriff, &einstellungen, &api),
            };
            sperren(&sitzung.aufrufe).remove(&id);
            if !aufruf.abgebrochen.load(Ordering::SeqCst) {
                sitzung.senden(&AnBruecke::Ergebnis {
                    id,
                    result: ergebnis.antwort.clone(),
                });
            }
            // Abgebrochen: echter Ergebnis-Code, denn die Änderung kann schon ausgeführt sein
            // (Review R10 N21).
            let code = if aufruf.abgebrochen.load(Ordering::SeqCst) {
                format!("{} (abgebrochen, Antwort verworfen)", ergebnis.code)
            } else {
                ergebnis.code.clone()
            };
            let eintrag = Eintrag {
                client: &sitzung.client,
                werkzeug: &tool,
                fenster: ergebnis.fenster.as_deref(),
                code: &code,
                dauer: beginn.elapsed(),
            };
            match zustand.protokoll().schreiben(&eintrag) {
                Ok(zeile) => host.log("info", &format!("MCP {zeile}")),
                Err(error) => host.log("warn", &format!("mcp.log: {error}")),
            }
        });
    if gestartet.is_err() {
        sperren(&sitzung.aufrufe).remove(&id);
    }
}

/// Mindestabstand zwischen zwei `visutex_select` (Review R10 N8): ein Programm soll die
/// Schreibmarke nicht laufend versetzen, während der Nutzer tippt.
pub const AUSWAHL_ABSTAND: Duration = Duration::from_secs(1);

/// `Some(Fehler)`, wenn `visutex_select` zu schnell nach dem letzten kommt (nur bei Freigabe,
/// damit „nicht freigegeben“ Vorrang behält).
fn auswahl_drosseln(
    zustand: &Zustand,
    tool: &str,
    zugriff: Zugriff,
) -> Option<crate::ausfuehren::Ergebnis> {
    if tool != "visutex_select" || zugriff == Zugriff::Ausstehend {
        return None;
    }
    let mut letzte = sperren(&zustand.letzte_auswahl);
    let jetzt = Instant::now();
    if letzte.is_some_and(|vorher| jetzt.duration_since(vorher) < AUSWAHL_ABSTAND) {
        return Some(crate::ausfuehren::Ergebnis {
            antwort: crate::mcp::werkzeug_ergebnis(
                "Fehler (Throttled): Die Stelle wurde gerade erst gezeigt – höchstens einmal je Sekunde, damit der Nutzer ungestört tippen kann. / At most one call per second.".into(),
                Some(json!({ "error": { "code": "Throttled" } })),
                true,
            ),
            code: "Throttled".into(),
            fenster: None,
        });
    }
    *letzte = Some(jetzt);
    None
}

/// Eigenen Dialog nur öffnen, wenn keiner offen ist (z. B. eine Freigabe); sonst Hinweis statt
/// zu blockieren (Review R10 N19).
fn dialog_frei<'z>(zustand: &'z Zustand, host: &Arc<Host>) -> Option<MutexGuard<'z, ()>> {
    match zustand.dialog.try_lock() {
        Ok(sperre) => Some(sperre),
        Err(std::sync::TryLockError::Poisoned(vergiftet)) => Some(vergiftet.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => {
            let _ = host.notify_user(
                "info",
                &zustand.t(
                    "Es ist bereits ein MCP-Dialog offen – bitte zuerst diesen beantworten.",
                    "An MCP dialog is already open; please answer it first.",
                ),
            );
            None
        }
    }
}

fn alle_trennen(zustand: &Arc<Zustand>) -> usize {
    let sitzungen: Vec<Arc<Sitzung>> = sperren(&zustand.sitzungen).clone();
    for sitzung in &sitzungen {
        sitzung.senden(&AnBruecke::Fehler {
            code: "Getrennt".into(),
            text: zustand.t(
                "Der Nutzer hat die Verbindung in VisuTeX getrennt.",
                "The user disconnected in VisuTeX.",
            ),
        });
        spaeter_trennen(&sitzung.trenner);
    }
    sitzungen.len()
}

fn einrichten(
    zustand: &Arc<Zustand>,
    host: &Arc<Host>,
    fenster: Option<&str>,
) -> Result<Value, RpcError> {
    let (daten, addon_dir) = sperren(&zustand.konfig)
        .as_ref()
        .map(|konfig| (konfig.data_dir.clone(), konfig.addon_dir.clone()))
        .ok_or_else(|| RpcError::new(codes::INTERNAL_ERROR, "Nicht initialisiert."))?;
    let programm = std::env::current_exe().unwrap_or_else(|_| addon_dir.join("bin"));
    let konfig = konfiguration(&programm, &daten);
    let englisch = zustand.englisch();
    let Some(_dialog) = dialog_frei(zustand, host) else {
        return Ok(json!({}));
    };
    let erklaerung = if englisch {
        "Set up VisuTeX in your MCP client in three steps:\n\n1. Add the configuration shown next to your MCP client's settings (server entry “visutex”, command with argument “bridge”).\n2. Start VisuTeX and switch this add-on on (it is already running now).\n3. On the first access, choose “Allow” (or “Read only”) in VisuTeX.\n\nThe path stays the same across add-on updates."
    } else {
        "VisuTeX in drei Schritten im eigenen MCP-Client einrichten:\n\n1. Die folgende Konfiguration in die MCP-Einstellungen des Clients eintragen (Server-Eintrag „visutex“, Programm mit dem Argument „bridge“).\n2. VisuTeX starten und dieses Add-on einschalten (es läuft gerade).\n3. Beim ersten Zugriff in VisuTeX „Erlauben“ (oder „Nur lesen“) wählen.\n\nDer Pfad bleibt bei Updates des Add-ons gleich."
    };
    let knoepfe: [&str; 2] = if englisch {
        ["Show configuration", "Close"]
    } else {
        ["Konfiguration anzeigen", "Schließen"]
    };
    let titel = zustand.t("MCP einrichten", "Set up MCP");
    if host.message(fenster, &titel, erklaerung, &knoepfe, false)? == Some(0) {
        let titel = zustand.t(
            "MCP einrichten – Konfiguration für den MCP-Client",
            "Set up MCP – configuration for the MCP client",
        );
        let schliessen = zustand.t("Schließen", "Close");
        host.message(fenster, &titel, &konfig, &[schliessen.as_str()], true)?;
    }
    Ok(json!({}))
}

fn verbindungen(
    zustand: &Arc<Zustand>,
    host: &Arc<Host>,
    fenster: Option<&str>,
) -> Result<Value, RpcError> {
    let englisch = zustand.englisch();
    let sitzungen: Vec<(String, Zugriff)> = sperren(&zustand.sitzungen)
        .iter()
        .map(|sitzung| (sitzung.client.clone(), *sperren(&sitzung.zugriff)))
        .collect();
    let endpunkt = sperren(&zustand.endpunkt)
        .clone()
        .unwrap_or(Endpunktzustand::Startet);
    let mut text = match &endpunkt {
        Endpunktzustand::Bereit if sitzungen.is_empty() => zustand.t(
            "Der MCP-Dienst wartet. Zurzeit ist kein Programm verbunden.",
            "The MCP service is waiting. No program is connected.",
        ),
        Endpunktzustand::Bereit => zustand.t("Verbundene Programme:", "Connected programs:"),
        Endpunktzustand::Belegt => statuszeile(&endpunkt, &[], englisch).1,
        Endpunktzustand::Fehler(fehler) => fehler.clone(),
        Endpunktzustand::Startet => zustand.t("Der MCP-Dienst startet …", "Starting …"),
    };
    for (nr, (client, zugriff)) in sitzungen.iter().enumerate() {
        let art = match (zugriff, englisch) {
            (Zugriff::Voll, false) => "erlaubt",
            (Zugriff::NurLesen, false) => "nur lesen",
            (Zugriff::Ausstehend, false) => "Freigabe offen",
            (Zugriff::Voll, true) => "allowed",
            (Zugriff::NurLesen, true) => "read only",
            (Zugriff::Ausstehend, true) => "approval pending",
        };
        text.push_str(&format!(
            "\n{}. {} – {art}",
            nr.saturating_add(1),
            client_anzeige(client, englisch)
        ));
    }
    let knoepfe: Vec<String> = match (sitzungen.len(), englisch) {
        (0, false) => vec!["Schließen".into()],
        (0, true) => vec!["Close".into()],
        (1, false) => vec!["Trennen".into(), "Schließen".into()],
        (1, true) => vec!["Disconnect".into(), "Close".into()],
        (_, false) => vec!["Alle trennen".into(), "Schließen".into()],
        (_, true) => vec!["Disconnect all".into(), "Close".into()],
    };
    let knopf_texte: Vec<&str> = knoepfe.iter().map(String::as_str).collect();
    let titel = zustand.t("MCP-Verbindungen", "MCP connections");
    let gewaehlt = {
        let Some(_dialog) = dialog_frei(zustand, host) else {
            return Ok(json!({}));
        };
        host.message(fenster, &titel, &text, &knopf_texte, false)?
    };
    if !sitzungen.is_empty() && gewaehlt == Some(0) {
        alle_trennen(zustand);
    }
    Ok(json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuszeile_je_lage() {
        let (text, _, level) = statuszeile(&Endpunktzustand::Bereit, &[], false);
        assert_eq!((text.as_str(), level), ("MCP: wartet", "info"));
        let (text, tooltip, _) = statuszeile(
            &Endpunktzustand::Bereit,
            &[("Mein Client".into(), Zugriff::Voll)],
            false,
        );
        assert_eq!(text, "MCP: verbunden (Mein Client)");
        assert!(tooltip.contains("(Angabe des Programms)"));
        let (text, _, level) = statuszeile(
            &Endpunktzustand::Bereit,
            &[("x".repeat(100), Zugriff::Ausstehend)],
            false,
        );
        assert!(text.chars().count() <= 40, "{text}");
        assert_eq!(level, "warning");
        let (text, _, _) = statuszeile(
            &Endpunktzustand::Bereit,
            &[("a".into(), Zugriff::NurLesen), ("b".into(), Zugriff::Voll)],
            false,
        );
        assert_eq!(text, "MCP: 2 Verbindungen");
        assert_eq!(
            statuszeile(&Endpunktzustand::Belegt, &[], false).0,
            "MCP: nicht verfügbar"
        );
        assert_eq!(
            statuszeile(
                &Endpunktzustand::Bereit,
                &[("a".into(), Zugriff::NurLesen)],
                true
            )
            .0,
            "MCP: read only (a)"
        );
    }

    #[test]
    fn clientname_ist_nur_text_mit_herkunft() {
        assert_eq!(
            client_anzeige("Böse\n<b>Name</b>", false),
            "„Böse <b>Name</b>“ (Angabe des Programms)"
        );
        assert_eq!(client_anzeige("", false), "unbekanntes Programm");
        assert!(client_anzeige(&"x".repeat(500), true).chars().count() < 120);
    }

    #[test]
    fn auswahl_hoechstens_einmal_je_sekunde() {
        let zustand = Zustand::default();
        assert!(auswahl_drosseln(&zustand, "visutex_select", Zugriff::NurLesen).is_none());
        let zweite = auswahl_drosseln(&zustand, "visutex_select", Zugriff::Voll).unwrap();
        assert_eq!(zweite.code, "Throttled");
        assert_eq!(zweite.antwort["isError"], true);
        // andere Werkzeuge und „nicht freigegeben“ sind nicht betroffen
        assert!(auswahl_drosseln(&zustand, "visutex_find", Zugriff::Voll).is_none());
        assert!(auswahl_drosseln(&zustand, "visutex_select", Zugriff::Ausstehend).is_none());
        *sperren(&zustand.letzte_auswahl) =
            Instant::now().checked_sub(AUSWAHL_ABSTAND + Duration::from_millis(10));
        assert!(auswahl_drosseln(&zustand, "visutex_select", Zugriff::Voll).is_none());
    }

    #[test]
    fn knoepfe_der_freigabe() {
        assert_eq!(freigabe_aus_knopf(Some(0)), Some(Zugriff::Voll));
        assert_eq!(freigabe_aus_knopf(Some(1)), Some(Zugriff::NurLesen));
        assert_eq!(freigabe_aus_knopf(Some(2)), None);
        assert_eq!(freigabe_aus_knopf(None), None);
        assert_eq!(freigabe_aus_knopf(Some(9)), None);
    }

    #[test]
    fn konfiguration_mit_und_ohne_daten_argument() {
        let basis = std::env::temp_dir().join(format!("vtx-mcp-konfig-{}", std::process::id()));
        let programm = basis
            .join("addons")
            .join("visutex-mcp")
            .join("bin")
            .join("visutex-mcp-windows-x64.exe");
        let daten = basis.join("addons-data").join("visutex-mcp");
        assert_eq!(daten_aus_programm(&programm), Some(daten.clone()));
        let text = konfiguration(&programm, &daten);
        assert!(text.find("\"command\"").unwrap() < text.find("\"args\"").unwrap());
        let wert: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(wert["mcpServers"]["visutex"]["args"], json!(["bridge"]));
        assert_eq!(
            wert["mcpServers"]["visutex"]["command"],
            json!(programm.to_string_lossy())
        );
        // Ordner-Add-on (Entwicklung): Daten liegen woanders → --daten
        let anders = basis.join("woanders");
        let wert: Value = serde_json::from_str(&konfiguration(&programm, &anders)).unwrap();
        assert_eq!(
            wert["mcpServers"]["visutex"]["args"],
            json!(["bridge", "--daten", anders.to_string_lossy()])
        );
        if cfg!(windows) {
            // Backslashes sind JSON-maskiert
            assert!(text.contains("\\\\addons\\\\visutex-mcp\\\\bin"));
        }
    }

    #[test]
    fn anzeigepfad_ohne_langpfad_praefix() {
        assert_eq!(anzeige_pfad(Path::new(r"\\?\C:\a\b.exe")), r"C:\a\b.exe");
        assert_eq!(
            anzeige_pfad(Path::new(r"\\?\UNC\server\x")),
            r"\\?\UNC\server\x"
        );
    }
}
