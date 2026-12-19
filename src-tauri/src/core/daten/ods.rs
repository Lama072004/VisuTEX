//! LibreOffice-Tabellen (`.ods`) lesen: Blätter, Texte, Zahlen, Datumswerte.
//!
//! ZIP und XML laufen über die geprüften Leser des Word-Imports (wie bei `xlsx`). Formeln werden
//! **nicht** berechnet; es gilt der in der Datei gespeicherte Wert. Wiederholungen (leere Zellen
//! bis ans Blattende sind in `.ods` üblich) werden gezählt statt ausgerollt.

use super::{Cell, DateValue, NumberStyle, Sheet, MAX_CELLS, SHEET_COLUMNS, SHEET_ROWS};
use crate::core::docx::package::Package;
use crate::core::docx::xml;
use roxmltree::Node;
use std::collections::{BTreeMap, HashMap};

const MAX_SHEETS: usize = 64;
const MAX_CELL_CHARS: usize = 32_767;
/// Summe aller Zellinhalte (wiederholte Zellen vervielfachen kurzen Text).
const MAX_TEXT_BYTES: usize = 64 * 1024 * 1024;

const INVALID: &str = "Die Datei ist keine gültige LibreOffice-Tabelle (.ods).";
const DAMAGED: &str = "Die LibreOffice-Tabelle ist beschädigt oder zu groß zum Einlesen.";
const TOO_MUCH: &str = "Die LibreOffice-Tabelle enthält zu viele Daten.";

/// Attribut nach Namensraum-Ende (`office:1.0`, `table:1.0` …) und lokalem Namen.
fn attr<'a>(node: Node<'a, '_>, space: &str, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name && a.namespace().is_some_and(|uri| uri.ends_with(space)))
        .map(|a| a.value())
}

fn repeated(node: Node, name: &str) -> u32 {
    attr(node, "table:1.0", name)
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(1)
        .clamp(1, SHEET_ROWS)
}

/// Zeilen bzw. Spalten eines Blatts in Dokumentreihenfolge, auch aus Gruppen und Kopfbereichen.
fn grouped<'a, 'i>(table: Node<'a, 'i>, leaf: &str, groups: [&str; 3]) -> Vec<Node<'a, 'i>> {
    let mut found = Vec::new();
    let mut pending: Vec<Node> = table.children().filter(Node::is_element).collect();
    pending.reverse();
    while let Some(node) = pending.pop() {
        let name = node.tag_name().name();
        if name == leaf {
            found.push(node);
        } else if groups.contains(&name) {
            let start = pending.len();
            pending.extend(node.children().filter(Node::is_element));
            pending[start..].reverse();
        }
    }
    found
}

/// Zellen-Formatname → Nachkommastellen/Tausenderpunkt aus den Zahlenformaten.
#[derive(Default)]
struct Styles {
    /// Zellformat → Name des Zahlenformats
    cells: HashMap<String, String>,
    numbers: HashMap<String, NumberStyle>,
}

impl Styles {
    fn collect(&mut self, root: Node) {
        for node in root.descendants().filter(Node::is_element) {
            let tag = node.tag_name().name();
            if tag == "style" {
                let name = attr(node, "style:1.0", "name");
                let data = attr(node, "style:1.0", "data-style-name");
                if let (Some(name), Some(data)) = (name, data) {
                    self.cells.insert(name.to_string(), data.to_string());
                }
            } else if matches!(tag, "number-style" | "percentage-style" | "currency-style") {
                let Some(name) = attr(node, "style:1.0", "name") else {
                    continue;
                };
                let number = node
                    .children()
                    .find(|child| child.tag_name().name() == "number");
                let style = NumberStyle {
                    decimals: number
                        .and_then(|n| attr(n, "datastyle:1.0", "decimal-places"))
                        .and_then(|n| n.parse::<u8>().ok())
                        .map(|n| n.min(10)),
                    percent: tag == "percentage-style",
                    thousands: number
                        .and_then(|n| attr(n, "datastyle:1.0", "grouping"))
                        .is_some_and(|grouping| grouping == "true"),
                };
                self.numbers.insert(name.to_string(), style);
            }
        }
    }

    fn of(&self, cell_style: Option<&str>) -> NumberStyle {
        cell_style
            .and_then(|name| self.cells.get(name))
            .and_then(|data| self.numbers.get(data))
            .copied()
            .unwrap_or_default()
    }
}

/// Text der Absätze einer Zelle (ohne Kommentare).
fn cell_text(cell: Node) -> String {
    let mut text = String::new();
    let paragraphs = cell
        .children()
        .filter(|child| child.is_element() && child.tag_name().name() == "p");
    for (index, paragraph) in paragraphs.enumerate() {
        if index > 0 {
            text.push('\n');
        }
        let mut pending = vec![paragraph];
        while let Some(part) = pending.pop() {
            if part.is_text() {
                text.push_str(part.text().unwrap_or(""));
            } else {
                match part.tag_name().name() {
                    "annotation" => continue,
                    "s" => {
                        let count = attr(part, "text:1.0", "c")
                            .and_then(|c| c.parse::<usize>().ok())
                            .unwrap_or(1);
                        text.extend(std::iter::repeat_n(' ', count.min(1000)));
                    }
                    "tab" => text.push('\t'),
                    "line-break" => text.push('\n'),
                    _ => {
                        let start = pending.len();
                        pending.extend(part.children());
                        pending[start..].reverse();
                    }
                }
            }
            if text.len() > 4 * MAX_CELL_CHARS {
                break;
            }
        }
    }
    if let Some((end, _)) = text.char_indices().nth(MAX_CELL_CHARS) {
        text.truncate(end);
    }
    text
}

/// `2023-03-15` oder `2023-03-15T18:30:00`.
fn date_value(text: &str) -> Option<DateValue> {
    let (date, time) = match text.split_once('T') {
        Some((date, time)) => (date, Some(time)),
        None => (text, None),
    };
    let mut parts = date.splitn(3, '-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut clock = time.unwrap_or("").split(':');
    let hour = clock.next().and_then(|h| h.parse().ok()).unwrap_or(0);
    let minute = clock.next().and_then(|m| m.parse().ok()).unwrap_or(0);
    Some(DateValue {
        year,
        month,
        day,
        hour,
        minute,
        has_date: true,
        has_time: time.is_some(),
    })
}

/// Uhrzeit/Dauer wie `PT18H30M00S`.
fn time_value(text: &str) -> Option<DateValue> {
    let rest = text.strip_prefix("PT")?;
    let (hour, rest) = rest.split_once('H')?;
    let (minute, _) = rest.split_once('M')?;
    Some(DateValue {
        year: 1899,
        month: 12,
        day: 30,
        hour: hour.parse().ok()?,
        minute: minute.parse().ok()?,
        has_date: false,
        has_time: true,
    })
}

fn cell_value(cell: Node, style: NumberStyle) -> Option<Cell> {
    let number = || {
        attr(cell, "office:1.0", "value")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
    };
    let text = || {
        let text = cell_text(cell);
        (!text.is_empty()).then_some(Cell::Text(text))
    };
    match attr(cell, "office:1.0", "value-type") {
        Some("float" | "currency") => number().map(|n| Cell::Number(n, style)),
        Some("percentage") => number().map(|n| {
            let style = NumberStyle {
                percent: true,
                ..style
            };
            Cell::Number(n, style)
        }),
        Some("boolean") => {
            attr(cell, "office:1.0", "boolean-value").map(|v| Cell::Bool(v == "true"))
        }
        Some("date") => attr(cell, "office:1.0", "date-value")
            .and_then(date_value)
            .map(Cell::Date)
            .or_else(text),
        Some("time") => attr(cell, "office:1.0", "time-value")
            .and_then(time_value)
            .map(Cell::Date)
            .or_else(text),
        _ => text(),
    }
}

struct Budget {
    cells: usize,
    text_bytes: usize,
}

fn read_sheet(table: Node, styles: &Styles, budget: &mut Budget) -> Result<Sheet, String> {
    // Vorgabeformat je Spalte: (erste Spalte, Anzahl, Formatname)
    let mut columns = Vec::new();
    let mut at = 0u32;
    let groups = [
        "table-columns",
        "table-header-columns",
        "table-column-group",
    ];
    for column in grouped(table, "table-column", groups) {
        let count = repeated(column, "number-columns-repeated");
        if let Some(name) = attr(column, "table:1.0", "default-cell-style-name") {
            columns.push((at, count, name));
        }
        at = at.saturating_add(count).min(SHEET_COLUMNS);
    }
    let column_style = |column: u32| {
        columns
            .iter()
            .find(|(first, count, _)| column >= *first && column - first < *count)
            .map(|(_, _, name)| *name)
    };

    let mut cells: BTreeMap<(u32, u32), Cell> = BTreeMap::new();
    let mut unsaved_formulas = false;
    let mut row_index = 0u32;
    let groups = ["table-rows", "table-header-rows", "table-row-group"];
    for row in grouped(table, "table-row", groups) {
        let row_count = repeated(row, "number-rows-repeated");
        // belegte Zellen dieser Zeile: (erste Spalte, Anzahl, Wert)
        let mut filled = Vec::new();
        let mut column = 0u32;
        for cell in row.children().filter(Node::is_element) {
            if !matches!(cell.tag_name().name(), "table-cell" | "covered-table-cell") {
                continue;
            }
            let count = repeated(cell, "number-columns-repeated");
            if column < SHEET_COLUMNS {
                let style = attr(cell, "table:1.0", "style-name").or_else(|| column_style(column));
                match cell_value(cell, styles.of(style)) {
                    Some(value) => filled.push((column, count.min(SHEET_COLUMNS - column), value)),
                    None => unsaved_formulas |= attr(cell, "table:1.0", "formula").is_some(),
                }
            }
            column = column.saturating_add(count);
        }
        if !filled.is_empty() {
            for offset in 0..row_count.min(SHEET_ROWS.saturating_sub(row_index)) {
                for (first, count, value) in &filled {
                    for column in *first..*first + *count {
                        if let Cell::Text(text) = value {
                            budget.text_bytes += text.len();
                        }
                        budget.cells += 1;
                        if budget.cells > MAX_CELLS || budget.text_bytes > MAX_TEXT_BYTES {
                            return Err(TOO_MUCH.into());
                        }
                        cells.insert((row_index + offset, column), value.clone());
                    }
                }
            }
        }
        row_index = row_index.saturating_add(row_count);
    }
    let mut warnings = Vec::new();
    if unsaved_formulas {
        warnings.push(
            "Formeln ohne gespeicherten Wert bleiben leer. Die Datei in Excel oder LibreOffice einmal öffnen und speichern."
                .to_string(),
        );
    }
    Ok(Sheet {
        name: attr(table, "table:1.0", "name").unwrap_or("").to_string(),
        cells,
        warnings,
    })
}

/// Liest alle Blätter der Tabelle in der Reihenfolge der Datei.
pub fn read(bytes: &[u8]) -> Result<Vec<Sheet>, String> {
    let package = Package::open(bytes).map_err(|_| INVALID.to_string())?;
    let part = |name: &str| package.text(name).map_err(|_| DAMAGED.to_string());
    let content = part("content.xml")?.ok_or(INVALID)?;
    let document = xml::parse(&content).map_err(|_| DAMAGED.to_string())?;
    let mut styles = Styles::default();
    if let Some(text) = part("styles.xml")? {
        let common = xml::parse(&text).map_err(|_| DAMAGED.to_string())?;
        styles.collect(common.root_element());
    }
    styles.collect(document.root_element());
    let mut budget = Budget {
        cells: 0,
        text_bytes: 0,
    };
    let mut sheets = Vec::new();
    let tables = document
        .root_element()
        .descendants()
        .filter(|node| node.tag_name().name() == "spreadsheet")
        .flat_map(|body| body.children())
        .filter(|node| node.tag_name().name() == "table");
    for table in tables.take(MAX_SHEETS) {
        sheets.push(read_sheet(table, &styles, &mut budget)?);
    }
    if sheets.is_empty() {
        return Err("Die LibreOffice-Tabelle enthält kein Tabellenblatt.".into());
    }
    Ok(sheets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::daten::{extract, DataLink};
    use crate::core::docx::test_support::zip_of;

    /// `tables`: Inhalt von `<office:spreadsheet>`, `styles`: automatische Formate.
    fn spreadsheet(tables: &str, styles: &str) -> Vec<u8> {
        let content = format!(
            r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0" xmlns:calcext="urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0">
<office:automatic-styles>{styles}</office:automatic-styles>
<office:body><office:spreadsheet>{tables}</office:spreadsheet></office:body></office:document-content>"#
        );
        zip_of(&[("content.xml", content.as_bytes())])
    }

    fn values(bytes: &[u8], sheet: Option<&str>) -> Vec<Vec<String>> {
        let sheets = read(bytes).expect("lesbar");
        let link = DataLink {
            sheet: sheet.map(str::to_string),
            ..DataLink::default()
        };
        extract(&sheets, &link, "ngerman").expect("Bereich").rows
    }

    #[test]
    fn reads_values_formats_and_repeats() {
        let styles = r#"<number:number-style style:name="N1"><number:number number:decimal-places="2" number:grouping="true"/></number:number-style>
<style:style style:name="ce1" style:family="table-cell" style:data-style-name="N1"/>"#;
        let tables = r#"<table:table table:name="Messung"><table:table-column table:number-columns-repeated="16384"/>
<table:table-header-rows><table:table-row><table:table-cell office:value-type="string"><text:p>Name <text:span>und</text:span><text:s text:c="2"/>Wert</text:p><office:annotation><text:p>Notiz</text:p></office:annotation></table:table-cell><table:table-cell table:number-columns-repeated="1000"/></table:table-row></table:table-header-rows>
<table:table-row table:number-rows-repeated="2"><table:table-cell table:style-name="ce1" office:value-type="float" office:value="1234.5"><text:p>1.234,50</text:p></table:table-cell><table:table-cell office:value-type="boolean" office:boolean-value="true"/></table:table-row>
<table:table-row><table:table-cell office:value-type="date" office:date-value="2023-03-15"/><table:table-cell office:value-type="percentage" office:value="0.5" calcext:value-type="percentage"/></table:table-row>
<table:table-row><table:table-cell office:value-type="time" office:time-value="PT18H05M00S"/><table:table-cell table:formula="of:=[.A1]"/></table:table-row>
<table:table-row table:number-rows-repeated="1048570"><table:table-cell table:number-columns-repeated="16384"/></table:table-row></table:table>
<table:table table:name="Zwei"><table:table-row><table:table-cell office:value-type="float" office:value="2"/></table:table-row></table:table>"#;
        let bytes = spreadsheet(tables, styles);
        let rows = values(&bytes, None);
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0], vec!["Name und  Wert", ""]);
        assert_eq!(rows[1], vec!["1.234,50", "WAHR"]);
        assert_eq!(rows[2], rows[1]);
        assert_eq!(rows[3][0], "15.03.2023");
        assert!(rows[3][1].starts_with("50"), "{}", rows[3][1]);
        assert_eq!(rows[4], vec!["18:05", ""]);
        assert_eq!(values(&bytes, Some("Zwei")), vec![vec!["2"]]);
        assert_eq!(read(&bytes).expect("lesbar")[0].warnings.len(), 1);
    }

    /// Gegenprobe mit einer Datei, die LibreOffice selbst schreibt.
    #[test]
    #[ignore = "braucht LibreOffice (soffice)"]
    fn reads_a_file_written_by_libreoffice() {
        let folder = std::env::temp_dir().join(format!("visutex-ods-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("Ordner");
        let csv = folder.join("probe.csv");
        std::fs::write(
            &csv,
            "t;U;Datum;Anteil\n0;1.234,50;15.03.2023;12,5%\n1;-3;16.03.2023;50%\n",
        )
        .expect("CSV");
        // eigenes Profil: ein schon offenes LibreOffice stört sonst die Umwandlung
        let profile = format!("-env:UserInstallation=file://{}/profil", folder.display());
        let status = std::process::Command::new("soffice")
            .arg(profile)
            .args([
                "--headless",
                "--convert-to",
                "ods",
                "--infilter=CSV:59,34,76,1,,1031,false,true",
            ])
            .arg("--outdir")
            .arg(&folder)
            .arg(&csv)
            .status()
            .expect("soffice starten");
        assert!(status.success());
        let bytes = std::fs::read(folder.join("probe.ods")).expect("ODS");
        let _ = std::fs::remove_dir_all(&folder);
        // Zahlen ohne eigenes Format erscheinen wie in der Zelle gespeichert; die Spalte
        // „Anteil“ hat in der Datei zwei Nachkommastellen.
        assert_eq!(
            values(&bytes, None),
            vec![
                vec!["t", "U", "Datum", "Anteil"],
                vec!["0", "1234,5", "15.03.2023", "12,50 %"],
                vec!["1", "-3", "16.03.2023", "50,00 %"],
            ]
        );
    }

    #[test]
    fn broken_and_hostile_files_fail_without_panic() {
        assert!(read(b"").is_err());
        assert!(read(&zip_of(&[("mimetype", b"x")])).is_err());
        assert!(read(&spreadsheet("", "")).is_err());
        // eine wiederholte Zelle darf nicht Millionen Einträge erzeugen
        let bomb = r#"<table:table><table:table-row table:number-rows-repeated="1048576"><table:table-cell table:number-columns-repeated="16384" office:value-type="float" office:value="1"/></table:table-row></table:table>"#;
        assert_eq!(
            read(&spreadsheet(bomb, "")).map(|_| ()),
            Err(TOO_MUCH.to_string())
        );
        let bytes = spreadsheet("<table:table/>", "");
        for length in (0..bytes.len()).step_by(41) {
            let _ = read(&bytes[..length]);
        }
    }
}
