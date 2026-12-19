//! Zeichenkodierung beim Lesen fremder Textdateien (LaTeX, CSV, BibTeX).
//!
//! Erkannt werden BOM (UTF-8, UTF-16 LE/BE), gültiges UTF-8 und sonst Windows-1252
//! (Latin-1 ist bis auf 0x80–0x9F eine Teilmenge davon). Kein Raten über Inhalte.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1252,
}

/// Windows-1252 für 0x80–0x9F; nicht belegte Stellen bleiben das gleiche Steuerzeichen.
const CP1252_HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let units = bytes.chunks_exact(2).map(|pair| {
        if little_endian {
            u16::from_le_bytes([pair[0], pair[1]])
        } else {
            u16::from_be_bytes([pair[0], pair[1]])
        }
    });
    char::decode_utf16(units)
        .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// Dekodiert `bytes`; die Kodierung wird mitgeliefert (zum Zurückschreiben).
pub fn decode(bytes: &[u8]) -> (String, Encoding) {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return (
            String::from_utf8_lossy(rest).into_owned(),
            Encoding::Utf8Bom,
        );
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return (decode_utf16(rest, true), Encoding::Utf16Le);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return (decode_utf16(rest, false), Encoding::Utf16Be);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => (text.to_string(), Encoding::Utf8),
        Err(_) => (
            bytes
                .iter()
                .map(|&byte| match byte {
                    0x80..=0x9F => CP1252_HIGH[(byte - 0x80) as usize],
                    _ => byte as char,
                })
                .collect(),
            Encoding::Windows1252,
        ),
    }
}

/// Kodiert `text` zurück; `None`, wenn ein Zeichen in der Kodierung nicht darstellbar ist.
pub fn encode(text: &str, encoding: Encoding) -> Option<Vec<u8>> {
    match encoding {
        Encoding::Utf8 => Some(text.as_bytes().to_vec()),
        Encoding::Utf8Bom => {
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(text.as_bytes());
            Some(bytes)
        }
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let little = encoding == Encoding::Utf16Le;
            let mut bytes = if little {
                vec![0xFF, 0xFE]
            } else {
                vec![0xFE, 0xFF]
            };
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&if little {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                });
            }
            Some(bytes)
        }
        Encoding::Windows1252 => text
            .chars()
            .map(|character| {
                let code = character as u32;
                if code < 0x80 || (0xA0..=0xFF).contains(&code) {
                    return Some(code as u8);
                }
                CP1252_HIGH
                    .iter()
                    .position(|&candidate| candidate == character)
                    .map(|index| 0x80 + index as u8)
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_bom_and_utf8() {
        assert_eq!(
            decode(b"\xEF\xBB\xBFh\xC3\xA4"),
            ("hä".into(), Encoding::Utf8Bom)
        );
        assert_eq!(
            decode("grüße €".as_bytes()),
            ("grüße €".into(), Encoding::Utf8)
        );
        assert_eq!(decode(b""), (String::new(), Encoding::Utf8));
    }

    #[test]
    fn decodes_utf16_with_bom() {
        let le = [0xFF, 0xFE, b'A', 0, 0xAC, 0x20, 0x3D, 0xD8, 0x00, 0xDE];
        assert_eq!(decode(&le), ("A€😀".into(), Encoding::Utf16Le));
        let be = [0xFE, 0xFF, 0, b'A', 0x20, 0xAC];
        assert_eq!(decode(&be), ("A€".into(), Encoding::Utf16Be));
        // ungerade Länge und lose Ersatzzeichen: keine Panik
        assert_eq!(decode(&[0xFF, 0xFE, b'A']).0, "");
        assert_eq!(decode(&[0xFF, 0xFE, 0x3D, 0xD8]).0, "\u{fffd}");
    }

    #[test]
    fn falls_back_to_windows_1252() {
        let bytes = [0x80, b' ', 0x84, b'a', 0x93, b' ', 0xE4, 0x96, 0x81];
        let (text, encoding) = decode(&bytes);
        assert_eq!(encoding, Encoding::Windows1252);
        assert_eq!(text, "€ „a“ ä–\u{81}");
    }

    #[test]
    fn round_trips_through_encode() {
        for encoding in [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
        ] {
            let bytes = encode("Größe € 😀", encoding).unwrap();
            assert_eq!(decode(&bytes), ("Größe € 😀".into(), encoding));
        }
        let bytes = encode("„Größe“ €", Encoding::Windows1252).unwrap();
        assert_eq!(decode(&bytes).0, "„Größe“ €");
        assert_eq!(encode("😀", Encoding::Windows1252), None);
        assert_eq!(encode("ł", Encoding::Windows1252), None);
    }
}
