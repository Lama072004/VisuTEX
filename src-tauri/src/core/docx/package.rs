//! Word-Paket (OPC/ZIP) lesen – mit Grenzen gegen Zip-Bomben und ohne Dateisystem.
//!
//! Teile werden **bei Bedarf** gelesen (Medien, die das Dokument nicht benutzt, kosten nichts),
//! jeder Teil höchstens [`MAX_PART`] Byte, alle zusammen höchstens [`MAX_TOTAL`] Byte. Teilnamen
//! sind in OPC unabhängig von Groß-/Kleinschreibung; Namen mit `..`, `\` oder leeren Abschnitten
//! werden nie aufgelöst. Nichts wird entpackt oder geschrieben.

use super::xml::{self, Ns};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{Cursor, Read};

/// Höchstzahl der Einträge im ZIP.
pub const MAX_ENTRIES: usize = 10_000;
/// Größter einzelner Teil (entpackt).
pub const MAX_PART: u64 = 64 * 1024 * 1024;
/// Summe aller gelesenen Teile (entpackt).
pub const MAX_TOTAL: u64 = 256 * 1024 * 1024;
/// Größtes Verhältnis entpackt/gepackt für Teile über 1 MiB (Zip-Bombe).
pub const MAX_RATIO: u64 = 400;

/// Beziehung aus einer `.rels`-Datei.
#[derive(Clone, Debug, PartialEq)]
pub struct Relationship {
    pub id: String,
    /// Letzter Abschnitt des Typs, z. B. `image`, `hyperlink`, `footnotes`.
    pub kind: String,
    /// Aufgelöster Teilname (ohne führenden `/`) bzw. Adresse bei externen Zielen.
    pub target: String,
    pub external: bool,
}

pub struct Package<'a> {
    archive: RefCell<zip::ZipArchive<Cursor<&'a [u8]>>>,
    /// Teilname klein geschrieben → Index im ZIP
    names: HashMap<String, usize>,
    read_total: Cell<u64>,
}

fn normalized_name(name: &str) -> Option<String> {
    let name = name.trim_start_matches('/');
    if name.is_empty()
        || name.contains('\\')
        || name.contains('\0')
        || name
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return None;
    }
    Some(name.to_ascii_lowercase())
}

/// Löst ein relatives Beziehungsziel zum Teilnamen auf (`media/a.png` neben `word/document.xml`
/// → `word/media/a.png`). `..` darf nicht über die Paketwurzel hinaus.
pub fn resolve_target(source_part: &str, target: &str) -> Option<String> {
    let target = target.split(['#', '?']).next().unwrap_or("");
    let mut segments: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        let mut base: Vec<&str> = source_part.split('/').collect();
        base.pop();
        base
    };
    for segment in target.trim_start_matches('/').split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            other => segments.push(other),
        }
    }
    let joined = segments.join("/");
    (!joined.is_empty()).then_some(joined)
}

/// Eintragszahl laut Verzeichnisende (EOCD, bei ZIP64 aus dem ZIP64-Verzeichnisende) – **vor**
/// dem Einlesen des Zentralverzeichnisses geprüft, damit eine präparierte Angabe (Millionen
/// Einträge) gar nicht erst eingelesen wird. Ein falsches Verzeichnisende im ZIP-Kommentar
/// könnte das echte verdecken (welches der ZIP-Leser nimmt, entscheidet er selbst): darum zählt
/// das **Maximum aller** Kandidaten in den letzten 64 KiB. `None`: kein Verzeichnisende gefunden
/// (dann entscheidet der ZIP-Leser).
fn declared_entries(bytes: &[u8]) -> Option<u64> {
    let last = bytes.len().checked_sub(22)?;
    let first = last.saturating_sub(65_535);
    (first..=last)
        .filter(|&at| bytes.get(at..at + 4) == Some(b"PK\x05\x06".as_slice()))
        .filter_map(|at| entries_at(bytes, at))
        .max()
}

/// Eintragszahl des Verzeichnisendes an `eocd`.
fn entries_at(bytes: &[u8], eocd: usize) -> Option<u64> {
    const LOCATOR: &[u8] = b"PK\x06\x07";
    const EOCD64: &[u8] = b"PK\x06\x06";
    let u16_at = |at: usize| {
        bytes
            .get(at..at + 2)
            .map(|b| u64::from(u16::from_le_bytes([b[0], b[1]])))
    };
    let u64_at = |at: usize| {
        let b = bytes.get(at..at + 8)?;
        let mut array = [0u8; 8];
        array.copy_from_slice(b);
        Some(u64::from_le_bytes(array))
    };
    let u32_at = |at: usize| {
        bytes
            .get(at..at + 4)
            .map(|b| u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])))
    };
    // zufällige Signatur in gepackten Daten: das Zentralverzeichnis muss vor dem Ende liegen
    // (ohne das könnte auch der ZIP-Leser es nicht lesen); ZIP64-Platzhalter zählen immer
    let (size, offset) = (u32_at(eocd + 12)?, u32_at(eocd + 16)?);
    if size != 0xFFFF_FFFF && offset != 0xFFFF_FFFF && offset + size > eocd as u64 {
        return None;
    }
    // Einträge auf dieser Platte und insgesamt: der größere Wert zählt
    let entries = u16_at(eocd + 8)?.max(u16_at(eocd + 10)?);
    if entries != 0xFFFF {
        return Some(entries);
    }
    // ZIP64: Locator direkt vor dem Verzeichnisende, darin die Lage des ZIP64-Verzeichnisendes
    let locator = eocd.checked_sub(20)?;
    if bytes.get(locator..locator + 4) != Some(LOCATOR) {
        return Some(entries);
    }
    let Ok(record) = usize::try_from(u64_at(locator + 8)?) else {
        return Some(u64::MAX);
    };
    if bytes.get(record..record + 4) != Some(EOCD64) {
        return Some(u64::MAX);
    }
    Some(u64_at(record + 32).unwrap_or(u64::MAX))
}

impl<'a> Package<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, String> {
        if declared_entries(bytes).is_some_and(|entries| entries > MAX_ENTRIES as u64) {
            return Err("Das Word-Dokument enthält zu viele Einträge.".into());
        }
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| {
            "Die Datei ist kein gültiges Word-Dokument (.docx ist ein ZIP-Archiv).".to_string()
        })?;
        if archive.len() > MAX_ENTRIES {
            return Err("Das Word-Dokument enthält zu viele Einträge.".into());
        }
        let mut names = HashMap::new();
        for index in 0..archive.len() {
            let Ok(entry) = archive.by_index_raw(index) else {
                continue;
            };
            if entry.is_dir() {
                continue;
            }
            if let Some(normalized) = normalized_name(entry.name()) {
                // doppelte Namen: der erste gilt
                names.entry(normalized).or_insert(index);
            }
        }
        Ok(Self {
            archive: RefCell::new(archive),
            names,
            read_total: Cell::new(0),
        })
    }

    /// Alle Dateinamen des Pakets (klein geschrieben, ohne Ordner).
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.names.keys().cloned().collect();
        names.sort();
        names
    }

    pub fn has(&self, part: &str) -> bool {
        normalized_name(part).is_some_and(|name| self.names.contains_key(&name))
    }

    /// Bytes eines Teils (None: nicht vorhanden).
    pub fn bytes(&self, part: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(index) = normalized_name(part).and_then(|name| self.names.get(&name).copied())
        else {
            return Ok(None);
        };
        let mut archive = self.archive.borrow_mut();
        let mut entry = archive
            .by_index(index)
            .map_err(|_| format!("Teil „{part}“ im Word-Dokument ist beschädigt."))?;
        let declared = entry.size();
        let compressed = entry.compressed_size().max(1);
        if declared > MAX_PART {
            return Err(format!("Teil „{part}“ im Word-Dokument ist zu groß."));
        }
        if declared > 1024 * 1024 && declared / compressed > MAX_RATIO {
            return Err("Das Word-Dokument ist ungewöhnlich stark gepackt (Zip-Bombe?).".into());
        }
        let remaining = MAX_TOTAL.saturating_sub(self.read_total.get());
        let limit = MAX_PART.min(remaining);
        let mut data = Vec::new();
        (&mut entry)
            .take(limit + 1)
            .read_to_end(&mut data)
            .map_err(|_| format!("Teil „{part}“ im Word-Dokument ist beschädigt."))?;
        if data.len() as u64 > limit {
            return Err("Das Word-Dokument ist zu groß zum Einlesen.".into());
        }
        self.read_total
            .set(self.read_total.get() + data.len() as u64);
        Ok(Some(data))
    }

    /// Text eines XML-Teils (UTF-8 oder UTF-16 mit BOM).
    pub fn text(&self, part: &str) -> Result<Option<String>, String> {
        let Some(bytes) = self.bytes(part)? else {
            return Ok(None);
        };
        xml::decode(&bytes)
            .map(Some)
            .ok_or_else(|| format!("Teil „{part}“ ist kein gültiger Text (Kodierung)."))
    }

    /// Beziehungen eines Teils (`word/document.xml` → `word/_rels/document.xml.rels`).
    pub fn relationships(&self, part: &str) -> Result<Vec<Relationship>, String> {
        let (directory, file) = match part.rsplit_once('/') {
            Some((directory, file)) => (format!("{directory}/"), file),
            None => (String::new(), part),
        };
        let rels_part = format!("{directory}_rels/{file}.rels");
        let Some(text) = self.text(&rels_part)? else {
            return Ok(Vec::new());
        };
        let document = xml::parse(&text)?;
        let mut result = Vec::new();
        for node in document
            .root_element()
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
        {
            let id = node.attribute("Id").unwrap_or("").to_string();
            let kind = node
                .attribute("Type")
                .unwrap_or("")
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string();
            let raw_target = node.attribute("Target").unwrap_or("");
            let external = node
                .attribute("TargetMode")
                .is_some_and(|mode| mode.eq_ignore_ascii_case("External"));
            let target = if external {
                raw_target.to_string()
            } else {
                match resolve_target(part, &percent_decode(raw_target)) {
                    Some(target) => target,
                    None => continue,
                }
            };
            if id.is_empty() {
                continue;
            }
            result.push(Relationship {
                id,
                kind,
                target,
                external,
            });
        }
        Ok(result)
    }

    /// Hauptdokument laut `_rels/.rels` (Rückfall `word/document.xml`).
    pub fn main_document(&self) -> Result<String, String> {
        let root = self.relationships("")?;
        if let Some(main) = root
            .iter()
            .find(|rel| rel.kind == "officeDocument" && !rel.external)
        {
            if self.has(&main.target) {
                return Ok(main.target.clone());
            }
        }
        if self.has("word/document.xml") {
            return Ok("word/document.xml".into());
        }
        Err("Kein Word-Dokument: word/document.xml fehlt.".into())
    }
}

/// `%20` usw. in Beziehungszielen.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = |byte: u8| (byte as char).to_digit(16);
            if let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                out.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

/// Zielt die Beziehung auf ein Bild/eine Formel-Grafik usw.?
pub fn rel_target<'r>(rels: &'r [Relationship], id: &str) -> Option<&'r Relationship> {
    rels.iter().find(|rel| rel.id == id)
}

/// Namensraum-Prüfung für `r:id`-Attribute an beliebigen Knoten.
pub fn rel_id<'d>(node: roxmltree::Node<'d, 'd>, local: &str) -> Option<&'d str> {
    xml::attr_ns(node, Ns::R, local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::docx::test_support::zip_of;

    #[test]
    fn declared_entry_count_is_checked_before_reading_the_directory() {
        let mut bytes = zip_of(&[("word/document.xml", b"<x/>")]);
        assert_eq!(declared_entries(&bytes), Some(1));
        assert!(Package::open(&bytes).is_ok());
        // Verzeichnisende ohne Kommentar: die letzten 22 Byte; Gesamtzahl bei +10
        let eocd = bytes.len() - 22;
        bytes[eocd + 8..eocd + 12].copy_from_slice(&[0x60, 0xEA, 0x60, 0xEA]);
        assert_eq!(declared_entries(&bytes), Some(60_000));
        assert!(Package::open(&bytes).is_err_and(|error| error.contains("zu viele")));
        // ZIP64-Kennung ohne gültigen ZIP64-Teil: Zahl unbekannt groß → bleibt ungelesen bzw. abgelehnt
        bytes[eocd + 8..eocd + 12].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
        assert!(Package::open(&bytes).is_err());
        assert_eq!(declared_entries(b"kein zip"), None);
    }

    /// Nachprüfung N1: ein falsches Verzeichnisende im Kommentar darf das echte nicht verdecken.
    #[test]
    fn fake_end_record_in_comment_does_not_hide_the_real_count() {
        let mut bytes = zip_of(&[("word/document.xml", b"<x/>")]);
        let eocd = bytes.len() - 22;
        let mut fake = bytes[eocd..].to_vec();
        // echtes Verzeichnisende: 60 000 Einträge, Kommentar = das falsche Verzeichnisende
        bytes[eocd + 8..eocd + 12].copy_from_slice(&[0x60, 0xEA, 0x60, 0xEA]);
        bytes[eocd + 20..eocd + 22].copy_from_slice(&22u16.to_le_bytes());
        fake[8..12].copy_from_slice(&[1, 0, 1, 0]);
        bytes.extend_from_slice(&fake);
        assert_eq!(declared_entries(&bytes), Some(60_000));
        assert!(Package::open(&bytes).is_err_and(|error| error.contains("zu viele")));
        // eine zufällige Signatur mit unmöglicher Verzeichnislage zählt nicht
        let mut plain = zip_of(&[("word/document.xml", b"<x/>")]);
        let eocd = plain.len() - 22;
        let mut noise = b"PK\x05\x06".to_vec();
        noise.extend_from_slice(&[0, 0, 0, 0, 0xFF, 0xFE, 0xFF, 0xFE]);
        noise.extend_from_slice(&u32::MAX.wrapping_sub(1).to_le_bytes());
        noise.extend_from_slice(&u32::MAX.wrapping_sub(1).to_le_bytes());
        noise.extend_from_slice(&[0, 0]);
        plain[eocd + 20..eocd + 22].copy_from_slice(&(noise.len() as u16).to_le_bytes());
        plain.extend_from_slice(&noise);
        assert_eq!(declared_entries(&plain), Some(1));
    }

    #[test]
    fn resolves_targets_inside_the_package_only() {
        assert_eq!(
            resolve_target("word/document.xml", "media/a.png").as_deref(),
            Some("word/media/a.png")
        );
        assert_eq!(
            resolve_target("word/document.xml", "/word/x.xml").as_deref(),
            Some("word/x.xml")
        );
        assert_eq!(
            resolve_target("word/document.xml", "../customXml/item1.xml").as_deref(),
            Some("customXml/item1.xml")
        );
        assert_eq!(
            resolve_target("word/document.xml", "../../etc/passwd"),
            None
        );
        assert_eq!(
            resolve_target("", "word/document.xml").as_deref(),
            Some("word/document.xml")
        );
    }

    #[test]
    fn rejects_garbage_and_finds_main_document() {
        assert!(Package::open(b"kein zip").is_err());
        let bytes = zip_of(&[
            (
                "_rels/.rels",
                br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="Word/Document.xml"/></Relationships>"#,
            ),
            ("word/document.xml", b"<x/>"),
            ("../boese.xml", b"<x/>"),
        ]);
        let package = Package::open(&bytes).expect("öffnet");
        // Groß-/Kleinschreibung egal (OPC)
        assert_eq!(
            package.main_document().expect("gefunden"),
            "Word/Document.xml"
        );
        assert!(package.has("word/document.xml"));
        assert!(!package.has("../boese.xml"));
        assert_eq!(package.bytes("../boese.xml").expect("ok"), None);
    }

    #[test]
    fn zip_bomb_is_rejected() {
        let big = vec![b'a'; 8 * 1024 * 1024];
        let bytes = zip_of(&[("word/document.xml", &big)]);
        let package = Package::open(&bytes).expect("öffnet");
        let error = package.bytes("word/document.xml").expect_err("Bombe");
        assert!(error.contains("Zip-Bombe"), "{error}");
    }

    #[test]
    fn total_limit_is_enforced() {
        let package_bytes = zip_of(&[("a.bin", &[1u8; 1024]), ("b.bin", &[2u8; 1024])]);
        let package = Package::open(&package_bytes).expect("öffnet");
        package.read_total.set(MAX_TOTAL - 1500);
        assert!(package.bytes("a.bin").expect("ok").is_some());
        assert!(package.bytes("b.bin").is_err());
    }

    #[test]
    fn relationships_resolve_and_mark_external() {
        let bytes = zip_of(&[
            (
                "word/_rels/document.xml.rels",
                br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
                <Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/bild%201.png"/>
                <Relationship Id="rId6" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/" TargetMode="External"/>
                <Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../../../x.png"/>
                </Relationships>"#,
            ),
        ]);
        let package = Package::open(&bytes).expect("öffnet");
        let rels = package.relationships("word/document.xml").expect("rels");
        assert_eq!(rels.len(), 2);
        assert_eq!(rels[0].target, "word/media/bild 1.png");
        assert_eq!(rels[0].kind, "image");
        assert!(rels[1].external);
    }
}
