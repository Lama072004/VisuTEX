//! PDF-Notizen zurückholen (R2.3): liest die Anmerkungen (`/Annots`) eines – meist vom Betreuer
//! kommentierten – PDFs in reinem Rust (`hayro_syntax`). Die Zuordnung zum Dokument geschieht über
//! SyncTeX der aktuellen Kompilierung (`lib.rs: pdf_notes_locate`) und die Blockzeilen im Frontend.
//!
//! Eingaben sind **untrauenswürdig**: Größen- und Anzahlgrenzen, Antwortketten (`/IRT`) mit
//! Zyklen-/Tiefenschutz, kaputte Einträge werden übersprungen (nie Panik).

use hayro::hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Rect, String as PdfString,
};
use hayro::hayro_syntax::Pdf;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Höchstens so viele Notizen werden gelesen.
pub const MAX_NOTES: usize = 5000;
/// Höchstlänge eines Notiztexts (Zeichen).
pub const MAX_TEXT: usize = 20_000;
/// Höchste Tiefe einer Antwortkette.
const MAX_REPLY_DEPTH: usize = 8;

/// Eine Notiz (Anmerkung) im PDF.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PdfNote {
    /// Erkennung von Doppelimporten: Hash aus Seite, Rechteck, Autor, Inhalt
    pub id: String,
    /// Seite (0-basiert)
    pub page: usize,
    /// text | freeText | highlight | underline | strikeOut | squiggly | caret | ink | other
    pub kind: String,
    /// Ankerpunkt in bp ab der linken oberen Ecke der sichtbaren Seite (wie SyncTeX)
    pub x: f32,
    pub y: f32,
    pub author: String,
    pub contents: String,
    /// Änderungsdatum als ISO-Text (`2026-11-12T10:30:00`), leer wenn unbekannt
    pub modified: String,
    /// Farbe als `#rrggbb` (leer = keine)
    pub color: String,
    /// Seite gedreht → Ankerpunkt nur ungefähr
    pub approximate: bool,
    pub replies: Vec<PdfNote>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PdfNotes {
    pub notes: Vec<PdfNote>,
    pub page_count: usize,
    /// Notizen über der Grenze `MAX_NOTES` (nicht gelesen)
    pub truncated: bool,
}

/// Dekodiert einen PDF-Textstring: UTF-16BE (BOM FE FF), UTF-8 (BOM EF BB BF), sonst PDFDocEncoding.
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .chunks(2)
            .map(|pair| u16::from_be_bytes([pair[0], *pair.get(1).unwrap_or(&0)]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    bytes.iter().map(|byte| pdf_doc_char(*byte)).collect()
}

/// PDFDocEncoding (PDF 32000-1, Anhang D.2); Lücken → Ersatzzeichen.
fn pdf_doc_char(byte: u8) -> char {
    const HIGH: [char; 33] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚',
        '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž', '\u{FFFD}', '€',
    ];
    const LOW: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    match byte {
        0x18..=0x1F => LOW[(byte - 0x18) as usize],
        0x80..=0xA0 => HIGH[(byte - 0x80) as usize],
        0x7F | 0xAD => '\u{FFFD}',
        other => other as char,
    }
}

/// Text für einen `%`-Kommentar: Zeilenumbrüche vereinheitlicht, Steuerzeichen entfernt, begrenzt.
pub fn clean_text(text: &str) -> String {
    let unified = text.replace("\r\n", "\n").replace('\r', "\n");
    let cleaned: String = unified
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .map(|c| if c == '\t' { ' ' } else { c })
        .filter(|c| !matches!(*c, '\u{2028}' | '\u{2029}' | '\u{FEFF}'))
        .take(MAX_TEXT)
        .collect();
    cleaned.trim().to_string()
}

/// Rich Text (`/RC`, XHTML) → Klartext: Tags entfernen, Absätze als Zeilenumbruch, Entitäten auflösen.
pub fn rich_text_to_plain(xhtml: &str) -> String {
    let mut text = String::new();
    let mut rest = xhtml;
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[start + 1..start + end].trim().to_ascii_lowercase();
        if tag.starts_with("/p") || tag.starts_with("br") || tag.starts_with("/div") {
            text.push('\n');
        }
        rest = &rest[start + end + 1..];
    }
    text.push_str(rest);
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#13;", "\n")
        .replace("&nbsp;", "\u{a0}")
        .replace("&amp;", "&")
}

/// PDF-Datum `D:YYYYMMDDHHmmSS…` → `YYYY-MM-DDTHH:mm:SS` (so weit vorhanden).
pub fn pdf_date(raw: &str) -> String {
    let digits: String = raw
        .trim()
        .trim_start_matches("D:")
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .take(14)
        .collect();
    if digits.len() < 8 {
        return String::new();
    }
    let part = |from: usize, to: usize| digits.get(from..to).unwrap_or("00");
    let mut result = format!("{}-{}-{}", part(0, 4), part(4, 6), part(6, 8));
    if digits.len() >= 12 {
        result.push_str(&format!("T{}:{}", part(8, 10), part(10, 12)));
        if digits.len() >= 14 {
            result.push_str(&format!(":{}", part(12, 14)));
        }
    }
    result
}

fn kind_of(subtype: &str) -> Option<&'static str> {
    Some(match subtype {
        "Text" => "text",
        "FreeText" => "freeText",
        "Highlight" => "highlight",
        "Underline" => "underline",
        "StrikeOut" => "strikeOut",
        "Squiggly" => "squiggly",
        "Caret" => "caret",
        "Ink" => "ink",
        // Verweise, Formularfelder und Popup-Fenster (gehören zur Elternnotiz) sind keine Notizen.
        "Link" | "Widget" | "Popup" | "Sound" | "Movie" | "Screen" | "PrinterMark" | "TrapNet"
        | "Watermark" | "3D" | "RichMedia" => return None,
        _ => "other",
    })
}

/// Höchstens so viele Bytes eines Textstrings werden dekodiert (vor `MAX_TEXT`, Review M6): reicht für
/// `MAX_TEXT` Zeichen in UTF-16/UTF-8; Rich Text (`/RC`, mit Tags) bekommt mehr Spielraum.
const MAX_TEXT_BYTES: usize = MAX_TEXT * 4;
const MAX_RICH_TEXT_BYTES: usize = 1024 * 1024;
/// Höchstens so viele Anmerkungen (auch Verweise/Formularfelder) werden insgesamt angesehen.
const MAX_ANNOTATIONS_SCANNED: usize = 100_000;
/// Höchstens so viele Bytes Notiztext (Inhalt + Autor) insgesamt (Review M6 M-3): Eine kleine Datei,
/// die dieselbe Anmerkung mit langem Text tausendfach verweist, ergäbe sonst eine riesige Antwort.
pub const MAX_TOTAL_TEXT_BYTES: usize = 8 * 1024 * 1024;
/// Größte Koordinate (bp) einer Notiz; größere (und nicht endliche) Werte werden begrenzt (Review M6
/// N1: `f32::INFINITY` würde als `null` serialisiert und die Antwort des Kindprozesses unlesbar machen).
const MAX_COORDINATE: f64 = 1.0e6;

/// Koordinate als endlicher Wert in `[0, MAX_COORDINATE]` (NaN → 0).
fn finite_coordinate(value: f64) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, MAX_COORDINATE) as f32
    }
}

fn text_entry(dict: &Dict<'_>, key: &[u8]) -> String {
    let limit = if key == b"RC" {
        MAX_RICH_TEXT_BYTES
    } else {
        MAX_TEXT_BYTES
    };
    dict.get::<PdfString<'_>>(key)
        .map(|value| {
            let bytes = value.as_bytes();
            let mut end = bytes.len().min(limit);
            // UTF-16 nicht mitten in einem Zeichenpaar kürzen
            if bytes.starts_with(&[0xFE, 0xFF]) && end % 2 == 1 {
                end -= 1;
            }
            decode_text(&bytes[..end])
        })
        .unwrap_or_default()
}

fn color_entry(dict: &Dict<'_>) -> String {
    let Some(values) = dict.get::<Array<'_>>(b"C") else {
        return String::new();
    };
    let components: Vec<f32> = values.iter::<f32>().take(5).collect();
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    match components.as_slice() {
        [r, g, b] => format!("#{:02x}{:02x}{:02x}", channel(*r), channel(*g), channel(*b)),
        [gray] => {
            let value = channel(*gray);
            format!("#{value:02x}{value:02x}{value:02x}")
        }
        _ => String::new(),
    }
}

/// Ankerpunkt (PDF-Koordinaten, Ursprung links unten): Markierungen = Mitte der ersten Zeile der
/// `QuadPoints`, Freitext/Freihand = Mitte, sonst linke obere Ecke von `/Rect`.
fn anchor(dict: &Dict<'_>, kind: &str, rect: Rect) -> (f64, f64) {
    if matches!(kind, "highlight" | "underline" | "strikeOut" | "squiggly") {
        if let Some(points) = dict.get::<Array<'_>>(b"QuadPoints") {
            let quad: Vec<f64> = points.iter::<f32>().take(8).map(f64::from).collect();
            if quad.len() == 8 && quad.iter().all(|v| v.is_finite()) {
                let x = quad.iter().step_by(2).sum::<f64>() / 4.0;
                let y = quad.iter().skip(1).step_by(2).sum::<f64>() / 4.0;
                return (x, y);
            }
        }
    }
    let (x0, x1) = (rect.x0.min(rect.x1), rect.x0.max(rect.x1));
    let (y0, y1) = (rect.y0.min(rect.y1), rect.y0.max(rect.y1));
    if matches!(kind, "freeText" | "ink" | "other") {
        ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
    } else {
        (x0, y1)
    }
}

fn note_id(page: usize, x: f32, y: f32, author: &str, contents: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(format!("{page}|{:.1}|{:.1}|{author}|{contents}", x, y).as_bytes());
    hasher.finalize()[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

struct RawNote {
    note: PdfNote,
    object: Option<ObjectIdentifier>,
    parent: Option<ObjectIdentifier>,
}

/// Meldung für eine Datei, die `hayro` nicht als PDF lesen kann.
pub fn unreadable_message(error: impl std::fmt::Debug) -> String {
    format!(
        "Die Datei ist kein lesbares PDF ({error:?}). Verschlüsselte PDFs werden nicht unterstützt."
    )
}

/// Liest alle Notizen eines PDFs. Fehler nur, wenn die Datei kein lesbares PDF ist.
pub fn read_notes(bytes: Vec<u8>) -> Result<PdfNotes, String> {
    let pdf = Pdf::new(Arc::new(bytes)).map_err(unreadable_message)?;
    Ok(notes_of(&pdf))
}

/// Notizen eines schon geladenen PDFs (Review M6 N4: dieselbe `Pdf`-Instanz wie für die
/// Fingerabdrücke, keine zweite Kopie der Datei).
pub fn notes_of(pdf: &Pdf) -> PdfNotes {
    let pages = pdf.pages();
    let mut raw: Vec<RawNote> = Vec::new();
    let mut truncated = false;
    let mut scanned = 0usize;
    let mut text_bytes = 0usize;
    // Review M6 M-3: dieselbe Anmerkung (Objekt) nur einmal, auch wenn sie mehrfach verwiesen wird
    let mut seen: HashSet<ObjectIdentifier> = HashSet::new();
    // Review-Nachprüfung N-5: ein `/Annots`-Feld, das mehrere Seiten teilen (`/Annots 9 0 R`), nur einmal
    // lesen – direkte Dicts darin (ohne eigene Objektnummer) würden sonst je Seite neu dekodiert.
    let mut seen_arrays: HashSet<ObjectIdentifier> = HashSet::new();
    'pages: for (page_index, page) in pages.iter().enumerate() {
        if let Some(reference) = page.raw().get_ref(b"Annots") {
            if !seen_arrays.insert(ObjectIdentifier::from(reference)) {
                continue;
            }
        }
        let Some(annotations) = page.raw().get::<Array<'_>>(b"Annots") else {
            continue;
        };
        let crop = page.intersected_crop_box();
        let rotated = !matches!(page.rotation(), hayro::hayro_syntax::page::Rotation::None);
        for item in annotations.raw_iter() {
            scanned += 1;
            if raw.len() >= MAX_NOTES || scanned > MAX_ANNOTATIONS_SCANNED {
                truncated = true;
                break 'pages;
            }
            // Nur Verweise tragen eine eigene Objektnummer (ein direktes Dict erbt die der Seite).
            let (dict, object) = match item {
                MaybeRef::Ref(reference) => {
                    let object = ObjectIdentifier::from(reference);
                    if !seen.insert(object) {
                        continue;
                    }
                    match pdf.xref().get::<Dict<'_>>(object) {
                        Some(dict) => (dict, Some(object)),
                        None => continue,
                    }
                }
                MaybeRef::NotRef(Object::Dict(dict)) => (dict, None),
                MaybeRef::NotRef(_) => continue,
            };
            let Some(subtype) = dict.get::<Name<'_>>(b"Subtype") else {
                continue;
            };
            let Some(kind) = kind_of(subtype.as_str()) else {
                continue;
            };
            let Some(rect) = dict.get::<Rect>(b"Rect") else {
                continue;
            };
            if ![rect.x0, rect.y0, rect.x1, rect.y1]
                .iter()
                .all(|value| value.is_finite())
            {
                continue;
            }
            let mut contents = text_entry(&dict, b"Contents");
            if contents.trim().is_empty() {
                contents = rich_text_to_plain(&text_entry(&dict, b"RC"));
            }
            let contents = clean_text(&contents);
            let author = clean_text(&text_entry(&dict, b"T"))
                .chars()
                .take(200)
                .collect::<String>();
            text_bytes += contents.len() + author.len();
            if text_bytes > MAX_TOTAL_TEXT_BYTES {
                truncated = true;
                break 'pages;
            }
            let (ax, ay) = anchor(&dict, kind, rect);
            // SyncTeX/Vorschau: bp ab links oben der sichtbaren Seite (endlich, begrenzt – N1)
            let x = finite_coordinate(ax - crop.x0.min(crop.x1));
            let y = finite_coordinate(crop.y0.max(crop.y1) - ay);
            let note = PdfNote {
                id: note_id(page_index, x, y, &author, &contents),
                page: page_index,
                kind: kind.to_string(),
                x,
                y,
                author,
                contents,
                modified: pdf_date(&text_entry(&dict, b"M")),
                color: color_entry(&dict),
                approximate: rotated,
                replies: Vec::new(),
            };
            let parent = dict.get_ref(b"IRT").map(ObjectIdentifier::from);
            raw.push(RawNote {
                note,
                object,
                parent,
            });
        }
    }
    PdfNotes {
        notes: build_threads(raw),
        page_count: pages.len(),
        truncated,
    }
}

/// Hängt Antworten (`/IRT`) an ihre Wurzelnotiz; Zyklen und zu tiefe Ketten werden zu eigenen Notizen.
fn build_threads(raw: Vec<RawNote>) -> Vec<PdfNote> {
    let index: HashMap<ObjectIdentifier, usize> = raw
        .iter()
        .enumerate()
        .filter_map(|(i, note)| note.object.map(|object| (object, i)))
        .collect();
    // Wurzel je Notiz bestimmen (Kette nach oben verfolgen, begrenzt).
    let root_of = |start: usize| -> usize {
        let mut current = start;
        let mut seen = vec![start];
        for _ in 0..MAX_REPLY_DEPTH {
            let Some(parent) = raw[current]
                .parent
                .and_then(|parent| index.get(&parent).copied())
            else {
                return current;
            };
            if seen.contains(&parent) {
                return start; // Zyklus
            }
            seen.push(parent);
            current = parent;
        }
        start // zu tief
    };
    let roots: Vec<usize> = (0..raw.len()).map(root_of).collect();
    let mut notes: Vec<Option<PdfNote>> = raw.into_iter().map(|entry| Some(entry.note)).collect();
    let mut replies: HashMap<usize, Vec<PdfNote>> = HashMap::new();
    for (i, root) in roots.iter().enumerate() {
        if *root != i {
            if let Some(note) = notes[i].take() {
                replies.entry(*root).or_default().push(note);
            }
        }
    }
    let mut result = Vec::new();
    for (i, note) in notes.into_iter().enumerate() {
        if let Some(mut note) = note {
            note.replies = replies.remove(&i).unwrap_or_default();
            result.push(note);
        }
    }
    // Leere Notizen ohne Antworten und ohne Markierung (z. B. leere Textnotiz) auslassen
    result.retain(|note| {
        !note.contents.is_empty()
            || !note.replies.is_empty()
            || matches!(
                note.kind.as_str(),
                "highlight" | "underline" | "strikeOut" | "squiggly" | "caret" | "ink"
            )
    });
    result
}

/// Reihenfolge zum Einfügen: Seite, dann von oben nach unten, dann links nach rechts.
pub fn sort_notes(notes: &mut [PdfNote]) {
    notes.sort_by(|a, b| {
        a.page
            .cmp(&b.page)
            .then(a.y.total_cmp(&b.y))
            .then(a.x.total_cmp(&b.x))
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Minimales PDF mit korrekter Querverweistabelle; `objects` ab Objekt 1 (1 = Katalog, 2 = Seiten).
    pub(crate) fn pdf_with(objects: &[String]) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    fn sample() -> Vec<u8> {
        let objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 9 0 R] /Count 2 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Annots [5 0 R 6 0 R 7 0 R 8 0 R 10 0 R] >>".to_string(),
            "<< /Length 0 >>\nstream\n\nendstream".to_string(),
            // Textnotiz mit UTF-16BE-Inhalt („Quelle ergänzen“) und Autor in PDFDocEncoding
            "<< /Type /Annot /Subtype /Text /Rect [100 700 120 720] /Contents <FEFF005100750065006C006C0065002000650072006700E4006E007A0065006E> /T (Betreuer \\200) /M (D:20261112103000+01'00') /C [1 0 0] /Popup 8 0 R >>".to_string(),
            // Markierung mit QuadPoints, Inhalt mit Zeilenumbruch
            "<< /Type /Annot /Subtype /Highlight /Rect [50 400 300 420] /QuadPoints [50 420 300 420 50 400 300 400] /Contents (Zeile 1\\rZeile 2) /T (B) >>".to_string(),
            // Antwort auf 5
            "<< /Type /Annot /Subtype /Text /Rect [100 700 120 720] /Contents (erledigt) /T (Studentin) /IRT 5 0 R >>".to_string(),
            // Popup gehört zu 5 → kein eigener Eintrag
            "<< /Type /Annot /Subtype /Popup /Rect [200 600 400 700] /Parent 5 0 R >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Rotate 90 /Contents 4 0 R /Annots [11 0 R] >>".to_string(),
            // Link (kein Kommentar)
            "<< /Type /Annot /Subtype /Link /Rect [0 0 10 10] >>".to_string(),
            "<< /Type /Annot /Subtype /FreeText /Rect [100 100 200 140] /RC (<body><p>Rich &amp; Text</p><p>zwei</p></body>) >>".to_string(),
        ];
        pdf_with(&objects)
    }

    #[test]
    fn decodes_pdf_text_strings() {
        assert_eq!(decode_text(&[0xFE, 0xFF, 0x00, 0xE4, 0x20, 0xAC]), "ä€");
        assert_eq!(decode_text(&[0xEF, 0xBB, 0xBF, 0xC3, 0xBC]), "ü");
        assert_eq!(decode_text(&[0x80, 0x84, 0xA0, 0xE4, 0x8D]), "•—€ä“");
        // ungerade Länge in UTF-16 → kein Absturz
        assert_eq!(decode_text(&[0xFE, 0xFF, 0x00]), "\u{0}");
        assert_eq!(clean_text("a\r\nb\rc\u{0007}\td"), "a\nb\nc d");
        assert_eq!(rich_text_to_plain("<p>a &amp; b</p><p>c</p>"), "a & b\nc\n");
        assert_eq!(pdf_date("D:20261112103000+01'00'"), "2026-11-12T10:30:00");
        assert_eq!(pdf_date("D:2026"), "");
    }

    #[test]
    fn reads_notes_with_replies_and_skips_links_and_popups() {
        let result = read_notes(sample()).expect("lesbar");
        assert_eq!(result.page_count, 2);
        assert!(!result.truncated);
        let kinds: Vec<&str> = result.notes.iter().map(|note| note.kind.as_str()).collect();
        assert_eq!(
            kinds,
            vec!["text", "highlight", "freeText"],
            "{:?}",
            result.notes
        );
        let text = &result.notes[0];
        assert_eq!(text.contents, "Quelle ergänzen");
        assert_eq!(text.author, "Betreuer •");
        assert_eq!(text.modified, "2026-11-12T10:30:00");
        assert_eq!(text.color, "#ff0000");
        assert_eq!((text.x, text.y), (100.0, 122.0), "linke obere Ecke ab oben");
        assert_eq!(text.replies.len(), 1);
        assert_eq!(text.replies[0].contents, "erledigt");
        let highlight = &result.notes[1];
        assert_eq!(highlight.contents, "Zeile 1\nZeile 2");
        assert_eq!(
            (highlight.x, highlight.y),
            (175.0, 432.0),
            "Mitte der Markierung"
        );
        let free = &result.notes[2];
        assert_eq!(free.page, 1);
        assert_eq!(free.contents, "Rich & Text\nzwei");
        assert!(free.approximate, "gedrehte Seite");
    }

    #[test]
    fn reply_cycles_and_garbage_do_not_hang_or_panic() {
        let objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Annots [4 0 R 5 0 R 6 0 R 7 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Text /Rect [1 1 2 2] /Contents (A) /IRT 5 0 R >>".to_string(),
            "<< /Type /Annot /Subtype /Text /Rect [1 1 2 2] /Contents (B) /IRT 4 0 R >>".to_string(),
            "<< /Type /Annot /Subtype /Text /Contents (ohne Rect) >>".to_string(),
            "(kein Dict)".to_string(),
        ];
        let result = read_notes(pdf_with(&objects)).expect("lesbar");
        let mut texts: Vec<&str> = result
            .notes
            .iter()
            .map(|note| note.contents.as_str())
            .collect();
        texts.sort();
        assert_eq!(texts, vec!["A", "B"], "Zyklus → zwei eigene Notizen");
        assert!(read_notes(b"kein pdf".to_vec()).is_err());
    }

    #[test]
    fn limits_number_of_notes() {
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        ];
        let count = MAX_NOTES + 3;
        let annots: Vec<String> = (0..count).map(|i| format!("{} 0 R", i + 4)).collect();
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Annots [{}] >>",
            annots.join(" ")
        ));
        for i in 0..count {
            objects.push(format!(
                "<< /Type /Annot /Subtype /Text /Rect [1 1 2 2] /Contents (n{i}) >>"
            ));
        }
        let result = read_notes(pdf_with(&objects)).expect("lesbar");
        assert_eq!(result.notes.len(), MAX_NOTES);
        assert!(result.truncated);
    }

    #[test]
    fn limits_text_length_and_scanned_annotations() {
        // Review M6: sehr lange Texte werden vor dem Dekodieren gekürzt (UTF-16 paarweise)
        let long_hex = format!("FEFF{}", "00E4".repeat(MAX_TEXT_BYTES));
        let objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Annots [4 0 R] >>".to_string(),
            format!("<< /Type /Annot /Subtype /Text /Rect [1 1 2 2] /Contents <{long_hex}> >>"),
        ];
        let result = read_notes(pdf_with(&objects)).expect("lesbar");
        let contents = &result.notes[0].contents;
        assert_eq!(contents.chars().count(), MAX_TEXT);
        assert!(contents.chars().all(|c| c == 'ä'), "kein halbes Zeichen");
        // Annots-Feld mit sehr vielen (auch wiederholten) Verweisen ohne Notiz: Grenze statt Endlosarbeit
        let links = vec!["4 0 R"; MAX_ANNOTATIONS_SCANNED + 1].join(" ");
        let objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Annots [{links}] >>"),
            "<< /Type /Annot /Subtype /Link /Rect [0 0 10 10] >>".to_string(),
        ];
        let result = read_notes(pdf_with(&objects)).expect("lesbar");
        assert!(result.notes.is_empty());
        assert!(result.truncated);
    }

    /// Review M6 M-3: dieselbe Anmerkung, tausendfach verwiesen, zählt einmal; direkte Dicts (ohne
    /// eigene Objektnummer) werden nicht fälschlich zusammengelegt.
    #[test]
    fn repeated_annotation_references_count_once() {
        let long = "x".repeat(MAX_TEXT);
        let refs = vec!["4 0 R"; 3000].join(" ");
        let objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Annots [{refs}] >>"),
            format!("<< /Type /Annot /Subtype /Text /Rect [1 1 2 2] /Contents ({long}) >>"),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Annots [<< /Subtype /Text /Rect [1 1 2 2] /Contents (eins) >> << /Subtype /Text /Rect [3 3 4 4] /Contents (zwei) >> 4 0 R] >>".to_string(),
        ];
        let result = read_notes(pdf_with(&objects)).expect("lesbar");
        let texts: Vec<&str> = result
            .notes
            .iter()
            .map(|note| note.contents.as_str())
            .filter(|text| text.len() < 10)
            .collect();
        assert_eq!(result.notes.len(), 3, "{texts:?}");
        assert_eq!(texts, vec!["eins", "zwei"]);
        assert!(!result.truncated);
    }

    /// Review M6 M-3: Gesamtbudget für Notiztext begrenzt die Antwort des Kindprozesses.
    #[test]
    fn total_text_is_limited() {
        let long = "y".repeat(MAX_TEXT);
        let count = MAX_TOTAL_TEXT_BYTES / MAX_TEXT + 20;
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        ];
        let annots: Vec<String> = (0..count).map(|i| format!("{} 0 R", i + 4)).collect();
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Annots [{}] >>",
            annots.join(" ")
        ));
        for _ in 0..count {
            objects.push(format!(
                "<< /Type /Annot /Subtype /Text /Rect [1 1 2 2] /Contents ({long}) >>"
            ));
        }
        let result = read_notes(pdf_with(&objects)).expect("lesbar");
        assert!(result.truncated);
        assert_eq!(result.notes.len(), MAX_TOTAL_TEXT_BYTES / MAX_TEXT);
        let total: usize = result.notes.iter().map(|note| note.contents.len()).sum();
        assert!(total <= MAX_TOTAL_TEXT_BYTES);
    }

    /// Review M6 N1: riesige Koordinaten (über dem f32-Bereich) werden begrenzt – die JSON-Antwort
    /// bleibt lesbar (unendliche Werte würden als `null` geschrieben).
    #[test]
    fn huge_coordinates_stay_finite_and_serializable() {
        // 3e38 passt noch in f32, die Differenz zur Seitenecke (-3e38) nicht mehr
        let huge = format!("3{}", "0".repeat(38));
        let objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [-{huge} 0 595 842] /Annots [4 0 R 5 0 R] >>"),
            format!("<< /Type /Annot /Subtype /Text /Rect [{huge} 0 {huge} 1] /Contents (weit) >>"),
            format!(
                "<< /Type /Annot /Subtype /FreeText /Rect [0 -{huge} 10 10] /Contents (tief) >>"
            ),
        ];
        let result = read_notes(pdf_with(&objects)).expect("lesbar");
        assert!(!result.notes.is_empty(), "{result:?}");
        for note in &result.notes {
            assert!(note.x.is_finite() && note.y.is_finite(), "{note:?}");
            assert!(note.x <= MAX_COORDINATE as f32 && note.y <= MAX_COORDINATE as f32);
        }
        let text = serde_json::to_string(&result).expect("json");
        assert!(!text.contains("null"), "{text}");
        let back: PdfNotes = serde_json::from_str(&text).expect("wieder lesbar");
        assert_eq!(back, result);
        assert_eq!(finite_coordinate(f64::NAN), 0.0);
        assert_eq!(finite_coordinate(f64::INFINITY), MAX_COORDINATE as f32);
        assert_eq!(finite_coordinate(-5.0), 0.0);
    }

    /// Review-Nachprüfung N-5: Teilen viele Seiten dasselbe `/Annots`-Feld (mit direkten Dicts und
    /// großem `/RC`), wird es nur einmal gelesen – keine Notiz je Seite.
    #[test]
    fn shared_annotation_array_is_read_once() {
        let rich = format!("<body><p>{}</p></body>", "z".repeat(MAX_TEXT));
        let pages = 50;
        let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", i + 4)).collect();
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            format!(
                "<< /Type /Pages /Kids [{}] /Count {pages} >>",
                kids.join(" ")
            ),
            format!("[<< /Subtype /FreeText /Rect [1 1 2 2] /RC ({rich}) >> << /Subtype /Text /Rect [3 3 4 4] /Contents (kurz) >>]"),
        ];
        for _ in 0..pages {
            objects.push(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Annots 3 0 R >>".to_string(),
            );
        }
        let result = read_notes(pdf_with(&objects)).expect("lesbar");
        assert_eq!(result.page_count, pages);
        assert_eq!(result.notes.len(), 2, "nur die erste Seite");
        assert!(result.notes.iter().all(|note| note.page == 0));
        assert!(!result.truncated);
    }
}
