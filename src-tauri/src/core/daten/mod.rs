//! Verknüpfte Daten (CSV/Excel) – Tabellen aus fremden Dateien lesen und als Text ausgeben.
//!
//! - `csv`: CSV/TSV/TXT nach RFC 4180 mit Trennzeichen-Erkennung (Zeilenumbrüche in
//!   Anführungszeichen, BOM, leere Zellen).
//! - `xlsx`: Excel-Arbeitsmappen (eigener Leser über das geprüfte ZIP/XML des Word-Imports).
//! - `ods`: LibreOffice-Tabellen (ebenso).
//!
//! Die Werte stehen **eingefroren** in der `.tex`; die Verknüpfung ([`DataLink`]) daneben erlaubt
//! das erneute Auslesen. Alles hier ist rein (keine Dateizugriffe) und panikfrei für beliebige
//! Eingaben.

pub mod csv;
pub mod marker;
pub mod ods;
pub mod xlsx;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Größte gelesene Datendatei.
pub const MAX_FILE: u64 = 50 * 1024 * 1024;
/// Höchstzahl belegter Zellen je Datei.
pub const MAX_CELLS: usize = 1_000_000;
/// Größter Bereich, der in eine Tabelle übernommen wird.
pub const MAX_ROWS: usize = 5_000;
pub const MAX_COLUMNS: usize = 64;
/// Letzte Zeile/Spalte eines Excel-Blatts (`XFD1048576`).
const SHEET_ROWS: u32 = 1_048_576;
const SHEET_COLUMNS: u32 = 16_384;

/// Darstellung der Zahlen; `None` übernimmt die Vorgabe der Datei bzw. der Dokumentsprache.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NumberFormat {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimal_comma: Option<bool>,
    pub thousands: bool,
    pub percent: bool,
}

/// Verknüpfung zu einem Bereich einer Datendatei im Projekt.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DataLink {
    /// relativ zum Projektordner, z. B. `Daten/messung.xlsx`
    pub file: String,
    /// Blattname (xlsx); `None` = erstes Blatt
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// `A1:D20`, `B3` oder `None` = benutzter Bereich
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<String>,
    /// erste Zeile ist eine Kopfzeile
    pub header: bool,
    pub format: NumberFormat,
    /// Fingerabdruck der zuletzt übernommenen Werte
    pub fingerprint: String,
}

/// Zahlenformat, das die Datei selbst für eine Zelle vorgibt.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NumberStyle {
    pub decimals: Option<u8>,
    pub percent: bool,
    pub thousands: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DateValue {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    /// Format zeigt ein Datum bzw. eine Uhrzeit
    pub has_date: bool,
    pub has_time: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Text(String),
    Number(f64, NumberStyle),
    Date(DateValue),
    Bool(bool),
    Error(String),
}

/// Ein Blatt; Zellen nur, soweit belegt (Schlüssel: Zeile, Spalte ab 0).
#[derive(Clone, Debug, Default)]
pub struct Sheet {
    pub name: String,
    pub cells: BTreeMap<(u32, u32), Cell>,
    pub warnings: Vec<String>,
}

impl Sheet {
    /// Belegter Bereich (erste und letzte Zeile/Spalte).
    pub fn extent(&self) -> Option<((u32, u32), (u32, u32))> {
        let mut keys = self.cells.keys();
        let &(first_row, first_column) = keys.next()?;
        let mut result = ((first_row, first_column), (first_row, first_column));
        for &(row, column) in keys {
            result.0 = (result.0 .0.min(row), result.0 .1.min(column));
            result.1 = (result.1 .0.max(row), result.1 .1.max(column));
        }
        Some(result)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Csv,
    Xlsx,
    Ods,
}

impl FileKind {
    pub fn from_path(path: &str) -> Result<Self, String> {
        let extension = path
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase())
            .unwrap_or_default();
        match extension.as_str() {
            "csv" | "tsv" | "txt" => Ok(Self::Csv),
            "xlsx" | "xlsm" => Ok(Self::Xlsx),
            "ods" => Ok(Self::Ods),
            "xls" => Err(
                "Dieses Format wird nicht gelesen. Bitte als .xlsx, .ods oder .csv speichern.".into(),
            ),
            _ => Err(
                "Verknüpft werden können CSV-, TSV-, TXT-, Excel- (.xlsx) und LibreOffice-Dateien (.ods)."
                    .into(),
            ),
        }
    }
}

/// Liest alle Blätter einer Datei (CSV: genau eines).
pub fn read(bytes: &[u8], kind: FileKind) -> Result<Vec<Sheet>, String> {
    if bytes.len() as u64 > MAX_FILE {
        return Err("Die Datendatei ist zu groß (höchstens 50 MB).".into());
    }
    match kind {
        FileKind::Csv => Ok(vec![read_csv(bytes)?]),
        FileKind::Xlsx => xlsx::read(bytes),
        FileKind::Ods => ods::read(bytes),
    }
}

fn read_csv(bytes: &[u8]) -> Result<Sheet, String> {
    let (text, _) = super::encoding::decode(bytes);
    let rows = csv::parse_bounded(
        &text,
        csv::detect_separator(&text),
        2 * MAX_CELLS,
        SHEET_ROWS as usize,
    )
    .ok_or("Die Datendatei enthält zu viele Zellen.")?;
    let mut sheet = Sheet::default();
    for (row, cells) in rows.into_iter().enumerate() {
        for (column, value) in cells.into_iter().enumerate() {
            if value.is_empty() {
                continue;
            }
            if sheet.cells.len() >= MAX_CELLS {
                return Err("Die Datendatei enthält zu viele Zellen.".into());
            }
            sheet
                .cells
                .insert((row as u32, column as u32), Cell::Text(value));
        }
    }
    Ok(sheet)
}

/// `B3` → (2, 1); `$`-Zeichen sind erlaubt.
pub(crate) fn parse_cell(text: &str) -> Option<(u32, u32)> {
    let text = text.trim();
    let text = text.strip_prefix('$').unwrap_or(text);
    let letters: String = text.chars().take_while(char::is_ascii_alphabetic).collect();
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let rest = text.get(letters.len()..)?;
    let digits = rest.strip_prefix('$').unwrap_or(rest);
    if digits.is_empty() || digits.len() > 7 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let column = letters.bytes().fold(0u32, |sum, byte| {
        sum * 26 + u32::from(byte.to_ascii_uppercase() - b'A') + 1
    });
    let row: u32 = digits.parse().ok()?;
    ((1..=SHEET_ROWS).contains(&row) && column <= SHEET_COLUMNS).then(|| (row - 1, column - 1))
}

/// `A1:D20` oder `B3` → (oben links, unten rechts).
pub fn parse_range(text: &str) -> Option<((u32, u32), (u32, u32))> {
    let (first, last) = match text.split_once(':') {
        Some((first, last)) => (parse_cell(first)?, parse_cell(last)?),
        None => {
            let cell = parse_cell(text)?;
            (cell, cell)
        }
    };
    Some((
        (first.0.min(last.0), first.1.min(last.1)),
        (first.0.max(last.0), first.1.max(last.1)),
    ))
}

/// Zahl als Text; `decimals: None` zeigt höchstens zehn gültige Stellen ohne Nullen am Ende.
fn format_value(value: f64, decimals: Option<u8>, comma: bool, thousands: bool) -> String {
    let text = match decimals {
        Some(places) => format!("{value:.places$}", places = usize::from(places.min(10))),
        None if value == 0.0 => "0".to_string(),
        None => {
            let magnitude = value.abs().log10().floor();
            if !(-9.0..15.0).contains(&magnitude) {
                format!("{value:e}")
            } else {
                let places = (9.0 - magnitude).clamp(0.0, 14.0) as usize;
                let text = format!("{value:.places$}");
                if text.contains('.') {
                    text.trim_end_matches('0').trim_end_matches('.').to_string()
                } else {
                    text
                }
            }
        }
    };
    let (sign, digits) = match text.strip_prefix('-') {
        // „-0,00“ ist 0
        Some(rest) if rest.bytes().any(|b| b.is_ascii_digit() && b != b'0') => ("-", rest),
        Some(rest) => ("", rest),
        None => ("", text.as_str()),
    };
    let (whole, fraction) = match digits.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (digits, None),
    };
    let mut result = String::from(sign);
    if thousands && whole.len() > 3 && whole.bytes().all(|b| b.is_ascii_digit()) {
        for (index, digit) in whole.chars().enumerate() {
            if index > 0 && (whole.len() - index) % 3 == 0 {
                result.push(if comma { '.' } else { ',' });
            }
            result.push(digit);
        }
    } else {
        result.push_str(whole);
    }
    if let Some(fraction) = fraction {
        result.push(if comma { ',' } else { '.' });
        result.push_str(fraction);
    }
    result
}

fn format_date(date: &DateValue, language: &str) -> String {
    let mut parts = Vec::new();
    if date.has_date {
        let (day, month, year) = (date.day, date.month, date.year);
        parts.push(match language {
            "en-US" => format!("{month:02}/{day:02}/{year:04}"),
            _ if ["de", "pl", "da", "nb", "fi", "cs", "ru", "tr"]
                .iter()
                .any(|prefix| language.starts_with(prefix)) =>
            {
                format!("{day:02}.{month:02}.{year:04}")
            }
            _ => format!("{day:02}/{month:02}/{year:04}"),
        });
    }
    if date.has_time {
        parts.push(format!("{:02}:{:02}", date.hour, date.minute));
    }
    parts.join(" ")
}

/// Zellinhalt, wie er ins Dokument kommt. `language` ist die ID der Dokumentsprache.
pub fn format_cell(cell: &Cell, format: &NumberFormat, language: &str) -> String {
    let document = super::languages::get(language);
    let comma = format.decimal_comma.unwrap_or(document.decimal == ",");
    let percent_sign = if comma { " %" } else { "%" };
    match cell {
        Cell::Text(text) => {
            let wanted = format.decimals.is_some()
                || format.decimal_comma.is_some()
                || format.thousands
                || format.percent;
            // führende Null: Kennung wie „007“, keine Zahl
            let digits = text.trim_start_matches(['-', '−', '+']);
            let code = digits.len() > 1
                && digits.starts_with('0')
                && digits.as_bytes().get(1).is_some_and(u8::is_ascii_digit);
            match crate::core::chart::number(text) {
                Some(value) if wanted && !code => {
                    let has_percent = text.trim_end().ends_with('%');
                    let value = if format.percent && !has_percent {
                        value * 100.0
                    } else {
                        value
                    };
                    let mut result = format_value(value, format.decimals, comma, format.thousands);
                    if format.percent || has_percent {
                        result.push_str(percent_sign);
                    }
                    result
                }
                _ => text.clone(),
            }
        }
        Cell::Number(value, style) => {
            let percent = format.percent || style.percent;
            let value = if percent { value * 100.0 } else { *value };
            let mut result = format_value(
                value,
                format.decimals.or(style.decimals),
                comma,
                format.thousands || style.thousands,
            );
            if percent {
                result.push_str(percent_sign);
            }
            result
        }
        Cell::Date(date) => format_date(date, document.bcp47.as_str()),
        Cell::Bool(value) => match (document.bcp47.starts_with("de"), value) {
            (true, true) => "WAHR".into(),
            (true, false) => "FALSCH".into(),
            (false, true) => "TRUE".into(),
            (false, false) => "FALSE".into(),
        },
        Cell::Error(text) => text.clone(),
    }
}

/// Ausgelesener Bereich als Text-Raster (alle Zeilen gleich lang).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Extract {
    pub rows: Vec<Vec<String>>,
    pub fingerprint: String,
    pub warnings: Vec<String>,
}

/// Fingerabdruck der ausgegebenen Werte (12 Hexzeichen).
pub fn fingerprint(rows: &[Vec<String>]) -> String {
    let mut hasher = Sha256::new();
    for row in rows {
        for cell in row {
            hasher.update(cell.replace('\r', "").as_bytes());
            hasher.update([0x1f]);
        }
        hasher.update([0x1e]);
    }
    hasher
        .finalize()
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Liest den verknüpften Bereich.
pub fn extract(sheets: &[Sheet], link: &DataLink, language: &str) -> Result<Extract, String> {
    let sheet = match link.sheet.as_deref().filter(|name| !name.is_empty()) {
        Some(name) => sheets
            .iter()
            .find(|sheet| sheet.name == name)
            .ok_or_else(|| format!("Das Blatt „{name}“ gibt es in der Datei nicht."))?,
        None => sheets.first().ok_or("Die Datei enthält kein Blatt.")?,
    };
    let (first, last) = match link
        .range
        .as_deref()
        .filter(|range| !range.trim().is_empty())
    {
        Some(range) => parse_range(range)
            .ok_or_else(|| format!("Der Bereich „{range}“ ist ungültig (Beispiel: A1:C10)."))?,
        None => sheet.extent().ok_or("Das Blatt enthält keine Daten.")?,
    };
    let height = (last.0 - first.0) as usize + 1;
    let width = (last.1 - first.1) as usize + 1;
    if height > MAX_ROWS || width > MAX_COLUMNS {
        return Err(format!(
            "Der Bereich ist zu groß für eine Tabelle ({height} Zeilen × {width} Spalten, höchstens {MAX_ROWS} × {MAX_COLUMNS})."
        ));
    }
    let rows: Vec<Vec<String>> = (first.0..=last.0)
        .map(|row| {
            (first.1..=last.1)
                .map(|column| {
                    sheet
                        .cells
                        .get(&(row, column))
                        .map(|cell| format_cell(cell, &link.format, language))
                        .unwrap_or_default()
                })
                .collect()
        })
        .collect();
    Ok(Extract {
        fingerprint: fingerprint(&rows),
        warnings: sheet.warnings.clone(),
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> DataLink {
        DataLink {
            file: "Daten/a.csv".into(),
            ..DataLink::default()
        }
    }

    fn rows(text: &str, link: &DataLink) -> Vec<Vec<String>> {
        let sheets = read(text.as_bytes(), FileKind::Csv).expect("lesbar");
        extract(&sheets, link, "ngerman").expect("Bereich").rows
    }

    #[test]
    fn ranges_are_parsed_and_bounded() {
        assert_eq!(parse_range("A1"), Some(((0, 0), (0, 0))));
        assert_eq!(parse_range("$B$3"), Some(((2, 1), (2, 1))));
        assert_eq!(parse_range("AB12:AA10"), Some(((9, 26), (11, 27))));
        assert_eq!(
            parse_range("XFD1048576"),
            Some(((1_048_575, 16_383), (1_048_575, 16_383)))
        );
        for bad in [
            "", "A", "1", "A0", "XFE1", "A1048577", "A1:B", "ä1", "A1:B2:C3",
        ] {
            assert_eq!(parse_range(bad), None, "{bad}");
        }
    }

    #[test]
    fn csv_ranges_count_blank_lines_like_a_spreadsheet() {
        let text = "a;b\n\nc;d\n";
        assert_eq!(
            rows(text, &link()),
            vec![vec!["a", "b"], vec!["", ""], vec!["c", "d"]]
        );
        let mut cell = link();
        cell.range = Some("B3".into());
        assert_eq!(rows(text, &cell), vec![vec!["d"]]);
    }

    #[test]
    fn numbers_follow_the_requested_format() {
        let mut formatted = link();
        formatted.format.decimals = Some(2);
        formatted.format.thousands = true;
        assert_eq!(
            rows("1234567.5;007;Text;-0,001", &formatted),
            vec![vec!["1.234.567,50", "007", "Text", "0,00"]]
        );
        // ohne Vorgabe bleibt Text aus CSV unverändert
        assert_eq!(
            rows("1234567.5;12 %", &link()),
            vec![vec!["1234567.5", "12 %"]]
        );
        let style = NumberStyle::default();
        let plain = NumberFormat::default();
        assert_eq!(
            format_cell(&Cell::Number(0.1 + 0.2, style), &plain, "ngerman"),
            "0,3"
        );
        assert_eq!(
            format_cell(&Cell::Number(-5.0, style), &plain, "english"),
            "-5"
        );
        assert_eq!(
            format_cell(&Cell::Number(1.5e20, style), &plain, "english"),
            "1.5e20"
        );
        let percent = NumberStyle {
            percent: true,
            decimals: Some(1),
            thousands: false,
        };
        assert_eq!(
            format_cell(&Cell::Number(0.125, percent), &plain, "ngerman"),
            "12,5 %"
        );
        assert_eq!(
            format_cell(&Cell::Number(0.125, percent), &plain, "english"),
            "12.5%"
        );
    }

    #[test]
    fn fingerprint_ignores_line_end_style_and_changes_with_values() {
        let a = rows("x;1\r\ny;2\r\n", &link());
        let b = rows("x;1\ny;2", &link());
        assert_eq!(fingerprint(&a), fingerprint(&b));
        // derselbe Wert steht in `tests/data-links.test.mjs`
        assert_eq!(fingerprint(&a), "8010110ec0f2");
        assert_ne!(fingerprint(&a), fingerprint(&rows("x;1\ny;3", &link())));
        // Zellgrenzen zählen mit
        assert_ne!(
            fingerprint(&[vec!["ab".into()]]),
            fingerprint(&[vec!["a".into(), "b".into()]])
        );
    }

    #[test]
    fn extract_reports_missing_sheet_empty_data_and_too_large_ranges() {
        let sheets = read(b"", FileKind::Csv).expect("leer");
        assert!(extract(&sheets, &link(), "ngerman").is_err());
        let mut other = link();
        other.sheet = Some("Blatt9".into());
        assert!(extract(&sheets, &other, "ngerman").is_err());
        let mut huge = link();
        huge.range = Some("A1:XFD1048576".into());
        assert!(extract(&sheets, &huge, "ngerman").is_err());
        assert!(FileKind::from_path("a.XLSX").is_ok());
        assert!(FileKind::from_path("alt.xls").is_err());
        assert!(FileKind::from_path("ohne").is_err());
    }
}
