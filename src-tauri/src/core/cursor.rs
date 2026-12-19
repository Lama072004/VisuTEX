//! Cursor-Sync visuell ↔ Code: Blockzeilen im angezeigten Code orten und die Schreibmarke über
//! einen Texthinweis (Klartext vor/nach der Marke) von einer Ansicht in die andere übertragen.
//!
//! Rein und ohne Tauri. Es wird nichts in Dokument oder Code geschrieben; alle Funktionen sind
//! panikfrei (Zeile 0, Spalten hinter dem Zeilenende, Nicht-ASCII-Grenzen, leere Listen).
//! Spalten sind 1-basiert und zählen UTF-16-Einheiten (wie Monaco).

use super::export::block_line_ranges;
use serde::{Deserialize, Serialize};

/// Höchstzahl Zeichen je Seite des Hinweises.
pub const HINT_LEN: usize = 40;

/// Klartext um die Schreibmarke im Block (je ≤ 40 Zeichen) und ihre Lage im Block (0.0..=1.0).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorHint {
    pub before: String,
    pub after: String,
    pub fraction: f32,
}

/// Zielposition im Code. `quality`: "exact" | "approx" | "block".
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeCursor {
    pub line: u32,
    pub column: u32,
    pub quality: &'static str,
}

/// Zielposition in der visuellen Ansicht. `inside = false`: Zeile liegt außerhalb des Blocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockCursor {
    pub block: usize,
    pub hint: CursorHint,
    pub inside: bool,
}

/// Block zu einer Zeile: der letzte Block, der an oder vor ihr beginnt (wie `syncLines.ts`).
pub fn block_for_line(block_lines: &[[u32; 2]], line: u32) -> Option<usize> {
    let mut found = None;
    for (index, range) in block_lines.iter().enumerate() {
        if range[0] > 0 && range[0] <= line {
            found = Some(index);
        }
    }
    found.or_else(|| block_lines.iter().position(|range| range[0] > 0))
}

/// Erste Zeile eines Blocks; Blöcke ohne Code nehmen den nächsten Block davor (sonst danach).
fn line_for_block(block_lines: &[[u32; 2]], index: usize) -> Option<u32> {
    let upto = index.min(block_lines.len().saturating_sub(1));
    if let Some(start) = block_lines
        .get(..=upto)
        .and_then(|head| head.iter().rev().map(|range| range[0]).find(|s| *s > 0))
    {
        return Some(start);
    }
    block_lines
        .iter()
        .skip(index.saturating_add(1))
        .map(|range| range[0])
        .find(|start| *start > 0)
}

/// Blockzeilen im tatsächlich angezeigten Code: die Blockcodes des Exporters der Reihe nach
/// suchen (`[0, 0]` = nicht gefunden / kein Code).
pub fn locate_block_lines(
    code: &str,
    block_codes: &[(usize, String)],
    count: usize,
) -> Vec<[u32; 2]> {
    let body_start = code
        .find("\\begin{document}")
        .map_or(0, |at| at + "\\begin{document}".len());
    block_line_ranges(code, body_start, block_codes, count)
}

/// Blockzeilen eines Dokuments im angezeigten Code: Dokument exportieren (Blockcodes) und diese im
/// `code` suchen (für Importe fremder/geänderter Quelltexte).
pub fn locate_for_document(
    doc: &serde_json::Value,
    options: &super::export::ExportOptions,
    code: &str,
) -> Vec<[u32; 2]> {
    let (_, codes) = super::export::export_with_block_codes(doc, options);
    let count = doc
        .get("content")
        .and_then(serde_json::Value::as_array)
        .map_or(0, Vec::len);
    locate_block_lines(code, &codes, count)
}

// ---------------------------------------------------------------- Projektion

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

/// Index hinter der geschlossenen Gruppe, die bei `i` mit `open` beginnt (verschachtelt, `\x` wird
/// übersprungen); Textende, wenn sie nicht schließt.
fn skip_group(chars: &[(usize, char)], i: usize, open: char, close: char) -> usize {
    let mut depth = 0usize;
    let mut j = i;
    while let Some(&(_, c)) = chars.get(j) {
        if c == '\\' {
            j += 2;
            continue;
        }
        if c == open {
            depth += 1;
        } else if c == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return j + 1;
            }
        }
        j += 1;
    }
    chars.len()
}

fn skip_blank(chars: &[(usize, char)], mut i: usize) -> usize {
    while chars.get(i).is_some_and(|(_, c)| c.is_whitespace()) {
        i += 1;
    }
    i
}

fn accent(mark: char, letter: char) -> Option<char> {
    let table: &[(char, &str, &str)] = &[
        ('"', "aouAOUe", "äöüÄÖÜë"),
        ('\'', "aeiouAEIOU", "áéíóúÁÉÍÓÚ"),
        ('`', "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
        ('^', "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
    ];
    for (m, from, to) in table {
        if *m == mark {
            let at = from.chars().position(|c| c == letter)?;
            return to.chars().nth(at);
        }
    }
    None
}

/// Befehle, deren Argumente keinen sichtbaren Text enthalten.
fn hides_arguments(name: &str) -> bool {
    matches!(
        name,
        "label"
            | "ref"
            | "eqref"
            | "pageref"
            | "autoref"
            | "cref"
            | "Cref"
            | "nameref"
            | "cite"
            | "citep"
            | "citet"
            | "citeauthor"
            | "citeyear"
            | "includegraphics"
            | "input"
            | "include"
            | "usepackage"
            | "documentclass"
            | "vspace"
            | "hspace"
            | "bibliography"
            | "bibliographystyle"
    )
}

fn push_space(text: &mut String, offsets: &mut Vec<usize>, at: usize) {
    if !text.is_empty() && !text.ends_with(' ') {
        text.push(' ');
        offsets.push(at);
    }
}

fn push_char(text: &mut String, offsets: &mut Vec<usize>, c: char, at: usize) {
    if c.is_whitespace() {
        push_space(text, offsets, at);
    } else {
        text.push(c);
        offsets.push(at);
    }
}

/// LaTeX-Ausschnitt → Klartext + je Klartextzeichen der Byte-Offset im Ausschnitt.
/// Befehle, Klammern, Kommentare, Mathe-Begrenzer und Umgebungszeilen entfallen, Escapes werden zu
/// ihrem Zeichen, Leerraum wird zu einem Leerzeichen (am Anfang keines).
pub fn project(slice: &str) -> (String, Vec<usize>) {
    let chars: Vec<(usize, char)> = slice.char_indices().collect();
    let mut text = String::new();
    let mut offsets: Vec<usize> = Vec::new();
    let mut i = 0usize;
    while let Some(&(at, c)) = chars.get(i) {
        match c {
            '%' => {
                while chars.get(i).is_some_and(|(_, c)| *c != '\n') {
                    i += 1;
                }
                push_space(&mut text, &mut offsets, at);
            }
            '{' | '}' | '[' | ']' | '$' => i += 1,
            '~' | '&' => {
                push_space(&mut text, &mut offsets, at);
                i += 1;
            }
            '-' => {
                let run = chars
                    .get(i..)
                    .map_or(0, |rest| rest.iter().take_while(|(_, c)| *c == '-').count());
                match run {
                    2 => push_char(&mut text, &mut offsets, '–', at),
                    3 => push_char(&mut text, &mut offsets, '—', at),
                    n => (0..n).for_each(|_| push_char(&mut text, &mut offsets, '-', at)),
                }
                i += run.max(1);
            }
            '"' => {
                let next = chars.get(i + 1).map(|(_, c)| *c);
                match next {
                    Some('s') => {
                        push_char(&mut text, &mut offsets, 'ß', at);
                        i += 2;
                    }
                    Some(letter) => match accent('"', letter) {
                        Some(composed) => {
                            push_char(&mut text, &mut offsets, composed, at);
                            i += 2;
                        }
                        None => i += 1,
                    },
                    None => i += 1,
                }
            }
            '\\' => i = project_command(&chars, i, &mut text, &mut offsets),
            _ => {
                push_char(&mut text, &mut offsets, c, at);
                i += 1;
            }
        }
    }
    (text, offsets)
}

/// Behandelt den Befehl bei `chars[i] == '\\'`; liefert den Index dahinter (immer > `i`).
fn project_command(
    chars: &[(usize, char)],
    i: usize,
    text: &mut String,
    offsets: &mut Vec<usize>,
) -> usize {
    let at = chars.get(i).map_or(0, |(at, _)| *at);
    let Some(&(_, next)) = chars.get(i + 1) else {
        return i + 1;
    };
    if !next.is_ascii_alphabetic() {
        // Kontrollzeichen: Escapes, Akzente, Zeilenumbruch, Mathe-Klammern.
        return match next {
            '%' | '&' | '_' | '#' | '$' | '{' | '}' => {
                push_char(text, offsets, next, at);
                i + 2
            }
            '\\' => {
                push_space(text, offsets, at);
                let mut j = i + 2;
                if chars.get(j).is_some_and(|(_, c)| *c == '*') {
                    j += 1;
                }
                if chars.get(j).is_some_and(|(_, c)| *c == '[') {
                    j = skip_group(chars, j, '[', ']');
                }
                j
            }
            ' ' | ',' | ';' | ':' | '\n' => {
                push_space(text, offsets, at);
                i + 2
            }
            '"' | '\'' | '`' | '^' => {
                let letter_at = i + 2;
                let braced = chars.get(letter_at).is_some_and(|(_, c)| *c == '{');
                let letter_index = letter_at + usize::from(braced);
                let letter = chars.get(letter_index).map(|(_, c)| *c);
                match letter.and_then(|l| accent(next, l)) {
                    Some(composed) => {
                        push_char(text, offsets, composed, at);
                        let mut j = letter_index + 1;
                        if braced && chars.get(j).is_some_and(|(_, c)| *c == '}') {
                            j += 1;
                        }
                        j
                    }
                    None => i + 2,
                }
            }
            _ => i + 2,
        };
    }
    let mut j = i + 1;
    let mut name = String::new();
    while let Some(&(_, c)) = chars.get(j) {
        if !c.is_ascii_alphabetic() {
            break;
        }
        name.push(c);
        j += 1;
    }
    if chars.get(j).is_some_and(|(_, c)| *c == '*') {
        j += 1;
    }
    match name.as_str() {
        "ss" => {
            push_char(text, offsets, 'ß', at);
            return skip_blank(chars, j);
        }
        "begin" | "end" => {
            let k = skip_blank(chars, j);
            if chars.get(k).is_some_and(|(_, c)| *c == '{') {
                let mut after = skip_group(chars, k, '{', '}');
                if name == "begin" {
                    let env: String = chars
                        .get(k..after)
                        .unwrap_or(&[])
                        .iter()
                        .map(|(_, c)| *c)
                        .collect();
                    // Argumente der Umgebung (Platzierung, Tabellenspalten) sind kein Text.
                    if chars.get(after).is_some_and(|(_, c)| *c == '[') {
                        after = skip_group(chars, after, '[', ']');
                    }
                    let has_spec = ["tabular", "array", "longtable", "tabularx"]
                        .iter()
                        .any(|kind| env.contains(kind));
                    if has_spec && chars.get(after).is_some_and(|(_, c)| *c == '{') {
                        after = skip_group(chars, after, '{', '}');
                    }
                }
                push_space(text, offsets, at);
                return after;
            }
        }
        _ => {}
    }
    if hides_arguments(&name) {
        let mut k = skip_blank(chars, j);
        while chars.get(k).is_some_and(|(_, c)| *c == '[') {
            k = skip_blank(chars, skip_group(chars, k, '[', ']'));
        }
        if chars.get(k).is_some_and(|(_, c)| *c == '{') {
            return skip_group(chars, k, '{', '}');
        }
        return j;
    }
    // Sonstige Befehlsnamen entfallen; Leerraum danach verschluckt TeX.
    skip_blank(chars, j)
}

/// Hinweis (Editor-Text) auf dieselbe Form wie die Projektion bringen.
fn normalize(text: &str) -> Vec<char> {
    let mut result: Vec<char> = Vec::new();
    for c in text.chars() {
        let c = match c {
            '{' | '}' | '[' | ']' | '$' => continue,
            '~' | '&' => ' ',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if c == ' ' && result.last() == Some(&' ') {
            continue;
        }
        result.push(c);
    }
    result
}

// ---------------------------------------------------------------- Suche

fn find_all(hay: &[char], needle: &[char]) -> Vec<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return Vec::new();
    }
    (0..=hay.len() - needle.len())
        .filter(|&start| hay[start..start + needle.len()] == *needle)
        .collect()
}

fn tail(chars: &[char], count: usize) -> &[char] {
    &chars[chars.len().saturating_sub(count)..]
}

fn head(chars: &[char], count: usize) -> &[char] {
    &chars[..count.min(chars.len())]
}

/// Suchkette: ganzer Hinweis → nur danach → nur davor → gekürzt auf 20/10 → Wort an der Marke.
/// Je Eintrag (davor, danach, genau).
fn candidates(before: &[char], after: &[char]) -> Vec<(Vec<char>, Vec<char>, bool)> {
    let mut list: Vec<(Vec<char>, Vec<char>, bool)> = Vec::new();
    let mut add = |b: &[char], a: &[char], exact: bool| {
        if b.is_empty() && a.is_empty() {
            return;
        }
        if !list.iter().any(|(lb, la, _)| lb == b && la == a) {
            list.push((b.to_vec(), a.to_vec(), exact));
        }
    };
    add(before, after, true);
    add(&[], after, true);
    add(before, &[], true);
    for len in [20usize, 10] {
        add(tail(before, len), head(after, len), false);
        add(&[], head(after, len), false);
        add(tail(before, len), &[], false);
    }
    let word_before_len = before.iter().rev().take_while(|c| is_word(**c)).count();
    let word_before = tail(before, word_before_len);
    let word_after: Vec<char> = after.iter().take_while(|c| is_word(**c)).copied().collect();
    if word_before.len() + word_after.len() >= 2 {
        add(word_before, &word_after, false);
    }
    list
}

/// Bester Klartext-Index (Zeichen) für den Hinweis in `hay`: Treffer mit kleinstem Abstand zu
/// `fraction`; zweiter Wert = „genau“ (ungekürzter Hinweis).
fn search_hint(hay: &[char], hint: &CursorHint) -> Option<(usize, bool)> {
    let before = normalize(&hint.before);
    let mut after = normalize(&hint.after);
    if before.last() == Some(&' ') && after.first() == Some(&' ') {
        after.remove(0);
    }
    let fraction = if hint.fraction.is_finite() {
        f64::from(hint.fraction.clamp(0.0, 1.0))
    } else {
        0.0
    };
    let total = hay.len().max(1) as f64;
    for (b, a, exact) in candidates(&before, &after) {
        let mut needle = b.clone();
        needle.extend_from_slice(&a);
        let best = find_all(hay, &needle)
            .into_iter()
            .map(|start| start + b.len())
            .min_by(|x, y| {
                let dx = (*x as f64 / total - fraction).abs();
                let dy = (*y as f64 / total - fraction).abs();
                dx.partial_cmp(&dy).unwrap_or(std::cmp::Ordering::Equal)
            });
        if let Some(index) = best {
            return Some((index, exact));
        }
    }
    None
}

// ---------------------------------------------------------------- Zeilen/Spalten

/// Byte-Offsets der Zeilenanfänge (Zeile 1 = Index 0).
fn line_starts(code: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    starts.extend(code.match_indices('\n').map(|(at, _)| at + 1));
    starts
}

/// Byte-Bereich der Zeilen `first..=last` (1-basiert), ohne letztes Zeilenende.
fn lines_span(code: &str, starts: &[usize], first: u32, last: u32) -> Option<(usize, usize)> {
    let first = first.max(1) as usize;
    let last = (last as usize).max(first);
    let start = *starts.get(first - 1)?;
    let end = match starts.get(last) {
        Some(next) => next.saturating_sub(1),
        None => code.len(),
    };
    (start <= end && code.is_char_boundary(start) && code.is_char_boundary(end))
        .then_some((start, end))
}

/// Byte-Offset → (Zeile, Spalte) mit Spalte in UTF-16-Einheiten ab 1.
fn position_of(code: &str, byte: usize) -> (u32, u32) {
    let head = code.get(..byte).unwrap_or("");
    let line = head.matches('\n').count() as u32 + 1;
    let line_start = head.rfind('\n').map_or(0, |at| at + 1);
    let column = head
        .get(line_start..)
        .map_or(0, |text| text.encode_utf16().count()) as u32
        + 1;
    (line, column)
}

/// (Zeile, Spalte) → Byte-Offset; Spalte hinter dem Zeilenende wird auf das Zeilenende gekürzt.
fn byte_at(code: &str, starts: &[usize], line: u32, column: u32) -> usize {
    let index = (line.max(1) as usize - 1).min(starts.len().saturating_sub(1));
    let start = starts.get(index).copied().unwrap_or(0);
    let wanted = column.saturating_sub(1) as usize;
    let mut units = 0usize;
    for (at, c) in code.get(start..).unwrap_or("").char_indices() {
        if c == '\n' || units >= wanted {
            return start + at;
        }
        units += c.len_utf16();
    }
    code.len()
}

fn hint_at(chars: &[char], index: usize) -> CursorHint {
    let index = index.min(chars.len());
    let collect = |slice: &[char]| slice.iter().collect::<String>();
    CursorHint {
        before: collect(tail(&chars[..index], HINT_LEN)),
        after: collect(head(&chars[index..], HINT_LEN)),
        fraction: if chars.is_empty() {
            0.0
        } else {
            index as f32 / chars.len() as f32
        },
    }
}

// ---------------------------------------------------------------- Öffentliche Umrechnung

/// Visuell → Code: Position des Hinweises im Block, sonst Bruchteil, sonst Blockanfang.
pub fn to_code(
    code: &str,
    block_lines: &[[u32; 2]],
    block: usize,
    hint: &CursorHint,
) -> CodeCursor {
    let range = block_lines.get(block).copied().unwrap_or([0, 0]);
    if range[0] == 0 {
        let line = line_for_block(block_lines, block).unwrap_or(1);
        return CodeCursor {
            line,
            column: 1,
            quality: "block",
        };
    }
    let starts = line_starts(code);
    let Some((start, end)) = lines_span(code, &starts, range[0], range[1]) else {
        return CodeCursor {
            line: range[0],
            column: 1,
            quality: "block",
        };
    };
    let slice = code.get(start..end).unwrap_or("");
    let (text, offsets) = project(slice);
    let chars: Vec<char> = text.chars().collect();
    if let Some((index, exact)) = search_hint(&chars, hint) {
        let relative = offsets.get(index).copied().unwrap_or(slice.len());
        let (line, column) = position_of(code, start + relative);
        return CodeCursor {
            line,
            column,
            quality: if exact { "exact" } else { "approx" },
        };
    }
    let fraction = if hint.fraction.is_finite() {
        hint.fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let span = range[1].saturating_sub(range[0]) as f32;
    CodeCursor {
        line: range[0]
            .saturating_add((fraction * span).round() as u32)
            .min(range[1].max(range[0])),
        column: 1,
        quality: "approx",
    }
}

/// Code → Visuell: Block der Zeile und Klartext-Hinweis an der Spalte.
pub fn to_block(
    code: &str,
    block_lines: &[[u32; 2]],
    line: u32,
    column: u32,
) -> Option<BlockCursor> {
    let line = line.max(1);
    let block = block_for_line(block_lines, line)?;
    let range = *block_lines.get(block)?;
    let starts = line_starts(code);
    let (start, end) = lines_span(code, &starts, range[0], range[1])?;
    let slice = code.get(start..end)?;
    let (text, offsets) = project(slice);
    let chars: Vec<char> = text.chars().collect();
    let inside = line >= range[0] && line <= range[1].max(range[0]);
    let index = if line < range[0] {
        0
    } else if !inside {
        chars.len()
    } else {
        let relative = byte_at(code, &starts, line, column)
            .saturating_sub(start)
            .min(slice.len());
        offsets
            .iter()
            .position(|offset| *offset >= relative)
            .unwrap_or(chars.len())
    };
    Some(BlockCursor {
        block,
        hint: hint_at(&chars, index),
        inside,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proj(text: &str) -> String {
        project(text).0
    }

    #[test]
    fn projection_skips_commands_and_braces() {
        assert_eq!(
            proj("Hallo \\textbf{Welt} und \\emph{mehr}."),
            "Hallo Welt und mehr."
        );
        assert_eq!(proj("\\section*{Einleitung}"), "Einleitung");
        assert_eq!(
            proj("\\begin{itemize}\n\\item Eins\n\\end{itemize}"),
            "Eins "
        );
        assert_eq!(proj("a % Kommentar\nb"), "a b");
    }

    #[test]
    fn projection_escapes_and_special_chars() {
        assert_eq!(
            proj("100\\% \\& \\_x \\#1 \\$5 \\{a\\}"),
            "100% & _x #1 $5 {a}"
        );
        assert_eq!(proj("a~b"), "a b");
        assert_eq!(proj("1--2 und 3---4"), "1–2 und 3—4");
        assert_eq!(proj("\"a\"o\"u\"s"), "äöüß");
        assert_eq!(proj("Gro\\ss e \\\"Ubung \\'e"), "Große Übung é");
        assert_eq!(proj("$x^2$ gilt"), "x^2 gilt");
    }

    #[test]
    fn projection_collapses_whitespace_and_maps_offsets() {
        let (text, offsets) = project("a  \n\n  b");
        assert_eq!(text, "a b");
        assert_eq!(offsets, vec![0, 1, 7]);
        let source = "Äb\\textbf{ü}";
        let (_, offsets) = project(source);
        assert!(offsets.iter().all(|o| source.is_char_boundary(*o)));
    }

    #[test]
    fn projection_hides_arguments_and_env_specs() {
        assert_eq!(
            proj("Siehe \\ref{fig:a} und \\cite[S.~3]{key}."),
            "Siehe und ."
        );
        assert_eq!(
            proj("\\begin{tabular}{ll}\nA & B \\\\\n\\end{tabular}"),
            "A B "
        );
        assert_eq!(proj("\\begin{figure}[h]\nText\n\\end{figure}"), "Text ");
        assert_eq!(proj("\\includegraphics[width=3cm]{bild.png}x"), "x");
    }

    fn doc() -> (String, Vec<[u32; 2]>) {
        let code = "\\documentclass{article}\n\\begin{document}\n\n\
Hallo \\textbf{fette} Welt mit Text.\n\n\
\\begin{itemize}\n\\item Erster Punkt\n\\item Zweiter Punkt\n\\end{itemize}\n\n\
\\begin{tabular}{ll}\nAlpha & Beta \\\\\nGamma & Delta \\\\\n\\end{tabular}\n\n\\end{document}\n";
        let codes = vec![
            (0usize, "Hallo \\textbf{fette} Welt mit Text.".to_string()),
            (
                1,
                "\\begin{itemize}\n\\item Erster Punkt\n\\item Zweiter Punkt\n\\end{itemize}"
                    .to_string(),
            ),
            (
                3,
                "\\begin{tabular}{ll}\nAlpha & Beta \\\\\nGamma & Delta \\\\\n\\end{tabular}"
                    .to_string(),
            ),
        ];
        let lines = locate_block_lines(code, &codes, 4);
        (code.to_string(), lines)
    }

    fn hint(before: &str, after: &str, fraction: f32) -> CursorHint {
        CursorHint {
            before: before.into(),
            after: after.into(),
            fraction,
        }
    }

    #[test]
    fn locate_block_lines_finds_blocks_in_shown_code() {
        let (_, lines) = doc();
        assert_eq!(lines, vec![[4, 4], [6, 9], [0, 0], [11, 14]]);
        assert_eq!(locate_block_lines("kein Dokument", &[], 2), vec![[0, 0]; 2]);
    }

    #[test]
    fn to_code_in_paragraph_with_formatting() {
        let (code, lines) = doc();
        let cursor = to_code(&code, &lines, 0, &hint("Hallo fette ", "Welt mit", 0.4));
        assert_eq!(cursor.line, 4);
        assert_eq!(cursor.quality, "exact");
        let line = code.lines().nth(3).unwrap_or("");
        let before: String = line.chars().take(cursor.column as usize - 1).collect();
        assert_eq!(before, "Hallo \\textbf{fette} ");
    }

    #[test]
    fn to_code_in_list_item_and_table_cell() {
        let (code, lines) = doc();
        let cursor = to_code(&code, &lines, 1, &hint("Zweiter ", "Punkt", 0.8));
        assert_eq!((cursor.line, cursor.quality), (8, "exact"));
        let cursor = to_code(&code, &lines, 3, &hint("Gamma ", "Delta", 0.6));
        assert_eq!((cursor.line, cursor.quality), (13, "exact"));
        assert_eq!(cursor.column, 9);
    }

    #[test]
    fn to_code_duplicate_text_fraction_decides() {
        let code = "\\begin{document}\nfoo bar foo bar foo\n\\end{document}\n";
        let lines = locate_block_lines(code, &[(0, "foo bar foo bar foo".into())], 1);
        let first = to_code(code, &lines, 0, &hint("", "foo", 0.0));
        let last = to_code(code, &lines, 0, &hint("", "foo", 1.0));
        assert_eq!(first.column, 1);
        assert_eq!(last.column, 17);
    }

    #[test]
    fn to_code_falls_back() {
        let (code, lines) = doc();
        // Block ohne Code -> Nachbarregel (Block davor).
        let cursor = to_code(&code, &lines, 2, &hint("x", "y", 0.5));
        assert_eq!((cursor.line, cursor.quality), (6, "block"));
        // Kein Treffer -> Bruchteil, Spalte 1.
        let cursor = to_code(&code, &lines, 1, &hint("qqq", "zzz", 0.5));
        assert_eq!(
            (cursor.line, cursor.column, cursor.quality),
            (8, 1, "approx")
        );
        // Gekürzter Hinweis -> approx.
        let long = "Hallo fette Welt mit Text. und noch sehr viel anderer Text danach";
        let cursor = to_code(&code, &lines, 0, &hint("", long, 0.0));
        assert_eq!((cursor.line, cursor.quality), (4, "approx"));
        // Unbekannter Block / keine Blöcke.
        assert_eq!(to_code(&code, &[], 5, &hint("", "", 0.0)).quality, "block");
        assert_eq!(
            to_code(&code, &lines, 99, &hint("", "", 0.0)).quality,
            "block"
        );
    }

    #[test]
    fn to_block_special_lines() {
        let (code, lines) = doc();
        // Präambelzeile -> erster Block.
        let cursor = to_block(&code, &lines, 1, 1).map(|c| (c.block, c.inside));
        assert_eq!(cursor, Some((0, false)));
        // Leerzeile zwischen Blöcken -> Block davor, außerhalb.
        let cursor = to_block(&code, &lines, 5, 1).map(|c| (c.block, c.inside));
        assert_eq!(cursor, Some((0, false)));
        // Letzte Zeile des Dokuments (nach allen Blöcken).
        let cursor = to_block(&code, &lines, 16, 1).map(|c| (c.block, c.inside));
        assert_eq!(cursor, Some((3, false)));
        // Zeile 0 und Spalte hinter dem Zeilenende.
        assert!(to_block(&code, &lines, 0, 0).is_some());
        let cursor = to_block(&code, &lines, 4, 9999);
        assert_eq!(cursor.as_ref().map(|c| c.block), Some(0));
        assert!(cursor.is_some_and(|c| c.hint.after.is_empty() && c.hint.before.ends_with("Text.")));
        assert!(to_block(&code, &[], 3, 1).is_none());
        assert!(to_block(&code, &[[0, 0]], 3, 1).is_none());
    }

    #[test]
    fn to_block_hint_inside_paragraph() {
        let (code, lines) = doc();
        let line = code.lines().nth(3).unwrap_or("");
        let column = line.find("Welt").map_or(1, |at| at as u32 + 1);
        let cursor = to_block(&code, &lines, 4, column).expect("Ergebnis");
        assert!(cursor.inside);
        assert_eq!(cursor.hint.before, "Hallo fette ");
        assert!(cursor.hint.after.starts_with("Welt mit"));
    }

    #[test]
    fn round_trip_code_block_code() {
        let (code, lines) = doc();
        let line_no = 8u32;
        let text = code.lines().nth(7).unwrap_or("");
        let column = text.find("Punkt").map_or(1, |at| at as u32 + 1);
        let block = to_block(&code, &lines, line_no, column).expect("Ergebnis");
        let back = to_code(&code, &lines, block.block, &block.hint);
        assert_eq!(back.line, line_no);
        assert!(
            back.column.abs_diff(column) <= 2,
            "{} vs {}",
            back.column,
            column
        );
    }

    #[test]
    fn non_ascii_boundaries() {
        let code = "\\begin{document}\nÄpfel über Öl \u{1F600} Größe\n\\end{document}\n";
        let lines = locate_block_lines(code, &[(0, "Äpfel über Öl \u{1F600} Größe".into())], 1);
        assert_eq!(lines, vec![[2, 2]]);
        let cursor = to_code(code, &lines, 0, &hint("Äpfel über ", "Öl", 0.5));
        assert_eq!((cursor.line, cursor.column), (2, 12));
        // Spalte mitten im Emoji (UTF-16) darf nicht paniken.
        for column in 0..40 {
            let _ = to_block(code, &lines, 2, column);
        }
        let _ = project("Ä\\\"\u{1F600}\\");
    }

    #[test]
    fn never_panics_on_arbitrary_input() {
        let alphabet: Vec<char> = "ab \n\\%{}[]$~&-\"'äÖß\u{1F600}\ttextbfbegin{}itemend*"
            .chars()
            .collect();
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        for _ in 0..300 {
            let len = next() % 60;
            let code: String = (0..len)
                .map(|_| alphabet[next() % alphabet.len()])
                .collect();
            let (text, offsets) = project(&code);
            assert_eq!(text.chars().count(), offsets.len());
            let line_count = code.matches('\n').count() as u32 + 3;
            let lines = vec![
                [0, 0],
                [next() as u32 % line_count, next() as u32 % line_count],
                [next() as u32 % line_count, 0],
            ];
            for block in 0..4 {
                let _ = to_code(&code, &lines, block, &hint("", &code, f32::NAN));
                let _ = to_code(&code, &lines, block, &hint(&text, &text, 7.0));
            }
            for _ in 0..5 {
                let _ = to_block(
                    &code,
                    &lines,
                    next() as u32 % (line_count + 2),
                    next() as u32 % 70,
                );
            }
            let _ = to_block(&code, &lines, u32::MAX, u32::MAX);
            let _ = locate_block_lines(&code, &[(0, code.clone()), (5, "x".into())], 2);
        }
    }

    #[test]
    fn to_code_fraction_stays_inside_block_range() {
        let (code, lines) = doc();
        for fraction in [0.0, 0.5, 1.0, 7.0, f32::NAN] {
            let cursor = to_code(&code, &lines, 3, &hint("", "", fraction));
            assert!(cursor.line >= lines[3][0] && cursor.line <= lines[3][1]);
        }
    }

    #[test]
    fn block_for_line_matches_sync_rules() {
        let lines = [[0, 0], [3, 4], [0, 0], [6, 6]];
        assert_eq!(block_for_line(&lines, 1), Some(1));
        assert_eq!(block_for_line(&lines, 5), Some(1));
        assert_eq!(block_for_line(&lines, 9), Some(3));
        assert_eq!(block_for_line(&[], 1), None);
    }
}
