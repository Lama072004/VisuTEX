//! Serienbriefe: ein Dokument mit Platzhaltern `{{Spalte}}` wird für jede Zeile einer CSV-/Excel-
//! Datei gefüllt und als eigenes PDF gesetzt (erste Zeile der Datei: Spaltennamen).
//!
//! Ein Platzhalter muss in einem Stück stehen (gleiche Formatierung); ersetzt wird in Texten und
//! Textfeldern der Knoten sowie in den Dokumentangaben (Titel, Autor …).

use crate::compile::{self, CompileRequest};
use crate::core::daten::{self, DataLink, FileKind};
use crate::core::export::{export_document, ExportOptions};
use crate::core::settings::DocumentSettings;
use crate::texbundle::BundleConfig;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// Höchstzahl erzeugter Dokumente.
pub const MAX_DOCUMENTS: usize = 500;

pub type Row = HashMap<String, String>;

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialResult {
    pub written: usize,
    /// „Zeile 3: Meldung“
    pub failed: Vec<String>,
    pub cancelled: bool,
}

/// Spalten und Datenzeilen der Datei (erstes Blatt).
pub fn read_table(path: &Path, language: &str) -> Result<(Vec<String>, Vec<Row>), String> {
    let kind = FileKind::from_path(&path.to_string_lossy())?;
    let bytes = crate::pathguard::read_limited(path, daten::MAX_FILE)?;
    let sheets = daten::read(&bytes, kind)?;
    let table = daten::extract(&sheets, &DataLink::default(), language)?.rows;
    let mut lines = table.into_iter();
    let header: Vec<String> = lines
        .next()
        .ok_or("Die Datei enthält keine Zeilen.")?
        .iter()
        .map(|name| name.trim().to_string())
        .collect();
    let rows: Vec<Row> = lines
        .filter(|line| line.iter().any(|cell| !cell.trim().is_empty()))
        .map(|line| header.iter().cloned().zip(line).collect())
        .collect();
    if rows.is_empty() {
        return Err("Unter der Kopfzeile stehen keine Daten.".into());
    }
    if rows.len() > MAX_DOCUMENTS {
        return Err(format!(
            "Höchstens {MAX_DOCUMENTS} Dokumente je Durchlauf (die Datei hat {}).",
            rows.len()
        ));
    }
    Ok((header, rows))
}

fn replace(text: &str, row: &Row) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(length) = rest[start + 2..].find("}}") else {
            break;
        };
        let name = rest[start + 2..start + 2 + length].trim();
        out.push_str(&rest[..start]);
        match row.get(name) {
            Some(value) => out.push_str(value),
            // unbekannter Name: stehen lassen
            None => out.push_str(&rest[start..start + 4 + length]),
        }
        rest = &rest[start + 4 + length..];
    }
    out.push_str(rest);
    out
}

/// Kopie mit eingesetzten Werten; Bilddaten und Vorschauen bleiben unberührt.
pub fn fill(value: &Value, row: &Row) -> Value {
    match value {
        Value::String(text) => Value::String(replace(text, row)),
        Value::Array(items) => Value::Array(items.iter().map(|item| fill(item, row)).collect()),
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(key, item)| {
                    let keep = matches!(
                        key.as_str(),
                        "type" | "src" | "preview" | "previewCode" | "logoSrc" | "sourceLatex"
                    );
                    let item = if keep { item.clone() } else { fill(item, row) };
                    (key.clone(), item)
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Platzhalternamen eines Dokuments.
#[derive(Debug, Default)]
pub struct Placeholders {
    /// aus Texten und Textfeldern: müssen als Spalte vorhanden sein
    pub text: BTreeSet<String>,
    /// aus LaTeX- und Quelltext: `{{…}}` ist dort meist gewöhnliche Klammerung (`x^{{2}}`),
    /// ersetzt werden deshalb nur bekannte Spalten
    pub code: BTreeSet<String>,
}

impl Placeholders {
    /// Namen aus Texten, die in `header` fehlen.
    fn missing<'a>(&'a self, header: &[String]) -> Vec<&'a str> {
        self.text
            .iter()
            .filter(|name| !header.contains(name))
            .map(String::as_str)
            .collect()
    }

    /// Wird mindestens eine Stelle ersetzt (oder als fehlend gemeldet)?
    fn is_used(&self, header: &[String]) -> bool {
        !self.text.is_empty() || self.code.iter().any(|name| header.contains(name))
    }

    /// Sammelt alle Platzhalter in `value`.
    pub fn collect(&mut self, value: &Value) {
        match value {
            Value::Array(items) => items.iter().for_each(|item| self.collect(item)),
            Value::Object(object) => {
                let is_code_block = object.get("type").and_then(Value::as_str) == Some("codeBlock");
                for (key, item) in object {
                    match key.as_str() {
                        "sourceLatex" => {}
                        "latex" | "code" => placeholders(item, &mut self.code),
                        "content" if is_code_block => placeholders(item, &mut self.code),
                        _ => self.collect(item),
                    }
                }
            }
            other => placeholders(other, &mut self.text),
        }
    }
}

/// Alle Platzhalternamen eines Werts.
fn placeholders(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => {
            let mut rest = text.as_str();
            while let Some(start) = rest.find("{{") {
                let Some(length) = rest[start + 2..].find("}}") else {
                    break;
                };
                let name = rest[start + 2..start + 2 + length].trim();
                if !name.is_empty() && !name.contains(['{', '}', '\n']) {
                    found.insert(name.to_string());
                }
                rest = &rest[start + 4 + length..];
            }
        }
        Value::Array(items) => items.iter().for_each(|item| placeholders(item, found)),
        Value::Object(object) => object
            .iter()
            .filter(|(key, _)| key.as_str() != "sourceLatex")
            .for_each(|(_, item)| placeholders(item, found)),
        _ => {}
    }
}

/// Dateiname aus laufender Nummer und erster Spalte, ohne Sonderzeichen.
pub fn file_name(header: &[String], row: &Row, index: usize) -> String {
    let first = header
        .first()
        .and_then(|name| row.get(name))
        .map(String::as_str)
        .unwrap_or("");
    let stem = if first.trim().is_empty() {
        "dokument".to_string()
    } else {
        crate::images::sanitize_stem(first)
    };
    format!("{:03}-{stem}.pdf", index + 1)
}

pub struct SerialInput<'a> {
    pub document: &'a Value,
    pub settings: &'a Value,
    pub custom_preamble: Option<&'a str>,
    pub addon_preamble: &'a [String],
    pub project_root: Option<&'a Path>,
    pub data: &'a Path,
    pub folder: &'a Path,
}

/// Setzt je Zeile ein PDF in `folder`. `step(fertig, gesamt)` liefert `false` zum Abbrechen.
pub fn run(
    input: &SerialInput,
    config: &BundleConfig,
    search: &[PathBuf],
    step: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<SerialResult, String> {
    let language = DocumentSettings::from_value(input.settings).language;
    let (header, rows) = read_table(input.data, &language)?;
    let mut used = Placeholders::default();
    used.collect(input.document);
    used.collect(input.settings);
    if !used.is_used(&header) {
        return Err("Das Dokument enthält keine Platzhalter wie {{Name}}.".into());
    }
    let missing = used.missing(&header);
    if !missing.is_empty() {
        return Err(format!(
            "Diese Platzhalter fehlen als Spalte in der Datei: {}",
            missing.join(", ")
        ));
    }
    std::fs::create_dir_all(input.folder)
        .map_err(|error| format!("Zielordner nicht verfügbar: {error}"))?;
    let mut result = SerialResult::default();
    for (index, row) in rows.iter().enumerate() {
        if !step(index, rows.len()) {
            result.cancelled = true;
            break;
        }
        let document = fill(input.document, row);
        let settings = DocumentSettings::from_value(&fill(input.settings, row));
        let exported = export_document(
            &document,
            &ExportOptions {
                settings: &settings,
                custom_preamble: input.custom_preamble,
                addon_preamble: input.addon_preamble,
            },
        );
        if let Some(root) = input.project_root {
            crate::files::write_assets(root, &exported.assets)?;
        }
        let compiled = compile::compile(
            CompileRequest {
                latex: format!(
                    "{}{}",
                    crate::fonts::hint_prefix(&exported.latex),
                    exported.latex
                ),
                project_root: input.project_root.map(Path::to_path_buf),
                extra_search_paths: search.to_vec(),
            },
            config,
            &mut |_| {},
        );
        match compiled {
            Ok(output) => {
                let target = input.folder.join(file_name(&header, row, index));
                crate::files::write_bytes_atomic(&target, &output.pdf)?;
                result.written += 1;
            }
            Err(failure) => result
                .failed
                .push(format!("Zeile {}: {}", index + 2, failure.message)),
        }
    }
    step(rows.len(), rows.len());
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row() -> Row {
        [("Name", "Erika"), ("Note", "1,3")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn fills_texts_and_keeps_images_and_unknown_names() {
        let document = json!({ "type": "doc", "content": [
            { "type": "paragraph", "content": [{ "type": "text", "text": "Hallo {{ Name }}, Note {{Note}} {{x}} {{" }] },
            { "type": "image", "attrs": { "src": "data:{{Name}}", "caption": "für {{Name}}" } }
        ] });
        let filled = fill(&document, &row());
        assert_eq!(
            filled["content"][0]["content"][0]["text"],
            "Hallo Erika, Note 1,3 {{x}} {{"
        );
        assert_eq!(filled["content"][1]["attrs"]["src"], "data:{{Name}}");
        assert_eq!(filled["content"][1]["attrs"]["caption"], "für Erika");
        let mut names = Placeholders::default();
        names.collect(&document);
        let header = ["Name".to_string(), "Note".to_string()];
        assert!(names.text.contains("Name") && names.text.contains("Note"));
        assert_eq!(names.missing(&header), ["x"]);
    }

    #[test]
    fn double_braces_in_formulas_and_code_are_no_missing_columns() {
        let header = ["Name".to_string(), "Note".to_string()];
        let document = json!({ "type": "doc", "content": [
            { "type": "paragraph", "content": [
                { "type": "text", "text": "Hallo {{Name}}" },
                { "type": "inlineMath", "attrs": { "latex": "x^{{2}} = {{Note}}" } }
            ] },
            { "type": "tikzBlock", "attrs": { "code": "\\node {{A}};" } },
            { "type": "codeBlock", "content": [{ "type": "text", "text": "{{ item }}" }] }
        ] });
        let mut names = Placeholders::default();
        names.collect(&document);
        assert!(names.missing(&header).is_empty(), "{names:?}");
        // bekannte Spalten werden auch in Formeln eingesetzt, der Rest bleibt stehen
        let filled = fill(&document, &row());
        assert_eq!(
            filled["content"][0]["content"][1]["attrs"]["latex"],
            "x^{{2}} = 1,3"
        );
        assert_eq!(filled["content"][1]["attrs"]["code"], "\\node {{A}};");
        // nur Klammern in Formeln: kein Serienbrief
        let mut only_math = Placeholders::default();
        only_math.collect(&json!({ "attrs": { "latex": "x^{{2}}" } }));
        assert!(!only_math.is_used(&header));
        assert!(names.is_used(&header));
    }

    #[test]
    fn reads_tables_and_builds_safe_file_names() {
        let folder = std::env::temp_dir().join(format!("visutex-serie-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("Ordner");
        let path = folder.join("liste.csv");
        std::fs::write(&path, "Name;Note\nErika M./Ä;1,3\n;\nMax;2,0\n").expect("CSV");
        let (header, rows) = read_table(&path, "ngerman").expect("Tabelle");
        assert_eq!(header, ["Name", "Note"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(file_name(&header, &rows[0], 0), "001-Erika-M-Ae.pdf");
        assert_eq!(rows[1]["Note"], "2,0");
        std::fs::write(&path, "Name\n").expect("CSV");
        assert!(read_table(&path, "ngerman").is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
