//! CSV/TSV/TXT lesen (RFC 4180): Anführungszeichen, `""` als Anführungszeichen,
//! Zeilenumbrüche in Anführungszeichen, Trennzeichen Tab, `;` oder `,`.
//!
//! Panikfrei für beliebige Eingaben (keine Indexzugriffe auf Bytes). Zellen werden
//! von Leerraum an den Rändern befreit; vollständig leere Zeilen entfallen.

/// Trennzeichen aus der ersten nicht leeren Zeile (nur außerhalb von Anführungszeichen):
/// Tab vor `;` vor `,`.
pub fn detect_separator(text: &str) -> char {
    let mut quoted = false;
    let (mut tab, mut semicolon, mut seen) = (false, false, false);
    for c in text.trim_start_matches('\u{feff}').chars() {
        match c {
            '"' => {
                quoted = !quoted;
                seen = true;
            }
            '\n' | '\r' if !quoted => {
                if seen {
                    break;
                }
            }
            '\t' if !quoted => {
                tab = true;
                seen = true;
            }
            ';' if !quoted => {
                semicolon = true;
                seen = true;
            }
            c if !c.is_whitespace() => seen = true,
            _ => {}
        }
    }
    if tab {
        '\t'
    } else if semicolon {
        ';'
    } else {
        ','
    }
}

/// Liest `text` mit erkanntem Trennzeichen.
pub fn parse(text: &str) -> Vec<Vec<String>> {
    parse_with(text, detect_separator(text))
}

/// Liest `text` mit vorgegebenem Trennzeichen.
pub fn parse_with(text: &str, separator: char) -> Vec<Vec<String>> {
    let mut rows = parse_lines(text, separator);
    rows.retain(|row| !row.is_empty());
    rows
}

/// Wie [`parse_with`], aber Leerzeilen bleiben als leere Zeile erhalten – für Zellbezüge wie
/// `A3`, die wie in einer Tabellenkalkulation zählen.
pub fn parse_lines(text: &str, separator: char) -> Vec<Vec<String>> {
    parse_bounded(text, separator, usize::MAX, usize::MAX).unwrap_or_default()
}

/// Wie [`parse_lines`], bricht aber **während** des Lesens ab (`None`), sobald mehr als
/// `max_fields` Felder oder `max_rows` Zeilen entstünden – für Dateien aus fremder Quelle.
pub fn parse_bounded(
    text: &str,
    separator: char,
    max_fields: usize,
    max_rows: usize,
) -> Option<Vec<Vec<String>>> {
    // jedes abgeschlossene Feld bzw. jede Zeile zählt
    let (mut fields, mut lines) = (0usize, 0usize);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut cells: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut content = false; // Zeile enthält mehr als Leerraum
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut finish_row = |cells: &mut Vec<String>, current: &mut String, content: &mut bool| {
        if *content {
            cells.push(current.trim().to_string());
            rows.push(std::mem::take(cells));
        } else {
            cells.clear();
            rows.push(Vec::new());
        }
        current.clear();
        *content = false;
    };
    while let Some(c) = chars.next() {
        if fields > max_fields || lines > max_rows {
            return None;
        }
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                current.push('"');
                chars.next();
            }
            '"' => {
                quoted = !quoted;
                content = true;
            }
            c if c == separator && !quoted => {
                fields += 1;
                cells.push(std::mem::take(&mut current).trim().to_string());
                // Zeilen nur aus Tabulatoren sind leer (wie Leerraum), Zeilen aus `,`/`;` nicht.
                if !separator.is_whitespace() {
                    content = true;
                }
            }
            '\r' if !quoted => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                (fields, lines) = (fields + 1, lines + 1);
                finish_row(&mut cells, &mut current, &mut content);
            }
            '\n' if !quoted => {
                (fields, lines) = (fields + 1, lines + 1);
                finish_row(&mut cells, &mut current, &mut content);
            }
            c => {
                if !c.is_whitespace() {
                    content = true;
                }
                current.push(c);
            }
        }
    }
    // Ein abschließender Zeilenumbruch ergibt keine zusätzliche Zeile.
    if content || !cells.is_empty() || !current.is_empty() {
        finish_row(&mut cells, &mut current, &mut content);
    }
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cells: &[&str]) -> Vec<String> {
        cells.iter().map(|cell| cell.to_string()).collect()
    }

    #[test]
    fn detects_separators() {
        assert_eq!(detect_separator("a\tb;c"), '\t');
        assert_eq!(detect_separator("a;b,c"), ';');
        assert_eq!(detect_separator("a,b"), ',');
        assert_eq!(detect_separator("\n\n\"a;b\",c\nx;y"), ',');
        assert_eq!(detect_separator(""), ',');
    }

    #[test]
    fn parses_quotes_and_line_breaks() {
        let rows = parse("Name;Text\n\"A;B\";\"Zeile 1\nZeile 2\"\n\"Er sagte \"\"Hi\"\"\";x\r\n");
        assert_eq!(
            rows,
            vec![
                row(&["Name", "Text"]),
                row(&["A;B", "Zeile 1\nZeile 2"]),
                row(&["Er sagte \"Hi\"", "x"]),
            ]
        );
    }

    #[test]
    fn keeps_empty_cells_and_skips_blank_lines() {
        let rows = parse("\u{feff}a,,c\n\n   \n,,\r\n\"\",x");
        assert_eq!(
            rows,
            vec![row(&["a", "", "c"]), row(&["", "", ""]), row(&["", "x"])]
        );
    }

    #[test]
    fn stops_while_reading_when_the_file_is_too_large() {
        assert!(parse_bounded("a,b,c\nd,e,f", ',', 10, 10).is_some());
        assert!(parse_bounded(&",".repeat(100), ',', 10, 10).is_none());
        assert!(parse_bounded(&"\n".repeat(100), ',', 1000, 10).is_none());
    }

    #[test]
    fn handles_old_mac_line_ends_and_broken_input() {
        assert_eq!(parse("a;b\rc;d"), vec![row(&["a", "b"]), row(&["c", "d"])]);
        // nicht geschlossenes Anführungszeichen, lose Zeichen: keine Panik
        assert_eq!(parse("\"offen;x\ny"), vec![row(&["offen;x\ny"])]);
        assert!(parse("").is_empty());
        assert!(parse("\n\r\n \t").is_empty());
    }
}
