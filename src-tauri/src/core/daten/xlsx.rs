//! Excel-Arbeitsmappen (`.xlsx`/`.xlsm`) lesen: Blätter, Texte, Zahlen, Datumswerte.
//!
//! ZIP und XML laufen über die geprüften Leser des Word-Imports (`docx::package`, `docx::xml`):
//! Größen werden beim tatsächlichen Entpacken gezählt, DTDs und zu tiefe Verschachtelung
//! abgelehnt. Formeln werden **nicht** berechnet; es gilt der in der Datei gespeicherte Wert.

use super::{parse_cell, Cell, DateValue, NumberStyle, Sheet, MAX_CELLS};
use crate::core::docx::package::{Package, Relationship};
use crate::core::docx::xml;
use roxmltree::Node;
use std::collections::{BTreeMap, HashMap};

const MAX_SHEETS: usize = 64;
/// Längster Zellinhalt (Grenze von Excel).
const MAX_CELL_CHARS: usize = 32_767;
/// Summe aller Zellinhalte: viele Zellen dürfen auf denselben langen Text verweisen.
const MAX_TEXT_BYTES: usize = 64 * 1024 * 1024;

const INVALID: &str = "Die Datei ist keine gültige Excel-Datei (.xlsx).";
const DAMAGED: &str = "Die Excel-Datei ist beschädigt oder zu groß zum Einlesen.";

fn part_text(package: &Package, part: &str) -> Result<Option<String>, String> {
    package.text(part).map_err(|_| DAMAGED.to_string())
}

fn elements<'a, 'i: 'a>(
    node: Node<'a, 'i>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.children()
        .filter(move |child| child.is_element() && child.tag_name().name() == name)
}

/// Alle `<t>`-Texte unter `node` (ohne Lesehilfen `rPh`).
fn rich_text(node: Node) -> String {
    let mut text = String::new();
    // ein Durchlauf in Dokumentreihenfolge; `rPh`-Teilbäume werden nicht betreten
    let mut pending = vec![node];
    while let Some(part) = pending.pop() {
        match part.tag_name().name() {
            "rPh" => continue,
            "t" => {
                text.push_str(part.text().unwrap_or(""));
                if text.len() > 4 * MAX_CELL_CHARS {
                    break;
                }
            }
            _ => {
                let start = pending.len();
                pending.extend(part.children().filter(Node::is_element));
                pending[start..].reverse();
            }
        }
    }
    clip(text)
}

fn clip(mut text: String) -> String {
    if let Some((end, _)) = text.char_indices().nth(MAX_CELL_CHARS) {
        text.truncate(end);
    }
    text
}

/// Art eines Zahlenformats.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Style {
    number: NumberStyle,
    date: bool,
    time: bool,
}

/// Feste Formate von Excel (ohne eigene Definition in der Datei).
fn builtin_style(id: u32) -> Style {
    let number = |decimals: u8, percent: bool, thousands: bool| Style {
        number: NumberStyle {
            decimals: Some(decimals),
            percent,
            thousands,
        },
        ..Style::default()
    };
    let date = |date: bool, time: bool| Style {
        date,
        time,
        ..Style::default()
    };
    match id {
        1 => number(0, false, false),
        2 => number(2, false, false),
        3 => number(0, false, true),
        4 => number(2, false, true),
        9 => number(0, true, false),
        10 => number(2, true, false),
        14..=17 | 27..=31 | 36 | 50..=54 | 57 | 58 => date(true, false),
        18..=21 | 32..=35 | 45..=47 | 55 | 56 => date(false, true),
        22 => date(true, true),
        _ => Style::default(),
    }
}

/// Eigenes Format wie `#,##0.00`, `0.0 %` oder `dd.mm.yyyy`.
fn custom_style(code: &str) -> Style {
    // nur der erste Abschnitt (positive Zahlen), ohne Zitate, Klammern und Maskierungen
    let mut plain = String::new();
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                chars.by_ref().find(|&next| next == '"');
            }
            '[' => {
                chars.by_ref().find(|&next| next == ']');
            }
            '\\' | '_' | '*' => {
                chars.next();
            }
            ';' => break,
            c => plain.push(c.to_ascii_lowercase()),
        }
    }
    if plain.contains("general") {
        return Style::default();
    }
    let numeric = plain.contains(['0', '#', '?']);
    let time = plain.contains(['h', 's']);
    let date = plain.contains(['y', 'd']) || (plain.contains('m') && !time && !numeric);
    if date || time {
        return Style {
            date,
            time,
            ..Style::default()
        };
    }
    if !numeric || plain.contains('e') {
        return Style::default();
    }
    let decimals = plain.split_once('.').map_or(0, |(_, rest)| {
        rest.chars().take_while(|&c| c == '0').count().min(10)
    });
    Style {
        number: NumberStyle {
            decimals: Some(decimals as u8),
            percent: plain.contains('%'),
            thousands: plain.contains("#,#") || plain.contains(",##"),
        },
        ..Style::default()
    }
}

/// `cellXfs`-Nummer → Format.
fn read_styles(package: &Package, part: &str) -> Result<Vec<Style>, String> {
    let Some(text) = part_text(package, part)? else {
        return Ok(Vec::new());
    };
    let document = xml::parse(&text).map_err(|_| DAMAGED.to_string())?;
    let root = document.root_element();
    let custom: HashMap<u32, Style> = elements(root, "numFmts")
        .flat_map(|list| elements(list, "numFmt"))
        .filter_map(|format| {
            let id = format.attribute("numFmtId")?.parse().ok()?;
            Some((id, custom_style(format.attribute("formatCode")?)))
        })
        .collect();
    Ok(elements(root, "cellXfs")
        .flat_map(|list| elements(list, "xf"))
        .map(|format| {
            let id = format
                .attribute("numFmtId")
                .and_then(|id| id.parse().ok())
                .unwrap_or(0);
            custom
                .get(&id)
                .copied()
                .unwrap_or_else(|| builtin_style(id))
        })
        .collect())
}

fn read_shared_strings(package: &Package, part: &str) -> Result<Vec<String>, String> {
    let Some(text) = part_text(package, part)? else {
        return Ok(Vec::new());
    };
    let document = xml::parse(&text).map_err(|_| DAMAGED.to_string())?;
    Ok(elements(document.root_element(), "si")
        .map(rich_text)
        .collect())
}

/// Tage seit 1970-01-01 → (Jahr, Monat, Tag), proleptisch gregorianisch.
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year as i32, month as u32, day as u32)
}

/// Excel-Seriennummer → Datum/Uhrzeit (1900er-System mit dem erfundenen 29.02.1900 bzw. 1904er).
fn serial_date(serial: f64, date1904: bool, style: Style) -> Option<DateValue> {
    if !(0.0..2_958_466.0).contains(&serial) {
        return None;
    }
    let total_minutes = (serial * 1440.0).round() as i64;
    let whole = total_minutes / 1440;
    let minutes = total_minutes % 1440;
    let offset = if date1904 {
        24_107
    } else if whole < 60 {
        25_568
    } else {
        25_569
    };
    let (year, month, day) = civil_from_days(whole - offset);
    Some(DateValue {
        year,
        month,
        day,
        hour: (minutes / 60) as u32,
        minute: (minutes % 60) as u32,
        has_date: style.date,
        has_time: style.time,
    })
}

struct Context<'a> {
    shared: Vec<String>,
    styles: Vec<Style>,
    date1904: bool,
    cells: &'a mut usize,
    text_bytes: &'a mut usize,
}

fn read_sheet(text: &str, name: String, context: &mut Context) -> Result<Sheet, String> {
    let document = xml::parse(text).map_err(|_| DAMAGED.to_string())?;
    let mut cells: BTreeMap<(u32, u32), Cell> = BTreeMap::new();
    let mut unsaved_formulas = false;
    let mut next_row = 0u32;
    for data in elements(document.root_element(), "sheetData") {
        for row in elements(data, "row") {
            let row_index = row
                .attribute("r")
                .and_then(|r| r.parse::<u32>().ok())
                .and_then(|r| r.checked_sub(1))
                .unwrap_or(next_row);
            next_row = row_index.saturating_add(1);
            let mut next_column = 0u32;
            for cell in elements(row, "c") {
                let (row_number, column) = cell
                    .attribute("r")
                    .and_then(parse_cell)
                    .unwrap_or((row_index, next_column));
                next_column = column.saturating_add(1);
                let raw = elements(cell, "v").next().and_then(|v| v.text());
                let style = cell
                    .attribute("s")
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|s| context.styles.get(s).copied())
                    .unwrap_or_default();
                let value = match cell.attribute("t").unwrap_or("n") {
                    "s" => raw
                        .and_then(|raw| raw.trim().parse::<usize>().ok())
                        .and_then(|index| context.shared.get(index))
                        .map(|text| Cell::Text(text.clone())),
                    "inlineStr" => elements(cell, "is")
                        .next()
                        .map(|is| Cell::Text(rich_text(is))),
                    "b" => raw.map(|raw| Cell::Bool(raw.trim() == "1")),
                    "e" => raw.map(|raw| Cell::Error(clip(raw.to_string()))),
                    "str" | "d" => raw.map(|raw| Cell::Text(clip(raw.to_string()))),
                    _ => raw
                        .and_then(|raw| raw.trim().parse::<f64>().ok())
                        .filter(|number| number.is_finite())
                        .map(|number| {
                            (style.date || style.time)
                                .then(|| serial_date(number, context.date1904, style))
                                .flatten()
                                .map_or(Cell::Number(number, style.number), Cell::Date)
                        }),
                };
                let Some(value) = value else {
                    unsaved_formulas |= elements(cell, "f").next().is_some();
                    continue;
                };
                if let Cell::Text(text) | Cell::Error(text) = &value {
                    if text.is_empty() {
                        continue;
                    }
                    *context.text_bytes += text.len();
                }
                *context.cells += 1;
                if *context.cells > MAX_CELLS || *context.text_bytes > MAX_TEXT_BYTES {
                    return Err("Die Excel-Datei enthält zu viele Daten.".into());
                }
                cells.insert((row_number, column), value);
            }
        }
    }
    let mut warnings = Vec::new();
    if unsaved_formulas {
        warnings.push(
            "Formeln ohne gespeicherten Wert bleiben leer. Die Datei in Excel oder LibreOffice einmal öffnen und speichern."
                .to_string(),
        );
    }
    Ok(Sheet {
        name,
        cells,
        warnings,
    })
}

fn target<'r>(relationships: &'r [Relationship], kind: &str) -> Option<&'r str> {
    relationships
        .iter()
        .find(|rel| rel.kind == kind && !rel.external)
        .map(|rel| rel.target.as_str())
}

/// Liest alle Blätter der Arbeitsmappe in der Reihenfolge der Datei.
pub fn read(bytes: &[u8]) -> Result<Vec<Sheet>, String> {
    let package = Package::open(bytes).map_err(|_| INVALID.to_string())?;
    let workbook = package
        .main_document()
        .ok()
        .filter(|part| !part.starts_with("word/"))
        .unwrap_or_else(|| "xl/workbook.xml".to_string());
    let text = part_text(&package, &workbook)?.ok_or(INVALID)?;
    let document = xml::parse(&text).map_err(|_| DAMAGED.to_string())?;
    let root = document.root_element();
    if root.tag_name().name() != "workbook" {
        return Err(INVALID.into());
    }
    let date1904 = elements(root, "workbookPr")
        .any(|properties| matches!(properties.attribute("date1904"), Some("1" | "true" | "on")));
    let relationships = package
        .relationships(&workbook)
        .map_err(|_| DAMAGED.to_string())?;
    let shared = match target(&relationships, "sharedStrings") {
        Some(part) => read_shared_strings(&package, part)?,
        None => Vec::new(),
    };
    let styles = match target(&relationships, "styles") {
        Some(part) => read_styles(&package, part)?,
        None => Vec::new(),
    };
    let (mut cells, mut text_bytes) = (0usize, 0usize);
    let mut context = Context {
        shared,
        styles,
        date1904,
        cells: &mut cells,
        text_bytes: &mut text_bytes,
    };
    let mut sheets = Vec::new();
    let entries = elements(root, "sheets").flat_map(|list| elements(list, "sheet"));
    for entry in entries.take(MAX_SHEETS) {
        let name = entry.attribute("name").unwrap_or("").to_string();
        // `r:id` – im Unterschied zu `sheetId` mit Namensraum
        let id = entry
            .attributes()
            .find(|attribute| attribute.name() == "id" && attribute.namespace().is_some())
            .map(|attribute| attribute.value());
        let Some(part) = id.and_then(|id| {
            relationships
                .iter()
                .find(|rel| rel.id == id && rel.kind == "worksheet" && !rel.external)
        }) else {
            continue; // Diagrammblätter u. Ä.
        };
        let Some(text) = part_text(&package, &part.target)? else {
            continue;
        };
        sheets.push(read_sheet(&text, name, &mut context)?);
    }
    if sheets.is_empty() {
        return Err("Die Excel-Datei enthält kein Tabellenblatt.".into());
    }
    Ok(sheets)
}

/// Kleine Arbeitsmappen für Tests (keine Binärdateien im Repository).
#[cfg(test)]
pub(crate) mod test_support {
    use crate::core::docx::test_support::zip_of;

    const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

    /// `sheets`: (Name, Inhalt von `<sheetData>`).
    pub fn workbook(
        sheets: &[(&str, &str)],
        shared: &str,
        styles: &str,
        properties: &str,
    ) -> Vec<u8> {
        let mut entries: Vec<(String, String)> = vec![(
            "_rels/.rels".into(),
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{RELS}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
            ),
        )];
        let list: String = sheets
            .iter()
            .enumerate()
            .map(|(index, (name, _))| {
                format!(
                    r#"<sheet name="{name}" sheetId="{}" r:id="rId{}"/>"#,
                    index + 1,
                    index + 1
                )
            })
            .collect();
        entries.push((
            "xl/workbook.xml".into(),
            format!(
                r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="{RELS}">{properties}<sheets>{list}</sheets></workbook>"#
            ),
        ));
        let mut relations: String = sheets
            .iter()
            .enumerate()
            .map(|(index, _)| {
                format!(
                    r#"<Relationship Id="rId{}" Type="{RELS}/worksheet" Target="worksheets/sheet{}.xml"/>"#,
                    index + 1,
                    index + 1
                )
            })
            .collect();
        relations.push_str(&format!(
            r#"<Relationship Id="rId90" Type="{RELS}/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rId91" Type="{RELS}/styles" Target="styles.xml"/>"#
        ));
        entries.push((
            "xl/_rels/workbook.xml.rels".into(),
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{relations}</Relationships>"#
            ),
        ));
        entries.push((
            "xl/sharedStrings.xml".into(),
            format!("<sst>{shared}</sst>"),
        ));
        entries.push((
            "xl/styles.xml".into(),
            format!("<styleSheet>{styles}</styleSheet>"),
        ));
        for (index, (_, data)) in sheets.iter().enumerate() {
            entries.push((
                format!("xl/worksheets/sheet{}.xml", index + 1),
                format!(
                    r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{data}</sheetData></worksheet>"#
                ),
            ));
        }
        let borrowed: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_bytes()))
            .collect();
        zip_of(&borrowed)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::workbook;
    use super::*;
    use crate::core::daten::{extract, DataLink};

    fn values(bytes: &[u8], sheet: Option<&str>, language: &str) -> Vec<Vec<String>> {
        let sheets = read(bytes).expect("lesbar");
        let link = DataLink {
            sheet: sheet.map(str::to_string),
            ..DataLink::default()
        };
        extract(&sheets, &link, language).expect("Bereich").rows
    }

    #[test]
    fn reads_texts_numbers_booleans_errors_and_formulas() {
        let data = r#"<row r="2"><c r="B2" t="s"><v>0</v></c><c r="C2" t="inlineStr"><is><r><t>zwei </t></r><r><t>Teile</t></r></is></c></row>
<row r="3"><c r="B3"><v>12.5</v></c><c r="C3" t="b"><v>1</v></c></row>
<row r="4"><c r="B4" t="e"><v>#DIV/0!</v></c><c r="C4"><f>A1*2</f><v>8</v></c></row>
<row r="5"><c r="B5"><f>A1</f></c><c r="C5" t="str"><v>Text</v></c></row>"#;
        let bytes = workbook(
            &[("Messung", data)],
            r#"<si><t>Name</t><rPh><t>Lesehilfe</t></rPh></si>"#,
            "",
            "",
        );
        assert_eq!(
            values(&bytes, None, "ngerman"),
            vec![
                vec!["Name", "zwei Teile"],
                vec!["12,5", "WAHR"],
                vec!["#DIV/0!", "8"],
                vec!["", "Text"],
            ]
        );
        assert_eq!(read(&bytes).expect("lesbar")[0].warnings.len(), 1);
    }

    #[test]
    fn number_formats_decide_between_dates_percent_and_decimals() {
        let styles = r##"<numFmts><numFmt numFmtId="164" formatCode="#,##0.00\ [$€-407];-#,##0.00"/><numFmt numFmtId="165" formatCode="dd/mm/yyyy"/></numFmts>
<cellXfs><xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="165"/><xf numFmtId="10"/><xf numFmtId="20"/></cellXfs>"##;
        let data = r#"<row r="1"><c r="A1" s="1"><v>1234.5</v></c><c r="B1" s="2"><v>45000</v></c><c r="C1" s="3"><v>0.5</v></c><c r="D1" s="4"><v>0.75</v></c><c r="E1" s="2"><v>-3</v></c></row>"#;
        let bytes = workbook(&[("A", data)], "", styles, "");
        assert_eq!(
            values(&bytes, None, "ngerman"),
            vec![vec!["1.234,50", "15.03.2023", "50,00 %", "18:00", "-3"]]
        );
    }

    #[test]
    fn date_systems_1900_and_1904() {
        let style = Style {
            date: true,
            ..Style::default()
        };
        let date = |serial, date1904| {
            let value = serial_date(serial, date1904, style).expect("gültig");
            (value.year, value.month, value.day)
        };
        assert_eq!(date(1.0, false), (1900, 1, 1));
        assert_eq!(date(59.0, false), (1900, 2, 28));
        assert_eq!(date(61.0, false), (1900, 3, 1));
        assert_eq!(date(25_569.0, false), (1970, 1, 1));
        assert_eq!(date(0.0, true), (1904, 1, 1));
        assert_eq!(serial_date(1e12, false, style), None);
        assert_eq!(serial_date(-1.0, false, style), None);
        let styles = r#"<cellXfs><xf numFmtId="14"/></cellXfs>"#;
        let data = r#"<row><c s="0"><v>0</v></c></row>"#;
        let bytes = workbook(&[("A", data)], "", styles, r#"<workbookPr date1904="1"/>"#);
        assert_eq!(values(&bytes, None, "american"), vec![vec!["01/01/1904"]]);
    }

    #[test]
    fn second_sheet_and_cells_without_references() {
        let bytes = workbook(
            &[
                ("Eins", r#"<row><c><v>1</v></c></row>"#),
                ("Zwei", r#"<row><c><v>2</v></c><c><v>3</v></c></row>"#),
            ],
            "",
            "",
            "",
        );
        assert_eq!(
            values(&bytes, Some("Zwei"), "ngerman"),
            vec![vec!["2", "3"]]
        );
        assert_eq!(read(&bytes).expect("lesbar").len(), 2);
    }

    #[test]
    fn broken_and_hostile_files_fail_without_panic() {
        assert!(read(b"").is_err());
        assert!(read(b"PK\x03\x04kaputt").is_err());
        let bytes = workbook(&[("A", "<row><c><v>1</v></c></row>")], "", "", "");
        for length in (0..bytes.len()).step_by(37) {
            let _ = read(&bytes[..length]);
        }
        // DTD wird abgelehnt
        let hostile = crate::core::docx::test_support::zip_of(&[(
            "xl/workbook.xml",
            br#"<!DOCTYPE x [<!ENTITY a "aaaa">]><workbook><sheets/></workbook>"#,
        )]);
        assert!(read(&hostile).is_err());
        // riesige Zellbezüge und unsinnige Nummern
        let data = r#"<row r="4294967295"><c r="XFD1048576"><v>1</v></c><c r="ZZZZ9"><v>2</v></c><c t="s"><v>99999</v></c><c s="12345"><v>NaN</v></c></row>"#;
        let bytes = workbook(&[("A", data)], "", "", "");
        let sheets = read(&bytes).expect("lesbar");
        assert!(extract(&sheets, &DataLink::default(), "ngerman").is_err());
        // viele Verweise auf denselben langen Text
        let long = format!("<si><t>{}</t></si>", "x".repeat(MAX_CELL_CHARS));
        let many: String = (0..2100)
            .map(|_| r#"<row><c t="s"><v>0</v></c></row>"#)
            .collect();
        let bytes = workbook(&[("A", &many)], &long, "", "");
        assert!(read(&bytes).is_err());
    }
}
