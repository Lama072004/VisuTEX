//! Glossar (Paket `glossaries`, ohne externes Werkzeug: `\makenoidxglossaries`).
//!
//! Der Editor kennt Einträge nur als Verweis im Text (`glossaryTerm` mit Begriff und
//! Beschreibung); beim Export entstehen daraus `\newglossaryentry` und `\gls`.
//! Dieses Modul liest die Definitionen aus fremden Dokumenten.

use super::import::{read_group, skip_spaces};

/// Befehle, die einen Eintrag im Text verwenden.
pub const USE_COMMANDS: [&str; 6] = ["gls", "Gls", "glspl", "Glspl", "glsdesc", "glssymbol"];

/// Ein Eintrag aus `\newglossaryentry{Schlüssel}{name={…},description={…}}`.
#[derive(Clone, Debug, PartialEq)]
pub struct RawEntry {
    pub key: String,
    pub name: String,
    pub description: String,
    /// `type=symbols`: Eintrag des Symbolverzeichnisses
    pub symbol: bool,
}

/// Alle `\newglossaryentry` aus `source` (Werte unverändert, noch ohne LaTeX-Auflösung).
pub fn raw_entries(source: &str) -> Vec<RawEntry> {
    let command = "\\newglossaryentry{";
    let mut entries = Vec::new();
    let mut offset = 0;
    while let Some(found) = source[offset..].find(command) {
        let start = offset + found;
        offset = start + command.len();
        let Some((key, key_end)) = read_group(source, start + command.len() - 1, b'{', b'}') else {
            continue;
        };
        let at = skip_spaces(source, key_end, true);
        let Some((body, _)) = read_group(source, at, b'{', b'}') else {
            continue;
        };
        entries.push(RawEntry {
            key: key.trim().to_string(),
            name: field(body, "name").unwrap_or_default(),
            description: field(body, "description").unwrap_or_default(),
            symbol: field(body, "type").is_some_and(|value| value == "symbols"),
        });
    }
    entries
}

/// Wert eines Schlüssels aus `name={A},description={B}` (Klammern entfernt).
fn field(body: &str, name: &str) -> Option<String> {
    let bytes = body.as_bytes();
    let mut depth = 0i32;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 1,
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ if depth == 0
                && body[index..].starts_with(name)
                && (index == 0
                    || matches!(bytes[index - 1], b',' | b' ' | b'\n' | b'\t' | b'\r')) =>
            {
                let after = skip_spaces(body, index + name.len(), true);
                if bytes.get(after) == Some(&b'=') {
                    let value = skip_spaces(body, after + 1, true);
                    if bytes.get(value) == Some(&b'{') {
                        return read_group(body, value, b'{', b'}')
                            .map(|(inner, _)| inner.trim().to_string());
                    }
                    let end = body[value..]
                        .find(',')
                        .map_or(body.len(), |comma| value + comma);
                    return Some(body[value..end].trim().to_string());
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::export::{export_document, ExportOptions};
    use crate::core::import::import_latex;
    use crate::core::settings::DocumentSettings;
    use serde_json::{json, Value};

    fn document() -> Value {
        json!({ "type": "doc", "content": [
            { "type": "paragraph", "content": [
                { "type": "text", "text": "Der " },
                { "type": "glossaryTerm", "attrs": { "key": "kernel", "name": "Kernel", "description": "Systemkern", "command": "gls" } },
                { "type": "text", "text": " und " },
                { "type": "glossaryTerm", "attrs": { "key": "kernel", "name": "Kernel", "description": "Systemkern", "command": "Glspl" } }
            ] },
            { "type": "directoryBlock", "attrs": { "kind": "glossary" } }
        ] })
    }

    fn export(doc: &Value) -> crate::core::export::ExportResult {
        let settings = DocumentSettings::default();
        export_document(
            doc,
            &ExportOptions {
                settings: &settings,
                custom_preamble: None,
                addon_preamble: &[],
            },
        )
    }

    #[test]
    fn exports_terms_definitions_and_list() {
        let latex = export(&document()).latex;
        assert!(latex.contains("\\usepackage[toc,nonumberlist]{glossaries}"));
        assert!(latex.contains("\\makenoidxglossaries"));
        // Definition in der Präambel, einmal je Schlüssel
        let definition = "\\newglossaryentry{kernel}{name={Kernel},description={Systemkern}}";
        assert_eq!(latex.matches(definition).count(), 1);
        assert!(latex.find(definition) < latex.find("\\begin{document}"));
        assert!(latex.contains("Der \\gls{kernel} und \\Glspl{kernel}"));
        assert!(latex.contains("\\printnoidxglossary"));
    }

    #[test]
    fn imports_what_it_exported() {
        let latex = export(&document()).latex;
        let imported = import_latex(&latex, &DocumentSettings::default());
        let text = imported.doc.to_string();
        assert!(text.contains("\"glossaryTerm\""), "{text}");
        assert!(text.contains("\"description\":\"Systemkern\""), "{text}");
        assert!(text.contains("\"kind\":\"glossary\""), "{text}");
        assert!(!text.contains("rawLatex"), "{text}");
    }

    #[test]
    fn symbols_get_their_own_list_and_round_trip() {
        let doc = json!({ "type": "doc", "content": [
            { "type": "paragraph", "content": [
                { "type": "text", "text": "Mit " },
                { "type": "glossaryTerm", "attrs": { "key": "omega", "name": "\\omega", "description": "Kreisfrequenz", "command": "gls", "symbol": true } },
                { "type": "text", "text": " und " },
                { "type": "glossaryTerm", "attrs": { "key": "kernel", "name": "Kernel", "description": "Systemkern", "command": "gls" } }
            ] },
            { "type": "directoryBlock", "attrs": { "kind": "glossary" } },
            { "type": "directoryBlock", "attrs": { "kind": "symbols" } }
        ] });
        let latex = export(&doc).latex;
        assert!(
            latex.contains("\\newglossary*{symbols}{Symbolverzeichnis}"),
            "{latex}"
        );
        // das zusätzliche Glossar steht vor \makenoidxglossaries
        assert!(
            latex.find("\\newglossary*").unwrap() < latex.find("\\makenoidxglossaries").unwrap()
        );
        assert!(latex.contains(
            "\\newglossaryentry{omega}{type=symbols,name={$\\omega$},description={Kreisfrequenz}}"
        ));
        assert!(latex.contains("\\printnoidxglossary[type=symbols]"));
        let imported = import_latex(&latex, &DocumentSettings::default());
        let text = imported.doc.to_string();
        assert!(text.contains("\"symbol\":true"), "{text}");
        assert!(text.contains("\"kind\":\"symbols\""), "{text}");
        assert!(text.contains("\"name\":\"\\\\omega\""), "{text}");
        assert!(!text.contains("rawLatex"), "{text}");
    }

    #[test]
    fn unknown_key_stays_raw_latex() {
        let source =
            "\\documentclass{article}\n\\begin{document}\nSiehe \\gls{fehlt}.\n\\end{document}\n";
        let imported = import_latex(source, &DocumentSettings::default());
        assert!(!imported.doc.to_string().contains("glossaryTerm"));
    }

    #[test]
    fn reads_entries_with_braced_and_plain_values() {
        let source = "\\newglossaryentry{latex}{name={\\LaTeX},description={Ein {Satzsystem}}}\n\\newglossaryentry{ohm}{ name=Ohm , description=Einheit}";
        let entries = raw_entries(source);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].key, "latex");
        assert_eq!(entries[0].name, "\\LaTeX");
        assert_eq!(entries[0].description, "Ein {Satzsystem}");
        assert_eq!(entries[1].name, "Ohm");
        assert_eq!(entries[1].description, "Einheit");
    }

    #[test]
    fn reads_symbol_type() {
        let entries = raw_entries(
            "\\newglossaryentry{omega}{type=symbols,name={$\\omega$},description={Kreisfrequenz}}",
        );
        assert!(entries[0].symbol);
        assert_eq!(entries[0].name, "$\\omega$");
    }

    #[test]
    fn ignores_broken_definitions() {
        assert!(raw_entries("\\newglossaryentry{a").is_empty());
        assert!(raw_entries("\\newglossaryentry{a}{name=x").is_empty());
    }
}
