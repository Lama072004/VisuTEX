//! Verknüpfungen im LaTeX-Code: Marker-Kommentare um Tabellen (`daten`) und um Absätze bzw.
//! Überschriften mit verknüpften Werten (`datenwerte`). Der Code selbst bleibt gewöhnliches LaTeX
//! mit eingesetzten Werten und kompiliert ohne die Datendatei.

use super::DataLink;
use crate::core::markers;
use crate::core::settings::is_safe_relative_path;
use serde_json::{json, Map, Value};

pub const TABLE: &str = "daten";
pub const VALUES: &str = "datenwerte";

fn node_type(node: &Value) -> &str {
    node.get("type").and_then(Value::as_str).unwrap_or("")
}

fn content(node: &Value) -> &[Value] {
    node.get("content")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn attribute<'a>(node: &'a Value, key: &str) -> Option<&'a Value> {
    node.get("attrs")?.get(key)
}

/// Gültige Verknüpfung (Datei relativ und innerhalb des Projekts), in einheitlicher Form.
pub fn link_of(value: &Value) -> Option<Value> {
    let link: DataLink = serde_json::from_value(value.clone()).ok()?;
    if !is_safe_relative_path(&link.file) {
        return None;
    }
    serde_json::to_value(link).ok()
}

/// Reiner Text eines Kindknotens (andere Inline-Knoten zählen als ein Zeichen).
fn plain_of(child: &Value) -> &str {
    match node_type(child) {
        "text" => child.get("text").and_then(Value::as_str).unwrap_or(""),
        "dataValue" => attribute(child, "text")
            .and_then(Value::as_str)
            .unwrap_or(""),
        _ => "\u{fffc}",
    }
}

/// Anfänge aller Fundstellen, auch überlappende (`11` in `111`: 0 und 1). Export und Import
/// zählen damit gleich.
fn occurrences<'a>(plain: &'a str, text: &'a str) -> impl Iterator<Item = usize> + 'a {
    plain
        .char_indices()
        .map(|(at, _)| at)
        .filter(move |&at| plain[at..].starts_with(text))
}

/// Werte eines Absatzes: Verknüpfung, angezeigter Text und die wievielte Fundstelle er ist.
fn values_of(node: &Value) -> Vec<Value> {
    let children = content(node);
    let plain: String = children.iter().map(plain_of).collect();
    let mut start = 0;
    let mut values = Vec::new();
    for child in children {
        let text = plain_of(child);
        if node_type(child) == "dataValue" && !text.is_empty() {
            if let Some(link) = attribute(child, "link").and_then(link_of) {
                let earlier = occurrences(&plain, text)
                    .take_while(|&at| at < start)
                    .count();
                values.push(json!({ "link": link, "text": text, "nr": earlier }));
            }
        }
        start += text.len();
    }
    values
}

/// Umschließt den erzeugten (oder originalen) Code eines Blocks, wenn er verknüpft ist.
pub fn wrap(node: &Value, latex: String) -> String {
    if latex.trim().is_empty() {
        return latex;
    }
    match node_type(node) {
        "table" => match attribute(node, "dataLink").and_then(link_of) {
            Some(link) => markers::wrap(TABLE, &link, &latex),
            None => latex,
        },
        "paragraph" | "heading" => {
            let values = values_of(node);
            if values.is_empty() {
                latex
            } else {
                markers::wrap(VALUES, &json!({ "werte": values }), &latex)
            }
        }
        _ => latex,
    }
}

/// Hängt die Verknüpfung an die (einzige) Tabelle der gelesenen Blöcke. `false`: nicht möglich.
pub fn attach_table(nodes: &mut [Value], data: &Value) -> bool {
    let Some(link) = link_of(data) else {
        return false;
    };
    let mut tables = nodes.iter_mut().filter(|node| node_type(node) == "table");
    let (Some(table), None) = (tables.next(), tables.next()) else {
        return false;
    };
    let Some(object) = table.as_object_mut() else {
        return false;
    };
    object
        .entry("attrs")
        .or_insert_with(|| Value::Object(Map::new()))["dataLink"] = link;
    true
}

/// Teilt die Textknoten so, dass `text` an seiner `nr`-ten Fundstelle zum Knoten `dataValue` wird.
fn replace_value(children: &mut Vec<Value>, text: &str, nr: usize, link: &Value) -> bool {
    // reiner Text und je Byte-Bereich der Index des Knotens
    let mut plain = String::new();
    let mut spans: Vec<(usize, usize, usize)> = Vec::new();
    for (index, child) in children.iter().enumerate() {
        let start = plain.len();
        plain.push_str(plain_of(child));
        spans.push((start, plain.len(), index));
    }
    let Some(at) = occurrences(&plain, text).nth(nr) else {
        return false;
    };
    let end = at + text.len();
    // nur innerhalb eines einzigen Textknotens
    let Some(&(start, _, index)) = spans
        .iter()
        .find(|(start, stop, _)| *start <= at && end <= *stop)
    else {
        return false;
    };
    let node = &children[index];
    if node_type(node) != "text" {
        return false;
    }
    let full = node.get("text").and_then(Value::as_str).unwrap_or("");
    let (Some(before), Some(after)) = (full.get(..at - start), full.get(end - start..)) else {
        return false;
    };
    let part = |value: &str| {
        let mut piece = node.clone();
        piece["text"] = Value::String(value.to_string());
        piece
    };
    let mut pieces = Vec::new();
    if !before.is_empty() {
        pieces.push(part(before));
    }
    let mut value = json!({ "type": "dataValue", "attrs": { "link": link, "text": text } });
    if let Some(marks) = node.get("marks") {
        value["marks"] = marks.clone();
    }
    pieces.push(value);
    if !after.is_empty() {
        pieces.push(part(after));
    }
    children.splice(index..=index, pieces);
    true
}

/// Setzt die Werte in den (einzigen) Absatz bzw. die Überschrift wieder ein. Liefert die Zahl der
/// Werte, die nicht mehr gefunden wurden (sie bleiben gewöhnlicher Text).
pub fn attach_values(nodes: &mut [Value], data: &Value) -> usize {
    let values = data
        .get("werte")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let single = nodes.len() == 1 && matches!(node_type(&nodes[0]), "paragraph" | "heading");
    let children = if single {
        nodes[0].get_mut("content").and_then(Value::as_array_mut)
    } else {
        None
    };
    let Some(children) = children else {
        return values.len();
    };
    let mut missing = 0;
    for value in &values {
        let text = value.get("text").and_then(Value::as_str).unwrap_or("");
        let nr = value.get("nr").and_then(Value::as_u64).unwrap_or(0) as usize;
        let link = value.get("link").and_then(link_of);
        match link {
            Some(link) if !text.is_empty() && replace_value(children, text, nr, &link) => {}
            _ => missing += 1,
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> Value {
        json!({ "file": "Daten/a.csv", "range": "B2", "header": false,
                "format": { "thousands": false, "percent": false }, "fingerprint": "abc" })
    }

    fn text(value: &str) -> Value {
        json!({ "type": "text", "text": value })
    }

    #[test]
    fn values_keep_their_occurrence_and_marks() {
        let mut value = json!({ "type": "dataValue", "attrs": { "link": link(), "text": "12" } });
        value["marks"] = json!([{ "type": "bold" }]);
        let paragraph =
            json!({ "type": "paragraph", "content": [text("12 von "), value, text(" Stück")] });
        let data = values_of(&paragraph);
        assert_eq!(data[0]["nr"], 1);
        let mut bold = text("12 von 12");
        bold["marks"] = json!([{ "type": "italic" }]);
        let mut nodes = vec![json!({ "type": "paragraph", "content": [bold, text(" Stück")] })];
        assert_eq!(attach_values(&mut nodes, &json!({ "werte": data })), 0);
        let content = nodes[0]["content"].as_array().expect("Inhalt");
        assert_eq!(content[0]["text"], "12 von ");
        assert_eq!(content[1]["type"], "dataValue");
        assert_eq!(content[1]["marks"][0]["type"], "italic");
        assert_eq!(content[2]["text"], " Stück");
    }

    #[test]
    fn overlapping_occurrences_keep_the_value_in_place() {
        for (before, value, after) in [("Nr. 12", "121", " Stück"), ("x 111", "11", "")] {
            let chip = json!({ "type": "dataValue", "attrs": { "link": link(), "text": value } });
            let paragraph =
                json!({ "type": "paragraph", "content": [text(before), chip, text(after)] });
            let data = json!({ "werte": values_of(&paragraph) });
            let joined = format!("{before}{value}{after}");
            let mut nodes = vec![json!({ "type": "paragraph", "content": [text(&joined)] })];
            assert_eq!(attach_values(&mut nodes, &data), 0);
            assert_eq!(nodes[0]["content"][0]["text"], before, "{joined}");
            assert_eq!(nodes[0]["content"][1]["attrs"]["text"], value);
        }
    }

    #[test]
    fn changed_or_hostile_input_is_left_as_text() {
        let mut nodes = vec![json!({ "type": "paragraph", "content": [text("nichts")] })];
        let data = json!({ "werte": [{ "link": link(), "text": "99", "nr": 0 }] });
        assert_eq!(attach_values(&mut nodes, &data), 1);
        assert_eq!(nodes[0]["content"][0]["text"], "nichts");
        // Pfad außerhalb des Projekts
        for file in ["../geheim.csv", "/etc/passwd", "C:\\x.csv", ""] {
            assert_eq!(link_of(&json!({ "file": file })), None, "{file}");
        }
        let mut two = vec![json!({ "type": "table" }), json!({ "type": "table" })];
        assert!(!attach_table(&mut two, &link()));
    }
}
