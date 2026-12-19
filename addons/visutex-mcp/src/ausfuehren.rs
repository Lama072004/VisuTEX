//! Werkzeug → Host-API (Plan B.5/B.6): Freigabe und Einstellungen prüfen, Argumente prüfen, die
//! passende(n) Host-Methode(n) aufrufen und das Ergebnis als MCP-`CallToolResult` formen.
//!
//! Rein bis auf den Host ([`HostApi`], im Test eine Attrappe). Fehler der Host-API werden **nicht**
//! als JSON-RPC-Fehler, sondern als `isError: true` mit verständlichem Text und
//! `structuredContent.error = {code, data}` geliefert, damit das Modell reagieren kann.
//! Ändernde Werkzeuge senden immer die `revision` mit (Pflicht im Schema).

use crate::mcp::werkzeug_ergebnis;
use crate::werkzeuge::{self, Art, Werkzeug};
use serde_json::{json, Map, Value};
use visutex_addon::rpc::{codes, RpcError};

/// Höchstlänge einer Textantwort, danach wird gekürzt (Plan B.5).
pub const MAX_ANTWORT_ZEICHEN: usize = 200_000;

/// Zugang zur Host-API (im Dienst: über die stdio-Verbindung zu VisuTeX).
pub trait HostApi {
    fn call(&self, method: &str, params: Value) -> Result<Value, RpcError>;
}

/// Freigabe der Sitzung (Plan B.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zugriff {
    /// Der Nutzer hat noch nicht geantwortet.
    Ausstehend,
    /// „Nur lesen“.
    NurLesen,
    /// „Erlauben“.
    Voll,
}

impl Zugriff {
    pub fn text(self) -> &'static str {
        match self {
            Zugriff::Ausstehend => "pending",
            Zugriff::NurLesen => "readonly",
            Zugriff::Voll => "allowed",
        }
    }
}

/// Einstellungen des Add-ons (Manifest `settings`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Einstellungen {
    pub schreiben: bool,
    pub kompilieren: bool,
    pub projektdateien_schreiben: bool,
    /// `fenster = nachfragen`: bei mehreren Fenstern muss `window` angegeben werden.
    pub fenster_angeben: bool,
}

impl Default for Einstellungen {
    fn default() -> Self {
        Self {
            schreiben: true,
            kompilieren: true,
            projektdateien_schreiben: false,
            fenster_angeben: false,
        }
    }
}

impl Einstellungen {
    /// Aus den Werten von `initialize`/`settings.get`/`event.settingsChanged` (fehlende → Vorgabe).
    pub fn aus_werten(values: &Value) -> Self {
        let vorgabe = Self::default();
        let flag =
            |key: &str, default: bool| values.get(key).and_then(Value::as_bool).unwrap_or(default);
        Self {
            schreiben: flag("schreiben", vorgabe.schreiben),
            kompilieren: flag("kompilieren", vorgabe.kompilieren),
            projektdateien_schreiben: flag(
                "projektdateienSchreiben",
                vorgabe.projektdateien_schreiben,
            ),
            fenster_angeben: values.get("fenster").and_then(Value::as_str) == Some("nachfragen"),
        }
    }
}

/// Ergebnis eines Aufrufs: Antwort für den Client und Angaben für das Protokoll (ohne Inhalte).
#[derive(Clone, Debug, PartialEq)]
pub struct Ergebnis {
    pub antwort: Value,
    /// `ok` oder Fehlerkennung (Host-Code-Name, `NotApproved`, `ReadOnly`, `Disabled`, …).
    pub code: String,
    pub fenster: Option<String>,
}

fn ok(text: String, strukturiert: Value, fenster: Option<String>) -> Ergebnis {
    Ergebnis {
        antwort: werkzeug_ergebnis(text, Some(strukturiert), false),
        code: "ok".into(),
        fenster,
    }
}

fn eigener_fehler(code: &str, text: String) -> Ergebnis {
    Ergebnis {
        antwort: werkzeug_ergebnis(
            format!("Fehler ({code}): {text}"),
            Some(json!({ "error": { "code": code } })),
            true,
        ),
        code: code.into(),
        fenster: None,
    }
}

/// Hinweis zu einem Host-Fehler (deutsch / englisch).
fn hinweis(tool: &str, error: &RpcError) -> String {
    let revision = error
        .data
        .as_ref()
        .and_then(|data| data.get("revision"))
        .and_then(Value::as_u64);
    match error.code {
        codes::REVISION_CONFLICT => format!(
            "Das Dokument hat sich seit dem Lesen geändert{}. Bitte neu lesen (visutex_get_document) und mit der aktuellen revision erneut versuchen. / The document changed; re-read and retry with the current revision.",
            revision.map(|r| format!(" (aktuelle revision: {r})")).unwrap_or_default()
        ),
        codes::WRONG_MODE if tool.ends_with("_blocks") => "Blöcke lassen sich nur in der visuellen Ansicht bearbeiten. In der Code-Ansicht visutex_edit_latex verwenden. / Block tools need the visual view; use visutex_edit_latex in code view.".into(),
        codes::WRONG_MODE => "In der aktuellen Ansicht nicht möglich. / Not possible in the current view.".into(),
        codes::NOT_FOUND => "Nicht gefunden – Block/Text/Datei prüfen (visutex_get_document bzw. visutex_list_project_files). / Not found.".into(),
        codes::AMBIGUOUS => "Der Text kommt mehrfach vor – oldText mit mehr Umgebung eindeutig machen. / Text occurs more than once; add context to make oldText unique.".into(),
        codes::SPANS_BLOCKS => "Die Änderung überschreitet Blockgrenzen oder liegt in der Präambel – je Block einzeln ändern oder visutex_replace_blocks verwenden. / The edit spans blocks or the preamble; edit block by block or use visutex_replace_blocks.".into(),
        codes::PATH_NOT_ALLOWED => "Nur relative Pfade innerhalb des Projektordners (kein .., keine absoluten Pfade). / Only relative paths inside the project folder.".into(),
        codes::FILE_IS_OPEN_DOCUMENT => "Das ist das geöffnete Hauptdokument – bitte mit den Dokument-Werkzeugen ändern (visutex_edit_latex …). / This is the open main document; use the document tools.".into(),
        codes::TOO_LARGE => "Zu groß – in kleineren Teilen arbeiten. / Too large; work in smaller parts.".into(),
        codes::BUSY => "VisuTeX ist beschäftigt (z. B. läuft schon ein Kompiliervorgang) – kurz warten und erneut versuchen. / Busy; retry shortly.".into(),
        codes::TIMEOUT => "VisuTeX hat nicht rechtzeitig geantwortet. / Timed out.".into(),
        codes::USER_DECLINED => "Der Nutzer hat abgelehnt oder abgebrochen. / The user declined.".into(),
        codes::UNSUPPORTED => "In dieser Lage nicht verfügbar (z. B. Folien-Editor offen oder Dokument ungespeichert). / Not available right now.".into(),
        codes::IMPORT_FAILED => "Das LaTeX ließ sich nicht in Blöcke umsetzen – Syntax prüfen oder in der Code-Ansicht ändern. / The LaTeX could not be converted into blocks.".into(),
        codes::NO_DOCUMENT_WINDOW => "Kein passendes Dokumentfenster offen (window prüfen: visutex_list_windows). / No matching document window.".into(),
        codes::WINDOW_CLOSED => "Das Fenster wurde während der Anfrage geschlossen. / The window was closed.".into(),
        codes::CANCELLED => "Abgebrochen. / Cancelled.".into(),
        codes::INVALID_PARAMS => "Ungültige Angaben. / Invalid parameters.".into(),
        _ => String::new(),
    }
}

fn host_fehler(tool: &str, error: RpcError, fenster: Option<String>) -> Ergebnis {
    let name = error.name();
    let hinweis = hinweis(tool, &error);
    let mut text = format!("Fehler ({name}): {}", error.message);
    if !hinweis.is_empty() {
        text.push('\n');
        text.push_str(&hinweis);
    }
    let mut details = json!({ "code": name, "codeNumber": error.code });
    if let Some(data) = error.data {
        crate::setzen(&mut details, "data", data);
    }
    Ergebnis {
        antwort: werkzeug_ergebnis(text, Some(json!({ "error": details })), true),
        code: name.to_string(),
        fenster,
    }
}

fn kompakt(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

/// Text auf `max` Zeichen kürzen (an einer Zeichengrenze).
fn kuerzen(text: &str, max: usize) -> (String, bool) {
    match text.char_indices().nth(max) {
        Some((end, _)) => (text.get(..end).unwrap_or_default().to_string(), true),
        None => (text.to_string(), false),
    }
}

fn str_arg<'a>(args: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn u64_arg(args: &Map<String, Value>, key: &str) -> Option<u64> {
    args.get(key).and_then(Value::as_u64)
}

/// Dateiendungen, die nicht als Text gelesen werden.
const BINAER: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "webp", "ico", "zip", "gz", "tgz",
    "7z", "rar", "exe", "dll", "so", "dylib", "otf", "ttf", "woff", "woff2", "eps", "ps", "dvi",
    "xdv", "synctex", "docx", "xlsx", "pptx", "odt", "visutex", "vtxaddon", "mp3", "mp4", "wav",
];

fn binaer_endung(path: &str) -> Option<String> {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let (_, ext) = name.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    BINAER.contains(&ext.as_str()).then_some(ext)
}

/// Ein Werkzeug ausführen.
pub fn ausfuehren(
    name: &str,
    arguments: &Value,
    zugriff: Zugriff,
    einstellungen: &Einstellungen,
    host: &dyn HostApi,
) -> Ergebnis {
    let Some(tool) = werkzeuge::finden(name) else {
        return eigener_fehler(
            "UnknownTool",
            format!(
                "Unbekanntes Werkzeug „{}“. / Unknown tool.",
                crate::einzeilig(name, 60)
            ),
        );
    };
    if let Some(fehler) = freigabe_pruefen(tool, zugriff, einstellungen) {
        return fehler;
    }
    let args = match werkzeuge::pruefen(tool, arguments) {
        Ok(args) => args,
        Err(text) => return eigener_fehler("InvalidArguments", text),
    };
    let fenster = match fenster_waehlen(&args, einstellungen, host) {
        Ok(fenster) => fenster,
        Err(fehler) => return fehler,
    };
    let ergebnis = match aufrufen(tool, &args, fenster.as_deref(), host) {
        Ok((text, strukturiert)) => ok(text, strukturiert, fenster.clone()),
        Err(error) => host_fehler(tool.name, error, fenster.clone()),
    };
    Ergebnis {
        fenster: ergebnis.fenster.or(fenster),
        ..ergebnis
    }
}

fn freigabe_pruefen(
    tool: &Werkzeug,
    zugriff: Zugriff,
    einstellungen: &Einstellungen,
) -> Option<Ergebnis> {
    match zugriff {
        Zugriff::Ausstehend => {
            return Some(eigener_fehler(
                "NotApproved",
                "Nicht freigegeben: Der Zugriff auf VisuTeX ist noch nicht erlaubt. Bitte den Nutzer, im VisuTeX-Fenster „Erlauben“ oder „Nur lesen“ zu wählen, und versuche es dann erneut. / Not approved yet: ask the user to click Allow (or Read only) in the VisuTeX window, then retry.".into(),
            ))
        }
        Zugriff::NurLesen if !tool.art.nur_lesend() => {
            return Some(eigener_fehler(
                "ReadOnly",
                "Nur Lesezugriff freigegeben – dieses Werkzeug ändert etwas und ist gesperrt. / Read-only access: this tool is not allowed.".into(),
            ))
        }
        _ => {}
    }
    let gesperrt = match tool.art {
        Art::Aendern | Art::Speichern if !einstellungen.schreiben => Some(
            "Änderungen sind in den Einstellungen des Add-ons „MCP-Dienst“ ausgeschaltet. / Editing is disabled in the add-on settings.",
        ),
        Art::Kompilieren if !einstellungen.kompilieren => Some(
            "Kompilieren ist in den Einstellungen des Add-ons „MCP-Dienst“ ausgeschaltet. / Compiling is disabled in the add-on settings.",
        ),
        Art::DateiSchreiben if !einstellungen.schreiben => Some(
            "Änderungen sind in den Einstellungen des Add-ons „MCP-Dienst“ ausgeschaltet (gilt auch für Projektdateien). / Editing is disabled in the add-on settings (also for project files).",
        ),
        Art::DateiSchreiben if !einstellungen.projektdateien_schreiben => Some(
            "Schreiben von Projektdateien ist ausgeschaltet (Einstellung „Projektdateien schreiben“ des Add-ons „MCP-Dienst“). / Writing project files is disabled in the add-on settings.",
        ),
        _ => None,
    };
    gesperrt.map(|text| eigener_fehler("Disabled", text.into()))
}

fn fenster_waehlen(
    args: &Map<String, Value>,
    einstellungen: &Einstellungen,
    host: &dyn HostApi,
) -> Result<Option<String>, Ergebnis> {
    if let Some(window) = str_arg(args, "window") {
        return Ok(Some(window.to_string()));
    }
    if !einstellungen.fenster_angeben {
        return Ok(None);
    }
    let windows = host
        .call("window.list", json!({}))
        .map_err(|error| host_fehler("", error, None))?;
    let list = windows.as_array().cloned().unwrap_or_default();
    match list.as_slice() {
        [one] => Ok(one.get("window").and_then(Value::as_str).map(str::to_string)),
        [] => Ok(None),
        _ => Err(eigener_fehler(
            "WindowRequired",
            "Es sind mehrere Dokumentfenster offen und die Einstellung verlangt eine Angabe: bitte window aus visutex_list_windows mitgeben. / Several windows are open; pass window (see visutex_list_windows).".into(),
        )),
    }
}

/// Parameter mit optionalem Fenster.
fn mit_fenster(mut params: Value, fenster: Option<&str>) -> Value {
    if let (Some(window), Some(object)) = (fenster, params.as_object_mut()) {
        object.insert("window".into(), json!(window));
    }
    params
}

/// Kopiert die genannten Argumente unverändert in die Host-Parameter.
fn uebernehmen(args: &Map<String, Value>, keys: &[&str]) -> Value {
    let mut params = Map::new();
    for key in keys {
        if let Some(value) = args.get(*key) {
            params.insert((*key).to_string(), value.clone());
        }
    }
    Value::Object(params)
}

/// JSON-Ergebnis als Text + `structuredContent`; über [`MAX_ANTWORT_ZEICHEN`] wird der Text gekürzt
/// und `structuredContent` durch eine kleine Beschreibung ersetzt (Review R10 N9).
fn json_ergebnis(value: Value) -> (String, Value) {
    let text = kompakt(&value);
    let zeichen = text.chars().count();
    if zeichen <= MAX_ANTWORT_ZEICHEN {
        return (text, value);
    }
    let (gekuerzt, _) = kuerzen(&text, MAX_ANTWORT_ZEICHEN);
    (
        format!(
            "{gekuerzt}
… GEKÜRZT/TRUNCATED"
        ),
        json!({
            "truncated": true,
            "chars": zeichen,
            "hint": "Antwort gekürzt – Anfrage einschränken (limit, glob, fromBlock/toBlock). / Truncated; narrow the request (limit, glob, fromBlock/toBlock).",
        }),
    )
}

const RUECKGAENGIG: &str =
    "Die Änderung ist für den Nutzer ein Undo-Schritt (Strg+Z). / The user can undo it (Ctrl+Z).";

fn aufrufen(
    tool: &Werkzeug,
    args: &Map<String, Value>,
    fenster: Option<&str>,
    host: &dyn HostApi,
) -> Result<(String, Value), RpcError> {
    let call = |method: &str, params: Value| host.call(method, mit_fenster(params, fenster));
    let json_antwort = |value: Value| Ok(json_ergebnis(value));
    let aenderung = |mut value: Value| {
        if let Some(object) = value.as_object_mut() {
            object.insert("note".into(), json!(RUECKGAENGIG));
        }
        Ok(json_ergebnis(value))
    };
    match tool.name {
        "visutex_list_windows" => {
            let windows = host.call("window.list", json!({}))?;
            json_antwort(json!({ "windows": windows }))
        }
        "visutex_get_document" => dokument_lesen(args, &call),
        "visutex_get_selection" => json_antwort(call("selection.get", json!({}))?),
        "visutex_find" => {
            let mut params = uebernehmen(args, &["query", "regex", "caseSensitive", "wholeWord"]);
            crate::setzen(
                &mut params,
                "limit",
                json!(u64_arg(args, "limit").unwrap_or(50)),
            );
            json_antwort(call("document.find", params)?)
        }
        "visutex_replace_blocks" => aenderung(call(
            "document.replaceBlocks",
            uebernehmen(args, &["revision", "fromBlock", "toBlock", "latex"]),
        )?),
        "visutex_insert_blocks" => aenderung(call(
            "document.insertBlocks",
            uebernehmen(args, &["revision", "before", "latex"]),
        )?),
        "visutex_delete_blocks" => aenderung(call(
            "document.deleteBlocks",
            uebernehmen(args, &["revision", "fromBlock", "toBlock"]),
        )?),
        "visutex_edit_latex" => aenderung(call(
            "document.editLatex",
            uebernehmen(args, &["revision", "oldText", "newText"]),
        )?),
        "visutex_replace_text" => aenderung(call(
            "document.replaceText",
            uebernehmen(
                args,
                &[
                    "revision",
                    "query",
                    "replacement",
                    "regex",
                    "caseSensitive",
                    "wholeWord",
                    "all",
                ],
            ),
        )?),
        "visutex_select" => {
            let from = if let Some(line) = u64_arg(args, "line") {
                json!({ "line": line, "column": u64_arg(args, "column").unwrap_or(1) })
            } else if let Some(block) = u64_arg(args, "block") {
                json!({ "block": block, "offset": u64_arg(args, "offset").unwrap_or(0) })
            } else {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    "Entweder block (visuelle Ansicht) oder line (Code-Ansicht) angeben. / Give block or line.",
                ));
            };
            call("selection.set", json!({ "from": from }))?;
            json_antwort(json!({ "selected": from }))
        }
        "visutex_compile" => json_antwort(call("compile.run", json!({ "wait": true }))?),
        "visutex_get_compile_messages" => json_antwort(call("compile.messages", json!({}))?),
        "visutex_list_project_files" => {
            let mut params = uebernehmen(args, &["glob"]);
            crate::setzen(
                &mut params,
                "limit",
                json!(u64_arg(args, "limit").unwrap_or(1000)),
            );
            json_antwort(call("project.list", params)?)
        }
        "visutex_read_project_file" => datei_lesen(args, &call),
        "visutex_write_project_file" => {
            let mut params = uebernehmen(args, &["path", "content"]);
            crate::setzen(&mut params, "createDirs", json!(true));
            json_antwort(call("project.write", params)?)
        }
        "visutex_save_document" => json_antwort(call("document.save", json!({}))?),
        _ => Err(RpcError::new(
            codes::METHOD_NOT_FOUND,
            "Werkzeug nicht umgesetzt.",
        )),
    }
}

fn dokument_lesen(
    args: &Map<String, Value>,
    call: &dyn Fn(&str, Value) -> Result<Value, RpcError>,
) -> Result<(String, Value), RpcError> {
    let format = str_arg(args, "format").unwrap_or("outline");
    let bereich = uebernehmen(args, &["fromBlock", "toBlock"]);
    let hat_bereich = bereich.as_object().is_some_and(|object| !object.is_empty());
    match format {
        "outline" => {
            let mut info = call("document.info", json!({}))?;
            if let Some(object) = info.as_object_mut() {
                object.insert(
                    "hint".into(),
                    json!("Inhalt mit format=blocks (fromBlock/toBlock) lesen. / Read content with format=blocks."),
                );
            }
            Ok(json_ergebnis(info))
        }
        "blocks" => {
            let mut params = bereich;
            crate::setzen(&mut params, "format", json!("blocks"));
            let mut result = call("document.get", params)?;
            bloecke_kuerzen(&mut result);
            Ok(json_ergebnis(result))
        }
        "latex" if hat_bereich => {
            // LaTeX eines Blockbereichs = LaTeX der Blöcke hintereinander
            let mut params = bereich;
            crate::setzen(&mut params, "format", json!("blocks"));
            let result = call("document.get", params)?;
            let latex: String = result
                .get("blocks")
                .and_then(Value::as_array)
                .map(|blocks| {
                    blocks
                        .iter()
                        .filter_map(|block| block.get("latex").and_then(Value::as_str))
                        .collect()
                })
                .unwrap_or_default();
            Ok(text_antwort(&result, "latex", &latex))
        }
        _ => {
            let mut params = if format == "text" { bereich } else { json!({}) };
            crate::setzen(&mut params, "format", json!(format));
            let result = call("document.get", params)?;
            let inhalt = result
                .get(format)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            Ok(text_antwort(&result, format, &inhalt))
        }
    }
}

/// Antwort mit Kopfzeile + Rohtext; strukturiert nur die Angaben ohne den großen Text.
fn text_antwort(result: &Value, feld: &str, inhalt: &str) -> (String, Value) {
    let (inhalt, gekuerzt) = kuerzen(inhalt, MAX_ANTWORT_ZEICHEN);
    let mut meta = result.clone();
    if let Some(object) = meta.as_object_mut() {
        object.remove(feld);
        object.remove("blocks");
        object.insert("format".into(), json!(feld));
        object.insert("chars".into(), json!(inhalt.chars().count()));
        if gekuerzt {
            object.insert("truncated".into(), json!(true));
            object.insert(
                "hint".into(),
                json!("Antwort gekürzt – bitte mit format=blocks und fromBlock/toBlock in Teilen lesen. / Truncated; read in parts with format=blocks and fromBlock/toBlock."),
            );
        }
    }
    let kopf = format!(
        "revision: {} · mode: {}{}",
        result
            .get("revision")
            .map(Value::to_string)
            .unwrap_or_default(),
        result.get("mode").and_then(Value::as_str).unwrap_or("?"),
        if gekuerzt {
            " · GEKÜRZT/TRUNCATED"
        } else {
            ""
        }
    );
    (format!("{kopf}\n\n{inhalt}"), meta)
}

/// Blockliste kürzen, bis die Antwort unter die Grenze passt.
fn bloecke_kuerzen(result: &mut Value) {
    if kompakt(result).chars().count() <= MAX_ANTWORT_ZEICHEN {
        return;
    }
    let Some(blocks) = result.get_mut("blocks").and_then(Value::as_array_mut) else {
        return;
    };
    let mut summe = 0_usize;
    let mut behalten = 0_usize;
    for block in blocks.iter() {
        let laenge = kompakt(block).chars().count().saturating_add(1);
        if summe.saturating_add(laenge) > MAX_ANTWORT_ZEICHEN.saturating_sub(4_000) {
            break;
        }
        summe = summe.saturating_add(laenge);
        behalten = behalten.saturating_add(1);
    }
    let mut einzelblock: Option<u64> = None;
    if behalten == 0 {
        // Schon der erste Block ist zu groß (Review R10 N10): gekürzt liefern statt gar nicht.
        if let Some(Value::Object(block)) = blocks.first_mut() {
            let rest = MAX_ANTWORT_ZEICHEN.saturating_sub(8_000) / 2;
            for feld in ["latex", "text"] {
                if let Some(Value::String(inhalt)) = block.get_mut(feld) {
                    let (kurz, war_lang) = kuerzen(inhalt, rest);
                    if war_lang {
                        *inhalt = kurz;
                    }
                }
            }
            block.insert("blockTruncated".into(), json!(true));
            einzelblock = block.get("index").and_then(Value::as_u64);
            behalten = 1;
        }
    }
    let gesamt = blocks.len();
    let letzter = blocks
        .get(behalten.saturating_sub(1))
        .and_then(|block| block.get("index"))
        .cloned();
    blocks.truncate(behalten);
    if let Some(object) = result.as_object_mut() {
        object.insert("truncated".into(), json!(true));
        object.insert("returnedBlocks".into(), json!(behalten));
        object.insert(
            "omittedBlocks".into(),
            json!(gesamt.saturating_sub(behalten)),
        );
        let weiter = letzter
            .and_then(|index| index.as_u64())
            .map_or(0, |index| index.saturating_add(1));
        let hinweis = match einzelblock {
            Some(index) => format!(
                "Block {index} ist sehr groß und wurde gekürzt – vollständig mit format=latex, fromBlock={index}, toBlock={index} lesen (Text ab 200 000 Zeichen ebenfalls gekürzt); weiter mit fromBlock = {weiter}. / Block {index} is very large and was truncated; read it with format=latex and fromBlock=toBlock={index}."
            ),
            None => format!(
                "Antwort gekürzt – weiter mit fromBlock = {weiter} . / Truncated; continue with fromBlock after the last returned index."
            ),
        };
        object.insert("hint".into(), json!(hinweis));
    }
}

fn datei_lesen(
    args: &Map<String, Value>,
    call: &dyn Fn(&str, Value) -> Result<Value, RpcError>,
) -> Result<(String, Value), RpcError> {
    let path = str_arg(args, "path").unwrap_or_default();
    if let Some(ext) = binaer_endung(path) {
        // nur Größe/Typ, kein Inhalt
        let listing = call("project.list", json!({ "glob": path, "limit": 1 }))?;
        let size = listing
            .get("files")
            .and_then(Value::as_array)
            .and_then(|files| files.first())
            .and_then(|file| file.get("size"))
            .cloned()
            .unwrap_or(Value::Null);
        let meta = json!({ "path": path, "binary": true, "type": ext, "size": size });
        return Ok((
            format!(
                "Binärdatei ({ext}, {} Bytes) – Inhalt wird nicht als Text geliefert. / Binary file; content not returned.",
                size
            ),
            meta,
        ));
    }
    let mut params = uebernehmen(args, &["path", "offset", "length"]);
    if u64_arg(args, "length").is_none() {
        crate::setzen(&mut params, "length", json!(1_000_000));
    }
    let result = call("project.read", params)?;
    let content = result
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut meta = result.clone();
    if let Some(object) = meta.as_object_mut() {
        object.remove("content");
    }
    if content.contains('\0') {
        if let Some(object) = meta.as_object_mut() {
            object.insert("binary".into(), json!(true));
        }
        return Ok((
            "Die Datei enthält Binärdaten – Inhalt wird nicht als Text geliefert. / Binary content; not returned.".into(),
            meta,
        ));
    }
    let (content, gekuerzt) = kuerzen(content, MAX_ANTWORT_ZEICHEN * 5);
    let kopf = format!(
        "path: {} · size: {} · offset: {} · length: {} · eof: {}{}",
        result.get("path").and_then(Value::as_str).unwrap_or(path),
        result.get("size").map(Value::to_string).unwrap_or_default(),
        result
            .get("offset")
            .map(Value::to_string)
            .unwrap_or_default(),
        result
            .get("length")
            .map(Value::to_string)
            .unwrap_or_default(),
        result.get("eof").map(Value::to_string).unwrap_or_default(),
        if gekuerzt {
            " · GEKÜRZT/TRUNCATED"
        } else {
            ""
        }
    );
    Ok((format!("{kopf}\n\n{content}"), meta))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Host-Attrappe: merkt sich Aufrufe, antwortet aus einer Tabelle.
    type Antwort = Box<dyn Fn(&str, &Value) -> Result<Value, RpcError>>;

    pub struct Attrappe {
        pub aufrufe: RefCell<Vec<(String, Value)>>,
        pub antwort: Antwort,
    }

    impl HostApi for Attrappe {
        fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
            self.aufrufe
                .borrow_mut()
                .push((method.to_string(), params.clone()));
            (self.antwort)(method, &params)
        }
    }

    fn attrappe(antwort: impl Fn(&str, &Value) -> Result<Value, RpcError> + 'static) -> Attrappe {
        Attrappe {
            aufrufe: RefCell::new(Vec::new()),
            antwort: Box::new(antwort),
        }
    }

    #[test]
    fn freigabe_und_einstellungen_sperren() {
        let host = attrappe(|_, _| Ok(json!({})));
        let e = Einstellungen::default();
        let r = ausfuehren(
            "visutex_list_windows",
            &json!({}),
            Zugriff::Ausstehend,
            &e,
            &host,
        );
        assert_eq!(r.code, "NotApproved");
        assert_eq!(r.antwort["isError"], true);
        let r = ausfuehren(
            "visutex_edit_latex",
            &json!({"revision": 1, "oldText": "a", "newText": "b"}),
            Zugriff::NurLesen,
            &e,
            &host,
        );
        assert_eq!(r.code, "ReadOnly");
        assert_eq!(
            ausfuehren("visutex_compile", &json!({}), Zugriff::NurLesen, &e, &host).code,
            "ReadOnly"
        );
        // lesen und zeigen gehen auch bei „Nur lesen“
        assert_eq!(
            ausfuehren(
                "visutex_select",
                &json!({"block": 2}),
                Zugriff::NurLesen,
                &e,
                &host
            )
            .code,
            "ok"
        );
        let r = ausfuehren(
            "visutex_write_project_file",
            &json!({"path": "a.tex", "content": "x"}),
            Zugriff::Voll,
            &e,
            &host,
        );
        assert_eq!(r.code, "Disabled");
        assert!(host
            .aufrufe
            .borrow()
            .iter()
            .all(|(m, _)| m == "selection.set"));
    }

    #[test]
    fn revision_und_fenster_gehen_mit() {
        let host = attrappe(|_, _| Ok(json!({"revision": 8})));
        let r = ausfuehren(
            "visutex_edit_latex",
            &json!({"window": "dok-1", "revision": 7, "oldText": "a", "newText": "b"}),
            Zugriff::Voll,
            &Einstellungen::default(),
            &host,
        );
        assert_eq!(r.code, "ok");
        assert_eq!(r.fenster.as_deref(), Some("dok-1"));
        let aufrufe = host.aufrufe.borrow();
        assert_eq!(aufrufe[0].0, "document.editLatex");
        assert_eq!(
            aufrufe[0].1,
            json!({"window": "dok-1", "revision": 7, "oldText": "a", "newText": "b"})
        );
        assert_eq!(r.antwort["structuredContent"]["revision"], 8);
    }

    #[test]
    fn host_fehler_wird_werkzeugfehler() {
        let host = attrappe(|_, _| {
            Err(RpcError::new(codes::PATH_NOT_ALLOWED, "Pfad außerhalb")
                .with_data(json!({"path": "../x"})))
        });
        let r = ausfuehren(
            "visutex_read_project_file",
            &json!({"path": "../x"}),
            Zugriff::NurLesen,
            &Einstellungen::default(),
            &host,
        );
        assert_eq!(r.code, "PathNotAllowed");
        assert_eq!(r.antwort["isError"], true);
        assert_eq!(
            r.antwort["structuredContent"]["error"]["code"],
            "PathNotAllowed"
        );
        assert_eq!(
            r.antwort["structuredContent"]["error"]["codeNumber"],
            -32017
        );
        assert!(r.antwort["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Projektordners"));
    }

    #[test]
    fn mehrere_fenster_verlangen_angabe() {
        let host = attrappe(|method, _| match method {
            "window.list" => Ok(json!([{"window": "main"}, {"window": "dok-1"}])),
            _ => Ok(json!({})),
        });
        let e = Einstellungen {
            fenster_angeben: true,
            ..Einstellungen::default()
        };
        let r = ausfuehren("visutex_get_document", &json!({}), Zugriff::Voll, &e, &host);
        assert_eq!(r.code, "WindowRequired");
        let host = attrappe(|method, _| match method {
            "window.list" => Ok(json!([{"window": "main"}])),
            _ => Ok(json!({"revision": 1})),
        });
        let r = ausfuehren("visutex_get_document", &json!({}), Zugriff::Voll, &e, &host);
        assert_eq!(r.code, "ok");
        assert_eq!(host.aufrufe.borrow()[1].1["window"], "main");
    }

    #[test]
    fn grosse_antworten_werden_gekuerzt() {
        let gross = "x".repeat(MAX_ANTWORT_ZEICHEN + 10);
        let latex = gross.clone();
        let host =
            attrappe(move |_, _| Ok(json!({"revision": 3, "mode": "visual", "latex": latex})));
        let r = ausfuehren(
            "visutex_get_document",
            &json!({"format": "latex"}),
            Zugriff::NurLesen,
            &Einstellungen::default(),
            &host,
        );
        assert_eq!(r.antwort["structuredContent"]["truncated"], true);
        assert!(r.antwort["structuredContent"].get("latex").is_none());
        let text = r.antwort["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("revision: 3"));
        assert!(text.chars().count() < MAX_ANTWORT_ZEICHEN + 100);

        let block = json!({"index": 0, "latex": "y".repeat(1000)});
        let blocks: Vec<Value> = (0..400)
            .map(|i| {
                let mut b = block.clone();
                b["index"] = json!(i);
                b
            })
            .collect();
        let host = attrappe(move |_, _| Ok(json!({"revision": 3, "blocks": blocks})));
        let r = ausfuehren(
            "visutex_get_document",
            &json!({"format": "blocks"}),
            Zugriff::NurLesen,
            &Einstellungen::default(),
            &host,
        );
        let s = &r.antwort["structuredContent"];
        assert_eq!(s["truncated"], true);
        assert!(s["blocks"].as_array().unwrap().len() < 400);
        assert!(
            r.antwort["content"][0]["text"]
                .as_str()
                .unwrap()
                .chars()
                .count()
                <= MAX_ANTWORT_ZEICHEN
        );
    }

    #[test]
    fn schreiben_aus_sperrt_auch_projektdateien() {
        let host = attrappe(|_, _| Ok(json!({})));
        let e = Einstellungen {
            schreiben: false,
            projektdateien_schreiben: true,
            ..Einstellungen::default()
        };
        let r = ausfuehren(
            "visutex_write_project_file",
            &json!({"path": "a.tex", "content": "x"}),
            Zugriff::Voll,
            &e,
            &host,
        );
        assert_eq!(r.code, "Disabled");
        assert!(host.aufrufe.borrow().is_empty());
    }

    #[test]
    fn grosse_json_antworten_und_riesiger_einzelblock() {
        let viele: Vec<Value> = (0..30_000)
            .map(|i| json!({"path": format!("ordner/datei-{i}.tex"), "size": i}))
            .collect();
        let host = attrappe(move |_, _| Ok(json!({"files": viele.clone()})));
        let r = ausfuehren(
            "visutex_list_project_files",
            &json!({}),
            Zugriff::NurLesen,
            &Einstellungen::default(),
            &host,
        );
        assert_eq!(r.antwort["structuredContent"]["truncated"], true);
        assert!(r.antwort["structuredContent"].get("files").is_none());
        assert!(
            r.antwort["content"][0]["text"]
                .as_str()
                .unwrap()
                .chars()
                .count()
                < MAX_ANTWORT_ZEICHEN + 100
        );

        let riesig = "z".repeat(MAX_ANTWORT_ZEICHEN * 2);
        let host = attrappe(move |_, _| {
            Ok(json!({"revision": 1, "blocks": [
                {"index": 0, "latex": riesig.clone(), "text": riesig.clone()},
                {"index": 1, "latex": "b", "text": "b"}
            ]}))
        });
        let r = ausfuehren(
            "visutex_get_document",
            &json!({"format": "blocks"}),
            Zugriff::NurLesen,
            &Einstellungen::default(),
            &host,
        );
        let s = &r.antwort["structuredContent"];
        assert_eq!(s["blocks"].as_array().unwrap().len(), 1);
        assert_eq!(s["blocks"][0]["blockTruncated"], true);
        assert!(s["hint"].as_str().unwrap().contains("toBlock=0"));
        assert!(
            r.antwort["content"][0]["text"]
                .as_str()
                .unwrap()
                .chars()
                .count()
                <= MAX_ANTWORT_ZEICHEN + 100
        );
    }

    #[test]
    fn binaerdateien_werden_nur_beschrieben() {
        let host = attrappe(|method, _| match method {
            "project.list" => Ok(json!({"files": [{"path": "bild.png", "size": 1234}]})),
            _ => panic!("darf nicht lesen"),
        });
        let r = ausfuehren(
            "visutex_read_project_file",
            &json!({"path": "bild.png"}),
            Zugriff::Voll,
            &Einstellungen::default(),
            &host,
        );
        assert_eq!(r.antwort["structuredContent"]["binary"], true);
        assert_eq!(r.antwort["structuredContent"]["size"], 1234);
    }

    #[test]
    fn einstellungen_aus_werten() {
        let e = Einstellungen::aus_werten(
            &json!({"schreiben": false, "projektdateienSchreiben": true, "fenster": "nachfragen"}),
        );
        assert!(!e.schreiben && e.kompilieren && e.projektdateien_schreiben && e.fenster_angeben);
        assert_eq!(
            Einstellungen::aus_werten(&Value::Null),
            Einstellungen::default()
        );
    }
}
