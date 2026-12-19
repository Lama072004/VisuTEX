//! Werkzeuge des MCP-Servers (Plan B.5): Namen, Beschreibungen (Deutsch und Englisch, da Modelle
//! beides verstehen), Eingabeschemata (JSON Schema), Anmerkungen und Art (lesen/ändern …).
//!
//! Die Schemata sind die einzige Quelle für die Prüfung der Argumente ([`pruefen`]): ein kleiner
//! Prüfer für die hier verwendete Teilmenge von JSON Schema (Objekt mit `properties`, `required`,
//! `additionalProperties: false`; Typen `string`/`integer`/`boolean`, `enum`, `minimum`/`maximum`,
//! `minLength`/`maxLength`, `oneOf`).

use crate::mcp::Protokollversion;
use serde_json::{json, Map, Value};

/// Was ein Werkzeug darf – entscheidet über Freigabe („Nur lesen“) und Einstellungen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    /// Liest nur (auch bei „Nur lesen“ erlaubt).
    Lesen,
    /// Setzt nur Auswahl/Schreibmarke (keine Änderung; auch bei „Nur lesen“ erlaubt).
    Auswahl,
    /// Ändert das Dokument (Einstellung `schreiben`).
    Aendern,
    /// Speichert das Dokument (Einstellung `schreiben`).
    Speichern,
    /// Kompiliert (Einstellung `kompilieren`).
    Kompilieren,
    /// Schreibt eine Projektdatei (Einstellung `projektdateienSchreiben`, Vorgabe aus).
    DateiSchreiben,
}

impl Art {
    /// Erlaubt bei Freigabe „Nur lesen“?
    pub fn nur_lesend(self) -> bool {
        matches!(self, Art::Lesen | Art::Auswahl)
    }
}

/// Ein Werkzeug.
pub struct Werkzeug {
    pub name: &'static str,
    pub titel: &'static str,
    pub beschreibung: &'static str,
    pub art: Art,
    /// destructiveHint (nur für ändernde Werkzeuge bedeutsam)
    pub zerstoerend: bool,
    /// idempotentHint
    pub idempotent: bool,
    schema: fn() -> Value,
}

impl Werkzeug {
    pub fn schema(&self) -> Value {
        (self.schema)()
    }

    /// Eintrag für `tools/list` je Protokollversion (`title` ab 2025-06-18, `annotations` ab
    /// 2025-03-26).
    pub fn als_json(&self, version: Protokollversion) -> Value {
        let mut tool = Map::new();
        tool.insert("name".into(), json!(self.name));
        if version.hat_titel() {
            tool.insert("title".into(), json!(self.titel));
        }
        tool.insert("description".into(), json!(self.beschreibung));
        tool.insert("inputSchema".into(), self.schema());
        if version.hat_anmerkungen() {
            let read_only = self.art.nur_lesend();
            let mut hints = Map::new();
            hints.insert("title".into(), json!(self.titel));
            hints.insert("readOnlyHint".into(), json!(read_only));
            if !read_only {
                hints.insert("destructiveHint".into(), json!(self.zerstoerend));
            }
            hints.insert("idempotentHint".into(), json!(self.idempotent));
            hints.insert("openWorldHint".into(), json!(false));
            tool.insert("annotations".into(), Value::Object(hints));
        }
        Value::Object(tool)
    }
}

fn fenster() -> Value {
    json!({
        "type": "string",
        "maxLength": 64,
        "description": "Fenster aus visutex_list_windows; weglassen = aktives Fenster. / Window id from visutex_list_windows; omit for the active window."
    })
}

fn revision() -> Value {
    json!({
        "type": "integer",
        "minimum": 0,
        "description": "Revision aus dem letzten Lesen (visutex_get_document). Hat sich das Dokument inzwischen geändert, wird nichts geändert (RevisionConflict) – dann neu lesen. / Revision from your last read; a stale revision is rejected (RevisionConflict), re-read and retry."
    })
}

fn block_index(beschreibung: &str) -> Value {
    json!({ "type": "integer", "minimum": 0, "description": beschreibung })
}

fn objekt(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

fn s_list_windows() -> Value {
    objekt(json!({}), &[])
}

fn s_get_document() -> Value {
    objekt(
        json!({
            "window": fenster(),
            "format": {
                "type": "string",
                "enum": ["outline", "blocks", "latex", "text"],
                "default": "outline",
                "description": "outline = Gliederung, Blockzahl, Revision (klein, guter Einstieg); blocks = Blockliste mit LaTeX je Block; latex = ganzer Quelltext; text = Klartext. / outline (small, start here), blocks (list with LaTeX per block), latex (full source), text (plain text)."
            },
            "fromBlock": block_index("Erster Block (einschließlich), nur für blocks/latex/text. / First block (inclusive)."),
            "toBlock": block_index("Letzter Block (einschließlich). / Last block (inclusive).")
        }),
        &[],
    )
}

fn s_window_only() -> Value {
    objekt(json!({ "window": fenster() }), &[])
}

fn s_find() -> Value {
    objekt(
        json!({
            "window": fenster(),
            "query": { "type": "string", "minLength": 1, "maxLength": 1000, "description": "Suchtext oder regulärer Ausdruck. / Search text or regular expression." },
            "regex": { "type": "boolean", "default": false, "description": "query ist ein regulärer Ausdruck. / query is a regular expression." },
            "caseSensitive": { "type": "boolean", "default": false },
            "wholeWord": { "type": "boolean", "default": false },
            "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50 }
        }),
        &["query"],
    )
}

fn s_replace_blocks() -> Value {
    objekt(
        json!({
            "window": fenster(),
            "revision": revision(),
            "fromBlock": block_index("Erster zu ersetzender Block. / First block to replace."),
            "toBlock": block_index("Letzter zu ersetzender Block (einschließlich). / Last block to replace (inclusive)."),
            "latex": { "type": "string", "maxLength": 4000000, "description": "Neues LaTeX für diese Blöcke (leer = löschen). / New LaTeX for these blocks (empty = delete)." }
        }),
        &["revision", "fromBlock", "toBlock", "latex"],
    )
}

fn s_insert_blocks() -> Value {
    objekt(
        json!({
            "window": fenster(),
            "revision": revision(),
            "before": {
                "oneOf": [
                    { "type": "integer", "minimum": 0 },
                    { "type": "string", "enum": ["end", "cursor"] }
                ],
                "description": "Blockindex, vor dem eingefügt wird, oder \"end\" bzw. \"cursor\" (hinter dem Block der Schreibmarke). / Block index to insert before, \"end\" or \"cursor\"."
            },
            "latex": { "type": "string", "minLength": 1, "maxLength": 4000000, "description": "Einzufügendes LaTeX (ein oder mehrere Blöcke). / LaTeX to insert (one or more blocks)." }
        }),
        &["revision", "before", "latex"],
    )
}

fn s_delete_blocks() -> Value {
    objekt(
        json!({
            "window": fenster(),
            "revision": revision(),
            "fromBlock": block_index("Erster zu löschender Block. / First block to delete."),
            "toBlock": block_index("Letzter zu löschender Block (einschließlich). / Last block to delete (inclusive).")
        }),
        &["revision", "fromBlock", "toBlock"],
    )
}

fn s_edit_latex() -> Value {
    objekt(
        json!({
            "window": fenster(),
            "revision": revision(),
            "oldText": { "type": "string", "minLength": 1, "maxLength": 4000000, "description": "Genau einmal vorkommender Ausschnitt des aktuellen LaTeX (zeichengenau). / Exact snippet of the current LaTeX that occurs exactly once." },
            "newText": { "type": "string", "maxLength": 4000000, "description": "Ersatz. / Replacement." }
        }),
        &["revision", "oldText", "newText"],
    )
}

fn s_replace_text() -> Value {
    objekt(
        json!({
            "window": fenster(),
            "revision": revision(),
            "query": { "type": "string", "minLength": 1, "maxLength": 1000 },
            "replacement": { "type": "string", "maxLength": 100000 },
            "regex": { "type": "boolean", "default": false },
            "caseSensitive": { "type": "boolean", "default": false },
            "wholeWord": { "type": "boolean", "default": false },
            "all": { "type": "boolean", "default": false, "description": "Alle Treffer statt nur des ersten; bei vielen Treffern bestätigt der Nutzer eine Vorschau. / Replace all matches; with many matches the user confirms a preview." }
        }),
        &["revision", "query", "replacement"],
    )
}

fn s_select() -> Value {
    objekt(
        json!({
            "window": fenster(),
            "block": block_index("Block (visuelle Ansicht). / Block index (visual view)."),
            "offset": { "type": "integer", "minimum": 0, "default": 0, "description": "Zeichen im Klartext des Blocks. / Character offset in the block's plain text." },
            "line": { "type": "integer", "minimum": 1, "description": "Zeile (Code-Ansicht, statt block). / Line (code view, instead of block)." },
            "column": { "type": "integer", "minimum": 1, "default": 1 }
        }),
        &[],
    )
}

fn s_list_project_files() -> Value {
    objekt(
        json!({
            "window": fenster(),
            "glob": { "type": "string", "maxLength": 200, "description": "Muster wie **/*.tex (optional). / Pattern such as **/*.tex." },
            "limit": { "type": "integer", "minimum": 1, "maximum": 5000, "default": 1000 }
        }),
        &[],
    )
}

fn s_read_project_file() -> Value {
    objekt(
        json!({
            "window": fenster(),
            "path": { "type": "string", "minLength": 1, "maxLength": 1024, "description": "Pfad relativ zum Projektordner. / Path relative to the project folder." },
            "offset": { "type": "integer", "minimum": 0, "description": "Byte-Versatz für Teillesen. / Byte offset for partial reads." },
            "length": { "type": "integer", "minimum": 1, "maximum": 1000000, "description": "Höchstens so viele Bytes. / At most this many bytes." }
        }),
        &["path"],
    )
}

fn s_write_project_file() -> Value {
    objekt(
        json!({
            "window": fenster(),
            "path": { "type": "string", "minLength": 1, "maxLength": 1024, "description": "Pfad relativ zum Projektordner (nicht das geöffnete Hauptdokument). / Path relative to the project folder (not the open main document)." },
            "content": { "type": "string", "maxLength": 5000000, "description": "Neuer Inhalt (UTF-8-Text). / New content (UTF-8 text)." }
        }),
        &["path", "content"],
    )
}

/// Alle Werkzeuge (Reihenfolge = `tools/list`).
pub static WERKZEUGE: &[Werkzeug] = &[
    Werkzeug {
        name: "visutex_list_windows",
        titel: "Fenster auflisten",
        beschreibung: "Listet die offenen VisuTeX-Dokumentfenster (Kennung, Titel, Pfad, Ansicht visuell/Code, ungespeichert?). Die Kennung kann als window an alle anderen Werkzeuge gehen. / Lists open VisuTeX document windows; pass the id as window to other tools.",
        art: Art::Lesen,
        zerstoerend: false,
        idempotent: true,
        schema: s_list_windows,
    },
    Werkzeug {
        name: "visutex_get_document",
        titel: "Dokument lesen",
        beschreibung: "Liest das Dokument. Einstieg mit format=outline (Gliederung, Blockzahl, revision). Das Dokument besteht aus nummerierten Blöcken (Absatz, Überschrift, Formel, Tabelle …, Index ab 0); format=blocks liefert je Block Typ, Klartext und exaktes LaTeX, mit fromBlock/toBlock auch in Teilen. Die revision braucht jedes ändernde Werkzeug. Sehr große Antworten werden gekürzt – dann in Teilen lesen. / Reads the document. Start with format=outline. The document is a list of numbered blocks; format=blocks returns type, plain text and exact LaTeX per block (use fromBlock/toBlock for parts). Every editing tool needs the revision.",
        art: Art::Lesen,
        zerstoerend: false,
        idempotent: true,
        schema: s_get_document,
    },
    Werkzeug {
        name: "visutex_get_selection",
        titel: "Auswahl lesen",
        beschreibung: "Liefert die Markierung bzw. Schreibmarke des Nutzers (Klartext, LaTeX, Position, revision). / Returns the user's selection or cursor (text, LaTeX, position, revision).",
        art: Art::Lesen,
        zerstoerend: false,
        idempotent: true,
        schema: s_window_only,
    },
    Werkzeug {
        name: "visutex_find",
        titel: "Suchen",
        beschreibung: "Sucht wie die Suchleiste: visuell im Klartext der Blöcke (Treffer mit Block und Versatz), in der Code-Ansicht im Quelltext (Zeile/Spalte). / Searches like the search bar (visual view: block text; code view: source).",
        art: Art::Lesen,
        zerstoerend: false,
        idempotent: true,
        schema: s_find,
    },
    Werkzeug {
        name: "visutex_replace_blocks",
        titel: "Blöcke ersetzen",
        beschreibung: "Ersetzt die Blöcke fromBlock bis toBlock durch neues LaTeX (wird wie beim Öffnen in Blöcke umgesetzt; andere Blöcke bleiben unberührt). Nur in der visuellen Ansicht – in der Code-Ansicht visutex_edit_latex verwenden. Ein Undo-Schritt: der Nutzer kann mit Strg+Z zurücknehmen. Liefert die neue revision. / Replaces blocks fromBlock..toBlock with new LaTeX (visual view only; use visutex_edit_latex in code view). One undo step (Ctrl+Z). Returns the new revision.",
        art: Art::Aendern,
        zerstoerend: true,
        idempotent: false,
        schema: s_replace_blocks,
    },
    Werkzeug {
        name: "visutex_insert_blocks",
        titel: "Blöcke einfügen",
        beschreibung: "Fügt neue Blöcke aus LaTeX vor einem Block, am Ende (\"end\") oder an der Schreibmarke (\"cursor\") ein. Nur in der visuellen Ansicht. Ein Undo-Schritt (Strg+Z). / Inserts blocks from LaTeX before a block, at the end or at the cursor (visual view only). One undo step.",
        art: Art::Aendern,
        zerstoerend: false,
        idempotent: false,
        schema: s_insert_blocks,
    },
    Werkzeug {
        name: "visutex_delete_blocks",
        titel: "Blöcke löschen",
        beschreibung: "Löscht die Blöcke fromBlock bis toBlock (visuelle Ansicht). Ein Undo-Schritt (Strg+Z). / Deletes blocks fromBlock..toBlock (visual view). One undo step.",
        art: Art::Aendern,
        zerstoerend: true,
        idempotent: false,
        schema: s_delete_blocks,
    },
    Werkzeug {
        name: "visutex_edit_latex",
        titel: "LaTeX gezielt ändern",
        beschreibung: "Hauptwerkzeug für gezielte Änderungen in beiden Ansichten: ersetzt oldText (muss im aktuellen LaTeX genau einmal vorkommen, zeichengenau – sonst NotFound/Ambiguous, dann mehr Kontext angeben) durch newText. In der visuellen Ansicht muss die Stelle innerhalb eines Blocks liegen (nicht über Blockgrenzen, nicht in der Präambel). Ein Undo-Schritt (Strg+Z). / Main editing tool for both views: replaces oldText (must occur exactly once in the current LaTeX) with newText. In the visual view the snippet must lie within one block. One undo step (Ctrl+Z).",
        art: Art::Aendern,
        zerstoerend: true,
        idempotent: false,
        schema: s_edit_latex,
    },
    Werkzeug {
        name: "visutex_replace_text",
        titel: "Text ersetzen",
        beschreibung: "Suchen und Ersetzen wie die Suchleiste (visuell nur im Fließtext, nicht in Formeln/Rohblöcken). Mit all=true alle Treffer; bei vielen Treffern bestätigt der Nutzer eine Vorschau (Ablehnen = UserDeclined). Ein Undo-Schritt. / Find and replace like the search bar; with all=true the user may confirm a preview. One undo step.",
        art: Art::Aendern,
        zerstoerend: true,
        idempotent: false,
        schema: s_replace_text,
    },
    Werkzeug {
        name: "visutex_select",
        titel: "Stelle zeigen",
        beschreibung: "Setzt die Schreibmarke und zeigt dem Nutzer die Stelle (visuell: block + offset; Code-Ansicht: line + column). Ändert nichts. / Moves the cursor and scrolls there to show the user (visual: block + offset; code view: line + column). Changes nothing.",
        art: Art::Auswahl,
        zerstoerend: false,
        idempotent: true,
        schema: s_select,
    },
    Werkzeug {
        name: "visutex_compile",
        titel: "Kompilieren",
        beschreibung: "Kompiliert das Dokument wie der Knopf in VisuTeX (PDF-Vorschau aktualisiert sich) und liefert ok, Dauer und Meldungen mit Alltagstext. / Compiles like the VisuTeX button and returns ok, duration and messages.",
        art: Art::Kompilieren,
        zerstoerend: false,
        idempotent: true,
        schema: s_window_only,
    },
    Werkzeug {
        name: "visutex_get_compile_messages",
        titel: "Kompiliermeldungen",
        beschreibung: "Meldungen des letzten Kompilierlaufs (Schwere, Text, Alltagstext, Datei, Zeile). / Messages of the last compile run.",
        art: Art::Lesen,
        zerstoerend: false,
        idempotent: true,
        schema: s_window_only,
    },
    Werkzeug {
        name: "visutex_list_project_files",
        titel: "Projektdateien auflisten",
        beschreibung: "Listet die Dateien im Projektordner des Dokuments (relativ, ohne versteckte). Ungespeicherte Dokumente haben keinen Projektordner. / Lists files in the document's project folder (relative paths).",
        art: Art::Lesen,
        zerstoerend: false,
        idempotent: true,
        schema: s_list_project_files,
    },
    Werkzeug {
        name: "visutex_read_project_file",
        titel: "Projektdatei lesen",
        beschreibung: "Liest eine Textdatei im Projektordner (Pfad relativ, kein .., keine absoluten Pfade – sonst PathNotAllowed). Binärdateien werden nur beschrieben. Große Dateien mit offset/length in Teilen lesen. / Reads a text file inside the project folder (relative path only). Binary files are only described.",
        art: Art::Lesen,
        zerstoerend: false,
        idempotent: true,
        schema: s_read_project_file,
    },
    Werkzeug {
        name: "visutex_write_project_file",
        titel: "Projektdatei schreiben",
        beschreibung: "Schreibt eine Textdatei im Projektordner (z. B. Kapitel, .bib). Nicht für das geöffnete Hauptdokument – das mit den Dokument-Werkzeugen ändern. Standardmäßig ausgeschaltet (Einstellung des Add-ons). / Writes a text file inside the project folder (not the open main document). Disabled by default.",
        art: Art::DateiSchreiben,
        zerstoerend: true,
        idempotent: true,
        schema: s_write_project_file,
    },
    Werkzeug {
        name: "visutex_save_document",
        titel: "Dokument speichern",
        beschreibung: "Speichert das Dokument wie Strg+S (bei einem neuen Dokument entscheidet der Nutzer im Dialog „Speichern unter“). / Saves the document like Ctrl+S.",
        art: Art::Speichern,
        zerstoerend: false,
        idempotent: true,
        schema: s_window_only,
    },
];

/// Werkzeug nach Namen.
pub fn finden(name: &str) -> Option<&'static Werkzeug> {
    WERKZEUGE.iter().find(|tool| tool.name == name)
}

/// Ergebnis von `tools/list`.
pub fn liste(version: Protokollversion) -> Value {
    let tools: Vec<Value> = WERKZEUGE
        .iter()
        .map(|tool| tool.als_json(version))
        .collect();
    json!({ "tools": tools })
}

/// Argumente gegen das Schema des Werkzeugs prüfen; Ergebnis: die Argumente als Objekt
/// (`null`/fehlend = leeres Objekt) oder eine Meldung für das Modell.
pub fn pruefen(tool: &Werkzeug, arguments: &Value) -> Result<Map<String, Value>, String> {
    let object = match arguments {
        Value::Null => Map::new(),
        Value::Object(object) => object.clone(),
        _ => return Err("„arguments“ muss ein Objekt sein. / arguments must be an object.".into()),
    };
    let schema = tool.schema();
    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for key in object.keys() {
        if !properties.contains_key(key) {
            let bekannt: Vec<&str> = properties.keys().map(String::as_str).collect();
            return Err(format!(
                "Unbekanntes Argument „{}“ (erlaubt: {}). / Unknown argument.",
                crate::einzeilig(key, 40),
                if bekannt.is_empty() {
                    "keine".to_string()
                } else {
                    bekannt.join(", ")
                }
            ));
        }
    }
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        for key in required.iter().filter_map(Value::as_str) {
            if !object.contains_key(key) {
                return Err(format!(
                    "Pflichtargument „{key}“ fehlt. / Missing required argument „{key}“."
                ));
            }
        }
    }
    for (key, value) in &object {
        if let Some(rule) = properties.get(key) {
            wert_pruefen(key, rule, value)?;
        }
    }
    Ok(object)
}

fn typ_passt(rule: &Value, value: &Value) -> Result<(), String> {
    match rule.get("type").and_then(Value::as_str) {
        Some("string") if !value.is_string() => Err("einen Text".into()),
        Some("integer") if !(value.is_u64() || value.is_i64()) => Err("eine ganze Zahl".into()),
        Some("boolean") if !value.is_boolean() => Err("true oder false".into()),
        _ => Ok(()),
    }
}

fn wert_pruefen(key: &str, rule: &Value, value: &Value) -> Result<(), String> {
    if let Some(choices) = rule.get("oneOf").and_then(Value::as_array) {
        if choices
            .iter()
            .any(|choice| wert_pruefen(key, choice, value).is_ok())
        {
            return Ok(());
        }
        return Err(format!(
            "„{key}“ hat keine der erlaubten Formen. / Invalid value for „{key}“."
        ));
    }
    typ_passt(rule, value)
        .map_err(|erwartet| format!("„{key}“ erwartet {erwartet}. / Wrong type for „{key}“."))?;
    if let Some(allowed) = rule.get("enum").and_then(Value::as_array) {
        if !allowed.contains(value) {
            let names: Vec<String> = allowed.iter().map(Value::to_string).collect();
            return Err(format!(
                "„{key}“ muss einer dieser Werte sein: {}. / Allowed: {}.",
                names.join(", "),
                names.join(", ")
            ));
        }
    }
    if let Some(number) = value
        .as_i64()
        .or_else(|| value.as_u64().map(|n| i64::try_from(n).unwrap_or(i64::MAX)))
    {
        if let Some(min) = rule.get("minimum").and_then(Value::as_i64) {
            if number < min {
                return Err(format!(
                    "„{key}“ muss mindestens {min} sein. / „{key}“ must be ≥ {min}."
                ));
            }
        }
        if let Some(max) = rule.get("maximum").and_then(Value::as_i64) {
            if number > max {
                return Err(format!(
                    "„{key}“ darf höchstens {max} sein. / „{key}“ must be ≤ {max}."
                ));
            }
        }
    }
    if let Some(text) = value.as_str() {
        let length = text.chars().count() as u64;
        if let Some(min) = rule.get("minLength").and_then(Value::as_u64) {
            if length < min {
                return Err(format!(
                    "„{key}“ ist zu kurz (mindestens {min} Zeichen). / „{key}“ is too short."
                ));
            }
        }
        if let Some(max) = rule.get("maxLength").and_then(Value::as_u64) {
            if length > max {
                return Err(format!(
                    "„{key}“ ist zu lang (höchstens {max} Zeichen). / „{key}“ is too long (max {max})."
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namen_eindeutig_und_schemata_wohlgeformt() {
        let mut names: Vec<&str> = WERKZEUGE.iter().map(|tool| tool.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), WERKZEUGE.len());
        assert_eq!(WERKZEUGE.len(), 16);
        for tool in WERKZEUGE {
            assert!(tool.name.starts_with("visutex_"));
            let schema = tool.schema();
            assert_eq!(schema["type"], "object");
            assert_eq!(schema["additionalProperties"], false);
            let properties = schema["properties"].as_object().unwrap();
            for key in schema["required"].as_array().unwrap() {
                assert!(
                    properties.contains_key(key.as_str().unwrap()),
                    "{}",
                    tool.name
                );
            }
            // ändernde Werkzeuge verlangen die Revision (Plan B.5)
            if tool.art == Art::Aendern {
                assert!(schema["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("revision")));
            }
        }
    }

    #[test]
    fn pruefer_meldet_fehler_verstaendlich() {
        let tool = finden("visutex_edit_latex").unwrap();
        assert!(pruefen(tool, &json!({"revision": 1, "oldText": "a", "newText": ""})).is_ok());
        assert!(pruefen(tool, &json!({"revision": 1, "oldText": "a"}))
            .unwrap_err()
            .contains("newText"));
        assert!(pruefen(
            tool,
            &json!({"revision": -1, "oldText": "a", "newText": ""})
        )
        .unwrap_err()
        .contains("mindestens"));
        assert!(
            pruefen(tool, &json!({"revision": 1, "oldText": "", "newText": ""}))
                .unwrap_err()
                .contains("zu kurz")
        );
        assert!(pruefen(
            tool,
            &json!({"revision": 1, "oldText": "a", "newText": "", "x": 1})
        )
        .unwrap_err()
        .contains("Unbekanntes Argument"));
        assert!(pruefen(tool, &json!([1])).is_err());

        let insert = finden("visutex_insert_blocks").unwrap();
        for before in [json!(0), json!("end"), json!("cursor")] {
            assert!(pruefen(
                insert,
                &json!({"revision": 1, "before": before, "latex": "x"})
            )
            .is_ok());
        }
        assert!(pruefen(
            insert,
            &json!({"revision": 1, "before": "mitte", "latex": "x"})
        )
        .is_err());

        let get = finden("visutex_get_document").unwrap();
        assert!(pruefen(get, &Value::Null).is_ok());
        assert!(pruefen(get, &json!({"format": "pdf"})).is_err());
        let read = finden("visutex_read_project_file").unwrap();
        assert!(pruefen(read, &json!({"path": "a.tex", "length": 1000001})).is_err());
    }

    #[test]
    fn versionen_steuern_titel_und_anmerkungen() {
        let alt = liste(Protokollversion::V2024_11_05);
        assert!(alt["tools"][0].get("annotations").is_none());
        assert!(alt["tools"][0].get("title").is_none());
        let mittel = liste(Protokollversion::V2025_03_26);
        assert!(mittel["tools"][0].get("annotations").is_some());
        assert!(mittel["tools"][0].get("title").is_none());
        let neu = liste(Protokollversion::V2025_06_18);
        assert_eq!(neu["tools"][0]["title"], "Fenster auflisten");
        assert_eq!(neu["tools"][0]["annotations"]["readOnlyHint"], true);
        let edit = neu["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "visutex_edit_latex")
            .unwrap();
        assert_eq!(edit["annotations"]["readOnlyHint"], false);
        assert_eq!(edit["annotations"]["destructiveHint"], true);
    }
}
