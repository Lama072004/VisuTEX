//! Vorprüfung von XML aus fremder Quelle (SVG-Grafiken, Teile von Word-Dokumenten) **vor** dem
//! Parsen mit `roxmltree`.
//!
//! - **Verschachtelung:** `roxmltree` (und danach `usvg`) lesen Elemente rekursiv; sehr tief
//!   verschachteltes XML liefe über den Stapel (Abbruch der App). Die Vorprüfung zählt die Tiefe
//!   iterativ und liest dabei eine DTD (`<!DOCTYPE … [ … ]>`) so, wie `roxmltree` sie liest
//!   (Anführungszeichen in Entitätswerten). Unvollständiges oder unbekanntes Markup gilt als
//!   **zu tief** (scheitert geschlossen) – das Parsen scheiterte daran ohnehin.
//! - **Entitäten:** `roxmltree` erweitert Entitäten im Text als Markup und erlaubt auf oberster
//!   Ebene beliebig viele Verweise. Werte mit `<` oder `&` (könnten Elemente bzw. weitere Verweise
//!   erzeugen) und Werte über [`MAX_ENTITY_VALUE`] werden abgelehnt; die Summe aller Erweiterungen
//!   (Verweise × Wertlänge) ist auf [`MAX_ENTITY_EXPANSION`] begrenzt.
//! - Nach dem Parsen misst [`max_depth`] die Tiefe noch einmal am fertigen Dokument (iterativ).

/// Größter erlaubter Entitätswert (Byte).
pub const MAX_ENTITY_VALUE: usize = 1024;
/// Höchstsumme aller Entitätserweiterungen eines Dokuments (Byte).
pub const MAX_ENTITY_EXPANSION: usize = 32 * 1024 * 1024;

/// Warum die Vorprüfung ein Dokument ablehnt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XmlProblem {
    /// tiefer verschachtelt als erlaubt
    TooDeep,
    /// unvollständiges oder unbekanntes Markup (Kommentar, Tag, DTD ohne Ende …)
    Malformed,
    /// Entität mit Markup/Verweis im Wert oder zu großem Wert
    UnsafeEntity,
    /// zu viele bzw. zu große Entitätserweiterungen
    EntityExpansion,
}

/// Ergebnis der Vorprüfung.
#[derive(Debug, Default)]
struct Scan<'a> {
    too_deep: bool,
    /// in der DTD deklarierte Entitäten (Name, Wert)
    entities: Vec<(&'a str, &'a str)>,
    /// Ende der DTD (Verweise davor zählen nicht)
    dtd_end: usize,
}

fn find(bytes: &[u8], from: usize, pattern: &[u8]) -> Option<usize> {
    bytes
        .get(from..)?
        .windows(pattern.len())
        .position(|window| window == pattern)
        .map(|offset| from + offset + pattern.len())
}

/// Position nach dem passenden schließenden Anführungszeichen (`at` zeigt auf das öffnende).
fn after_quote(bytes: &[u8], at: usize) -> Option<usize> {
    let quote = *bytes.get(at)?;
    bytes
        .get(at + 1..)?
        .iter()
        .position(|byte| *byte == quote)
        .map(|offset| at + 1 + offset + 1)
}

/// Bis zum ersten `>` außerhalb von Anführungszeichen; Position **nach** dem `>`.
fn after_quoted_gt(bytes: &[u8], mut at: usize) -> Option<usize> {
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'"' | b'\'' => at = after_quote(bytes, at)?,
            b'>' => return Some(at + 1),
            _ => at += 1,
        }
    }
    None
}

fn skip_space(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

fn is_name_byte(byte: u8) -> bool {
    !byte.is_ascii_whitespace() && !matches!(byte, b'"' | b'\'' | b'>' | b'<' | b'%' | b';' | b'&')
}

/// `<!DOCTYPE …>` ab `start` (zeigt auf `<`) wie `roxmltree`; liefert die Position danach.
fn scan_doctype<'a>(
    text: &'a str,
    start: usize,
    entities: &mut Vec<(&'a str, &'a str)>,
) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = start + "<!DOCTYPE".len();
    // Name und ExternalID (Literale in Anführungszeichen) bis `[` oder `>`
    loop {
        match bytes.get(at)? {
            b'"' | b'\'' => at = after_quote(bytes, at)?,
            b'>' => return Some(at + 1),
            b'[' => {
                at += 1;
                break;
            }
            b'<' => return None,
            _ => at += 1,
        }
    }
    // internes Subset
    loop {
        at = skip_space(bytes, at);
        let rest = bytes.get(at..)?;
        if rest.is_empty() {
            return None;
        }
        if rest.starts_with(b"]") {
            at = skip_space(bytes, at + 1);
            return (bytes.get(at) == Some(&b'>')).then_some(at + 1);
        } else if rest.starts_with(b"<!--") {
            at = find(bytes, at + 4, b"-->")?;
        } else if rest.starts_with(b"<?") {
            at = find(bytes, at + 2, b"?>")?;
        } else if rest.starts_with(b"<!ENTITY") {
            at = skip_space(bytes, at + "<!ENTITY".len());
            if bytes.get(at) == Some(&b'%') {
                // Parameter-Entität: `roxmltree` merkt sie sich wie eine allgemeine
                at = skip_space(bytes, at + 1);
            }
            let name_start = at;
            while bytes.get(at).is_some_and(|byte| is_name_byte(*byte)) {
                at += 1;
            }
            let name = text.get(name_start..at)?;
            at = skip_space(bytes, at);
            if matches!(bytes.get(at), Some(b'"' | b'\'')) {
                let end = after_quote(bytes, at)?;
                entities.push((name, text.get(at + 1..end - 1)?));
                at = end;
            }
            at = after_quoted_gt(bytes, at)?;
        } else if rest.starts_with(b"<!ELEMENT")
            || rest.starts_with(b"<!ATTLIST")
            || rest.starts_with(b"<!NOTATION")
        {
            // `roxmltree` überspringt bis zum ersten `>` (ohne Anführungszeichen zu beachten)
            at = find(bytes, at, b">")?;
        } else {
            return None;
        }
    }
}

/// Liest das Markup einmal von vorn nach hinten; `None`: unvollständig oder unbekannt.
fn scan(text: &str, limit: usize) -> Option<Scan<'_>> {
    let bytes = text.as_bytes();
    let mut result = Scan::default();
    let mut depth = 0usize;
    let mut index = 0usize;
    while let Some(offset) = bytes
        .get(index..)
        .and_then(|rest| rest.iter().position(|b| *b == b'<'))
    {
        let start = index + offset;
        let rest = &bytes[start..];
        index = if rest.starts_with(b"<!--") {
            find(bytes, start + 4, b"-->")?
        } else if rest.starts_with(b"<![CDATA[") {
            find(bytes, start + 9, b"]]>")?
        } else if rest.starts_with(b"<?") {
            find(bytes, start + 2, b"?>")?
        } else if rest.starts_with(b"<!DOCTYPE") {
            let end = scan_doctype(text, start, &mut result.entities)?;
            result.dtd_end = result.dtd_end.max(end);
            end
        } else if rest.starts_with(b"<!") {
            return None;
        } else if rest.starts_with(b"</") {
            depth = depth.saturating_sub(1);
            find(bytes, start + 2, b">")?
        } else {
            // Starttag bis `>` außerhalb von Anführungszeichen; `/>` schließt sofort
            let end = after_quoted_gt(bytes, start + 1)?;
            if bytes.get(end - 2) != Some(&b'/') {
                depth += 1;
                if depth > limit {
                    result.too_deep = true;
                    return Some(result);
                }
            }
            end
        };
    }
    Some(result)
}

/// Summe der Entitätserweiterungen nach der DTD (Verweise `&name;`, auch in Kommentaren –
/// eher zu viel gezählt).
fn entity_expansion(text: &str, scan: &Scan) -> usize {
    if scan.entities.is_empty() {
        return 0;
    }
    let bytes = text.as_bytes();
    let mut total = 0usize;
    let mut at = scan.dtd_end;
    while let Some(offset) = bytes
        .get(at..)
        .and_then(|rest| rest.iter().position(|b| *b == b'&'))
    {
        let start = at + offset + 1;
        let mut end = start;
        while bytes.get(end).is_some_and(|byte| is_name_byte(*byte)) {
            end += 1;
        }
        if bytes.get(end) == Some(&b';') {
            let name = &text[start..end];
            // doppelt deklariert: die längste Fassung zählen
            let length = scan
                .entities
                .iter()
                .filter(|(entity, _)| *entity == name)
                .map(|(_, value)| value.len())
                .max()
                .unwrap_or(0);
            total = total.saturating_add(length);
        }
        at = end.max(start);
    }
    total
}

/// Vollständige Vorprüfung: Verschachtelung (höchstens `limit`) und Entitäten.
pub fn check(text: &str, limit: usize) -> Result<(), XmlProblem> {
    let scan = scan(text, limit).ok_or(XmlProblem::Malformed)?;
    if scan.too_deep {
        return Err(XmlProblem::TooDeep);
    }
    if scan.entities.iter().any(|(_, value)| {
        value.len() > MAX_ENTITY_VALUE || value.contains('<') || value.contains('&')
    }) {
        return Err(XmlProblem::UnsafeEntity);
    }
    if entity_expansion(text, &scan) > MAX_ENTITY_EXPANSION {
        return Err(XmlProblem::EntityExpansion);
    }
    Ok(())
}

/// Ist `text` tiefer als `limit` Elemente verschachtelt – oder unvollständig bzw. unbekannt
/// (scheitert geschlossen)?
pub fn nesting_exceeds(text: &str, limit: usize) -> bool {
    scan(text, limit).is_none_or(|scan| scan.too_deep)
}

/// Größte Elementtiefe eines fertig gelesenen Dokuments (iterativ, ohne Rekursion).
pub fn max_depth(document: &roxmltree::Document) -> usize {
    // Knoten in Dokumentreihenfolge: die Eltern kommen vor den Kindern
    let mut depths: Vec<usize> = Vec::new();
    let mut deepest = 0usize;
    for node in document.descendants() {
        let parent = node
            .parent()
            .and_then(|parent| depths.get(parent.id().get_usize()).copied())
            .unwrap_or(0);
        let depth = parent + usize::from(node.is_element());
        let index = node.id().get_usize();
        if index >= depths.len() {
            depths.resize(index + 1, 0);
        }
        depths[index] = depth;
        deepest = deepest.max(depth);
    }
    deepest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_depth_and_skips_comments_cdata_quotes() {
        assert!(!nesting_exceeds("<a><b/><c x='>'><d>t</d></c></a>", 3));
        assert!(nesting_exceeds("<a><b><c><d/></c></b></a>", 2));
        assert!(!nesting_exceeds(
            "<?xml version='1.0'?><!-- <x><x><x> --><a><![CDATA[<x><x><x>]]></a>",
            1
        ));
        assert!(!nesting_exceeds(r#"<a b="<<<<"></a>"#, 1));
    }

    #[test]
    fn incomplete_or_unknown_markup_fails_closed() {
        assert!(nesting_exceeds("<a><!-- offen", 10));
        assert!(nesting_exceeds("<a><![CDATA[ offen", 10));
        assert!(nesting_exceeds("<a b='offen>", 10));
        assert!(nesting_exceeds("<a><!UNBEKANNT x></a>", 10));
        assert!(nesting_exceeds("<!DOCTYPE x [<!ENTITY a 'offen>]><x/>", 10));
        assert!(nesting_exceeds("<!DOCTYPE x [", 10));
        assert_eq!(check("<a><?pi", 10), Err(XmlProblem::Malformed));
    }

    #[test]
    fn doctype_with_quoted_brackets_does_not_hide_the_depth() {
        // Befund M1: früher endete die Prüfung am ersten `>` in der DTD
        let deep = format!(
            r#"<!DOCTYPE svg [<!ENTITY a ">x<b c='">]><svg xmlns="http://www.w3.org/2000/svg"><text>{}</text></svg>"#,
            "<tspan>".repeat(100_000)
        );
        assert!(nesting_exceeds(&deep, 200));
        assert_eq!(check(&deep, 200), Err(XmlProblem::TooDeep));
        // auch mit externer Kennung, Kommentar, PI und ATTLIST in der DTD
        let deep = format!(
            r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN>" 'x>' [<!-- ]> --><?p ]>?><!ATTLIST svg a CDATA #IMPLIED><!ENTITY b "]>">]><svg>{}</svg>"#,
            "<g>".repeat(300)
        );
        assert!(nesting_exceeds(&deep, 200));
    }

    #[test]
    fn harmless_entities_pass_and_dangerous_ones_are_rejected() {
        // wie Illustrator: Namensräume als Entitäten
        let ok = r#"<?xml version="1.0"?><!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
            <!ENTITY ns_svg "http://www.w3.org/2000/svg">
            <!ENTITY st0 "fill:#FFFFFF;">
        ]><svg xmlns="&ns_svg;"><rect style="&st0;"/></svg>"#;
        assert_eq!(check(ok, 200), Ok(()));
        let markup = r#"<!DOCTYPE x [<!ENTITY a "<g><g>">]><x>&a;</x>"#;
        assert_eq!(check(markup, 200), Err(XmlProblem::UnsafeEntity));
        let nested = r#"<!DOCTYPE x [<!ENTITY a "x"><!ENTITY b "&a;&a;">]><x>&b;</x>"#;
        assert_eq!(check(nested, 200), Err(XmlProblem::UnsafeEntity));
        let large = format!(r#"<!DOCTYPE x [<!ENTITY a "{}">]><x/>"#, "x".repeat(2000));
        assert_eq!(check(&large, 200), Err(XmlProblem::UnsafeEntity));
    }

    #[test]
    fn many_references_to_a_large_entity_are_rejected_quickly() {
        // Befund M2: 1 KiB × 1 Mio. Verweise wären 1 GiB – abgelehnt, ohne zu erweitern
        let bomb = format!(
            r#"<!DOCTYPE x [<!ENTITY a "{}">]><x>{}</x>"#,
            "x".repeat(MAX_ENTITY_VALUE),
            "&a;".repeat(1_000_000)
        );
        let started = std::time::Instant::now();
        assert_eq!(check(&bomb, 200), Err(XmlProblem::EntityExpansion));
        assert!(started.elapsed().as_secs() < 10);
        // knapp unter der Grenze bleibt erlaubt
        let fine = format!(
            r#"<!DOCTYPE x [<!ENTITY a "{}">]><x>{}</x>"#,
            "x".repeat(1000),
            "&a;".repeat(1000)
        );
        assert_eq!(check(&fine, 200), Ok(()));
    }

    #[test]
    fn measures_depth_of_parsed_document() {
        let document = roxmltree::Document::parse("<a><b><c/></b><d/></a>").expect("xml");
        assert_eq!(max_depth(&document), 3);
        let document =
            roxmltree::Document::parse("<a>t<!--k--><b>u<c>v</c></b><d><e/></d></a>").expect("xml");
        assert_eq!(max_depth(&document), 3);
    }
}
