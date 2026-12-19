//! XML-Hilfen für Word-Teile: sicheres Parsen (ohne DTD, mit Knotenlimit), Namensräume
//! (Transitional und Strict), Zugriff auf Kinder/Attribute und Maskierung beim Schreiben.

use roxmltree::{Document, Node, ParsingOptions};

/// Höchstzahl XML-Knoten je Teil (Speicher bei feindlichen Dateien begrenzen).
pub const NODES_LIMIT: u32 = 4_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ns {
    /// WordprocessingML
    W,
    /// Office Math
    M,
    /// Beziehungen (`r:id`, `r:embed`)
    R,
    /// DrawingML
    A,
    /// DrawingML in Word (`wp:inline`, `wp:anchor`)
    Wp,
    /// Bild (`pic:pic`)
    Pic,
    /// Markup Compatibility (`mc:AlternateContent`)
    Mc,
}

pub fn ns_matches(uri: Option<&str>, ns: Ns) -> bool {
    let Some(uri) = uri else { return false };
    match ns {
        Ns::W => {
            uri.ends_with("wordprocessingml/2006/main") || uri.ends_with("wordprocessingml/main")
        }
        Ns::M => uri.ends_with("officeDocument/2006/math") || uri.ends_with("officeDocument/math"),
        Ns::R => {
            uri.ends_with("officeDocument/2006/relationships")
                || uri.ends_with("officeDocument/relationships")
        }
        Ns::A => uri.ends_with("drawingml/2006/main") || uri.ends_with("drawingml/main"),
        Ns::Wp => uri.contains("wordprocessingDrawing"),
        Ns::Pic => uri.ends_with("drawingml/2006/picture") || uri.ends_with("drawingml/picture"),
        Ns::Mc => uri.contains("markup-compatibility"),
    }
}

/// Text aus Bytes: UTF-8 (mit/ohne BOM) oder UTF-16 mit BOM.
pub fn decode(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(rest.to_vec()).ok();
    }
    let utf16 = |rest: &[u8], little: bool| {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| {
                if little {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            })
            .collect();
        String::from_utf16(&units).ok()
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, false);
    }
    String::from_utf8(bytes.to_vec()).ok()
}

/// Höchste Verschachtelung von Elementen je Teil. `roxmltree` liest Elemente **rekursiv**: tiefer
/// verschachteltes XML (präparierte Datei) liefe sonst über den Stapel – im Release bricht das die
/// App ab. Echte Word-Dokumente bleiben weit darunter.
pub const MAX_NESTING: usize = 512;

/// Vorprüfung der Verschachtelung (gemeinsam mit SVG, scheitert bei Unvollständigem geschlossen).
pub use crate::core::xml_guard::nesting_exceeds;

/// Parst XML ohne DTD (keine Entitäten, keine externen Verweise) und ohne zu tiefe Verschachtelung.
pub fn parse(text: &str) -> Result<Document<'_>, String> {
    use crate::core::xml_guard::{self, XmlProblem};
    match xml_guard::check(text, MAX_NESTING) {
        Ok(()) => {}
        Err(XmlProblem::TooDeep) => {
            return Err("Ungültiges XML im Word-Dokument: zu tief verschachtelt.".into())
        }
        Err(XmlProblem::Malformed) => {
            return Err("Ungültiges XML im Word-Dokument: unvollständige Auszeichnung.".into())
        }
        // eine DTD lehnt `roxmltree` unten ohnehin ab
        Err(XmlProblem::UnsafeEntity | XmlProblem::EntityExpansion) => {
            return Err("Ungültiges XML im Word-Dokument: DTD ist nicht erlaubt.".into())
        }
    }
    // Die Kodierungsangabe im XML-Kopf (z. B. UTF-16 nach `decode`) prüft `roxmltree` nicht; der
    // Text liegt hier bereits als Unicode vor.
    let document = Document::parse_with_options(
        text,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: NODES_LIMIT,
        },
    )
    .map_err(|error| format!("Ungültiges XML im Word-Dokument: {error}"))?;
    // zweite, iterative Messung am fertigen Dokument (falls die Vorprüfung etwas übersähe)
    if xml_guard::max_depth(&document) > MAX_NESTING {
        return Err("Ungültiges XML im Word-Dokument: zu tief verschachtelt.".into());
    }
    Ok(document)
}

pub fn is(node: Node, ns: Ns, local: &str) -> bool {
    node.is_element()
        && node.tag_name().name() == local
        && ns_matches(node.tag_name().namespace(), ns)
}

pub fn is_ns(node: Node, ns: Ns) -> bool {
    node.is_element() && ns_matches(node.tag_name().namespace(), ns)
}

pub fn child<'a, 'i>(node: Node<'a, 'i>, ns: Ns, local: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|child| is(*child, ns, local))
}

pub fn children<'a, 'i: 'a>(
    node: Node<'a, 'i>,
    ns: Ns,
    local: &'a str,
) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.children().filter(move |child| is(*child, ns, local))
}

pub fn elements<'a, 'i: 'a>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.children().filter(Node::is_element)
}

/// Attribut im Namensraum (oder ohne Namensraum, wie es manche Programme schreiben).
pub fn attr_ns<'a>(node: Node<'a, '_>, ns: Ns, local: &str) -> Option<&'a str> {
    let mut fallback = None;
    for attribute in node.attributes() {
        if attribute.name() != local {
            continue;
        }
        if ns_matches(attribute.namespace(), ns) {
            return Some(attribute.value());
        }
        if attribute.namespace().is_none() {
            fallback = Some(attribute.value());
        }
    }
    fallback
}

/// `w:val` usw.
pub fn wattr<'a>(node: Node<'a, '_>, local: &str) -> Option<&'a str> {
    attr_ns(node, Ns::W, local)
}

/// `w:val` eines Kindes, z. B. `<w:pStyle w:val="…"/>`.
pub fn child_val<'a>(node: Node<'a, '_>, local: &str) -> Option<&'a str> {
    child(node, Ns::W, local).and_then(|child| wattr(child, "val"))
}

/// Schalter wie `<w:b/>`, `<w:b w:val="0"/>`: vorhanden und nicht aus.
pub fn on_off(node: Node, local: &str) -> Option<bool> {
    let element = child(node, Ns::W, local)?;
    Some(!matches!(
        wattr(element, "val"),
        Some("0" | "false" | "off" | "none")
    ))
}

/// Ganzzahl aus einem Attribut (Word schreibt auch `12.0`).
pub fn int(value: Option<&str>) -> Option<i64> {
    let value = value?.trim();
    value.parse::<i64>().ok().or_else(|| {
        value
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v as i64)
    })
}

/// Maskiert Text für Elementinhalt und Attribute; in XML 1.0 verbotene Steuerzeichen fallen weg.
pub fn escape(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '"' => result.push_str("&quot;"),
            '\t' | '\n' | '\r' => result.push(character),
            c if (c as u32) < 0x20 => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => result.push(c),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dtd_and_entities_are_rejected() {
        let evil = r#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY a "aaaa">]><x>&a;</x>"#;
        assert!(parse(evil).is_err());
        let external = r#"<?xml version="1.0"?><!DOCTYPE x SYSTEM "file:///etc/passwd"><x/>"#;
        assert!(parse(external).is_err());
    }

    #[test]
    fn decodes_utf16_and_bom() {
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "<x>ä</x>".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode(&bytes).as_deref(), Some("<x>ä</x>"));
        assert_eq!(decode(b"\xEF\xBB\xBF<y/>").as_deref(), Some("<y/>"));
        assert_eq!(decode(&[0xC3, 0x28]), None);
    }

    #[test]
    fn escape_removes_control_characters() {
        assert_eq!(
            escape("a&b<c>\"d\u{1}\u{8}e\tf"),
            "a&amp;b&lt;c&gt;&quot;de\tf"
        );
    }

    #[test]
    fn on_off_and_int() {
        let doc = parse(r#"<w:rPr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:b/><w:i w:val="0"/><w:sz w:val="24.0"/></w:rPr>"#).expect("xml");
        let root = doc.root_element();
        assert_eq!(on_off(root, "b"), Some(true));
        assert_eq!(on_off(root, "i"), Some(false));
        assert_eq!(on_off(root, "u"), None);
        assert_eq!(int(child_val(root, "sz")), Some(24));
    }
}
