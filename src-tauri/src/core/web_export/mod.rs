//! Export nach HTML, Markdown und EPUB direkt aus dem Dokument-JSON.
//!
//! Formeln kommen für HTML/EPUB als MathML von der Oberfläche (KaTeX ist dort mitgeliefert),
//! in Markdown bleiben sie TeX (`$…$`). Zeichnungen erscheinen als ihr Vorschaubild. Nummern,
//! Querverweise und Zitate werden hier aufgelöst.

pub mod epub;
pub mod html;
pub mod markdown;

use super::bibtex::BibEntry;
use super::export::{attr_str, children, node_type, text_content};
use super::settings::DocumentSettings;
use serde_json::Value;
use std::collections::HashMap;

/// Alles, was der Export außer dem Dokument braucht.
pub struct Source<'a> {
    pub document: &'a Value,
    pub settings: &'a DocumentSettings,
    pub bibliography: &'a [BibEntry],
    /// LaTeX einer Formel → MathML (fehlt sie, bleibt der TeX-Code stehen)
    pub math: &'a HashMap<String, String>,
    /// Bilddatei des Projekts (MIME, Inhalt)
    pub image: &'a dyn Fn(&str) -> Option<(String, Vec<u8>)>,
}

/// Nummern, Sprungziele und Zitate des Dokuments (erster Durchlauf).
#[derive(Default)]
pub struct Index {
    /// Label → angezeigte Nummer
    pub labels: HashMap<String, String>,
    /// Überschriften in Reihenfolge: (Ebene, Nummer, Text, Anker)
    pub headings: Vec<(u8, String, String, String)>,
    /// zitierte Schlüssel in Reihenfolge des ersten Vorkommens
    pub cited: Vec<String>,
}

pub fn heading_level(node: &Value) -> u8 {
    node.get("attrs")
        .and_then(|attrs| attrs.get("level"))
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .clamp(1, 6) as u8
}

fn is_numbered(node: &Value) -> bool {
    node.get("attrs")
        .and_then(|attrs| attrs.get("numbered"))
        .is_none_or(|value| value != &Value::Bool(false) && value != "false")
}

/// Sprungziel: nur Zeichen, die in HTML-Kennungen und Markdown-Ankern unproblematisch sind.
pub fn anchor(text: &str) -> String {
    let mut out: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while out.contains("--") {
        out = out.replace("--", "-");
    }
    out.trim_matches('-').to_string()
}

impl Index {
    pub fn build(document: &Value) -> Self {
        let mut index = Index::default();
        let mut counters = [0u32; 6];
        let (mut figures, mut tables, mut equations) = (0u32, 0u32, 0u32);
        let mut appendix = false;
        fn walk(node: &Value, visit: &mut dyn FnMut(&Value)) {
            visit(node);
            for child in children(node) {
                walk(child, visit);
            }
        }
        walk(document, &mut |node| {
            let label = attr_str(node, "label");
            let number = match node_type(node) {
                "appendixMarker" => {
                    appendix = true;
                    counters = [0; 6];
                    None
                }
                "heading" => {
                    let level = heading_level(node);
                    let number = if is_numbered(node) {
                        let at = usize::from(level - 1);
                        counters[at] += 1;
                        counters[at + 1..].fill(0);
                        let mut parts: Vec<String> = counters[..=at]
                            .iter()
                            .skip_while(|n| **n == 0)
                            .map(u32::to_string)
                            .collect();
                        if appendix {
                            if let Some(first) = parts.first_mut() {
                                let letter = first.parse::<u8>().unwrap_or(1).clamp(1, 26);
                                *first = char::from(b'A' + letter - 1).to_string();
                            }
                        }
                        parts.join(".")
                    } else {
                        String::new()
                    };
                    let id = if label.trim().is_empty() {
                        format!("h{}", index.headings.len() + 1)
                    } else {
                        anchor(&label)
                    };
                    index
                        .headings
                        .push((level, number.clone(), text_content(node), id));
                    Some(number)
                }
                "image" | "subfigures" | "tikzBlock" => {
                    let captioned = !attr_str(node, "caption").trim().is_empty();
                    captioned.then(|| {
                        figures += 1;
                        figures.to_string()
                    })
                }
                "table" => (!attr_str(node, "caption").trim().is_empty()).then(|| {
                    tables += 1;
                    tables.to_string()
                }),
                "mathBlock" => {
                    let numbered = node
                        .get("attrs")
                        .and_then(|attrs| attrs.get("numbered"))
                        .is_some_and(|value| value == &Value::Bool(true) || value == "true");
                    numbered.then(|| {
                        equations += 1;
                        equations.to_string()
                    })
                }
                "citation" => {
                    for key in attr_str(node, "keys").split(',').map(str::trim) {
                        if !key.is_empty() && !index.cited.iter().any(|k| k == key) {
                            index.cited.push(key.to_string());
                        }
                    }
                    None
                }
                _ => None,
            };
            if let Some(number) = number {
                if !label.trim().is_empty() {
                    index.labels.insert(label.trim().to_string(), number);
                }
            }
        });
        index
    }
}

/// Wird mit Nummern zitiert (IEEE, unsrt, numerisch) oder mit Autor und Jahr?
pub fn numeric_citations(style: &str) -> bool {
    ["ieee", "unsrt", "plain", "num", "acm", "siam"]
        .iter()
        .any(|part| style.to_lowercase().contains(part))
}

/// Text eines Zitats, z. B. „[1, 3]“ oder „(Knuth, 1984)“.
pub fn citation_text(source: &Source, index: &Index, keys: &str) -> String {
    let keys: Vec<&str> = keys
        .split(',')
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .collect();
    if numeric_citations(&source.settings.bibliography.style) {
        let numbers: Vec<String> = keys
            .iter()
            .map(|key| {
                index
                    .cited
                    .iter()
                    .position(|cited| cited == key)
                    .map_or_else(|| "?".to_string(), |at| (at + 1).to_string())
            })
            .collect();
        format!("[{}]", numbers.join(", "))
    } else {
        let names: Vec<String> = keys
            .iter()
            .map(|key| {
                source
                    .bibliography
                    .iter()
                    .find(|entry| entry.key == *key)
                    .map_or_else(
                        || (*key).to_string(),
                        |entry| {
                            let author = entry.author.split(';').next().unwrap_or("").trim();
                            let surname = author.rsplit(' ').next().unwrap_or(author);
                            format!("{surname}, {}", entry.year)
                        },
                    )
            })
            .collect();
        format!("({})", names.join("; "))
    }
}

/// Einträge des Literaturverzeichnisses in Ausgabereihenfolge: (Schlüssel, Zeile).
pub fn references(source: &Source, index: &Index) -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = index
        .cited
        .iter()
        .map(|key| {
            let text = source
                .bibliography
                .iter()
                .find(|entry| &entry.key == key)
                .map_or_else(
                    || key.clone(),
                    |entry| {
                        [
                            entry.author.replace(';', ","),
                            entry.title.clone(),
                            entry.container.clone(),
                            entry.year.clone(),
                        ]
                        .iter()
                        .filter(|part| !part.trim().is_empty())
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(". ")
                    },
                );
            (key.clone(), text)
        })
        .collect();
    if !numeric_citations(&source.settings.bibliography.style) {
        list.sort_by(|a, b| a.1.cmp(&b.1));
    }
    list
}

/// Größe als Text („5 kg“), ohne siunitx.
pub fn quantity_text(node: &Value) -> String {
    let unit = attr_str(node, "unit")
        .replace("\\per", "/")
        .replace('\\', "")
        .replace("kilo", "k")
        .replace("milli", "m")
        .replace("mega", "M")
        .replace("micro", "µ")
        .replace("ohm", "Ω")
        .replace("volt", "V")
        .replace("ampere", "A")
        .replace("watt", "W")
        .replace("hertz", "Hz")
        .replace("meter", "m")
        .replace("metre", "m")
        .replace("second", "s")
        .replace("gram", "g");
    let value = attr_str(node, "value");
    let value2 = attr_str(node, "value2");
    let number = if attr_str(node, "command").contains("range") && !value2.is_empty() {
        format!("{value}–{value2}")
    } else {
        value
    };
    format!("{number} {unit}").trim().to_string()
}

#[cfg(test)]
mod tests;
