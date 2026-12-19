//! Reiner Kern der Host-API für Add-ons (Plan R1, A.4.3/A.4.4/A.4.7): Blockliste, LaTeX → Blöcke,
//! Zuschnitt einer Textänderung auf einen Block, Suchen im Code/Klartext und die Pfadprüfung für
//! Projektdateien. Ohne Tauri, ohne Fenster; alles panikfrei (keine `unwrap`/Indizierung auf Eingaben).
//!
//! Das Fenster führt Änderungen aus, Rust entscheidet und rechnet: Die Blockliste wird aus dem
//! Dokument-JSON des Fensters berechnet, ersetzte Blöcke entstehen immer über den Fragment-Import
//! (`import_latex`, dieselbe Quelltreue wie beim Öffnen), unbeteiligte Blöcke bleiben unangetastet.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::addon_protocol::{ErrorCode, RpcError};
use super::analysis::plain_text;
use super::cursor::locate_block_lines;
use super::export::{
    attr, children, export_with_block_codes, node_type, split_document, ExportOptions,
};
use super::import::import_fragment;
use super::settings::DocumentSettings;
use serde::Serialize;
use serde_json::{json, Value};
use std::ffi::OsString;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// LaTeX je Änderung höchstens 4 MB, höchstens 500 Blöcke (A.4.1).
pub const MAX_CHANGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_CHANGE_BLOCKS: usize = 500;
/// Vorgabe und Höchstzahl der Treffer beim Suchen.
pub const DEFAULT_FIND_LIMIT: usize = 200;
pub const MAX_FIND_LIMIT: usize = 1000;

// ------------------------------------------------------------------ Blockliste

/// Ein Block der Blockliste (Format 1, eingefroren; neue Felder nur additiv).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockView {
    pub index: usize,
    /// `heading`, `paragraph`, `list`, `quote`, `math`, `figure`, `table`, `code`, `tikz`, `latex`,
    /// `directory`, `break` oder `other`.
    #[serde(rename = "type")]
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u64>,
    /// Klartext (`analysis::plain_text`).
    pub text: String,
    /// LaTeX des Blocks: exakter Ausschnitt aus dem angezeigten Code (`exact`), sonst aus dem Neu-Export.
    pub latex: String,
    /// Zeilen (1-basiert, von–bis) im Code; `None`, wenn der Block dort nicht gefunden wurde.
    pub lines: Option<[u32; 2]>,
    pub exact: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockList {
    pub format: u32,
    pub blocks: Vec<BlockView>,
    /// Zeile von `\begin{document}` im Code (0 = keine Präambel/kein Dokumentgerüst).
    pub preamble_end: u32,
    /// Alle Blöcke mit Code wurden im Code gefunden (sonst: `exact = false` bei einigen Blöcken,
    /// z. B. bei Fremddokumenten mit abweichender Formatierung).
    pub block_lines_located: bool,
}

/// Kurztyp eines Dokumentknotens für Add-ons (Neues fällt unter `other`).
pub fn block_kind(node_type: &str) -> &'static str {
    match node_type {
        "heading" => "heading",
        "paragraph" => "paragraph",
        "bulletList" | "orderedList" => "list",
        "blockquote" => "quote",
        "mathBlock" => "math",
        "image" | "subfigures" => "figure",
        "table" => "table",
        "codeBlock" => "code",
        "tikzBlock" => "tikz",
        "rawLatexBlock" => "latex",
        "directoryBlock" => "directory",
        "pageBreak" | "horizontalRule" | "verticalSpace" => "break",
        _ => "other",
    }
}

/// Zeile von `\begin{document}` (1-basiert); 0, wenn der Code kein vollständiges Dokument ist.
pub fn begin_document_line(code: &str) -> u32 {
    split_document(code)
        .map(|(preamble, _, _)| {
            u32::try_from(preamble.matches('\n').count().saturating_add(1)).unwrap_or(u32::MAX)
        })
        .unwrap_or(0)
}

/// Zeilenanfänge (Byte-Offsets) des Textes; Zeile *n* (1-basiert) beginnt bei `starts[n - 1]`.
fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(index, _)| index + 1));
    starts
}

/// Byte-Bereich der Zeilen `from..=to` (1-basiert) im Text, einschließlich des letzten Zeilenendes.
fn lines_range(text: &str, starts: &[usize], from: u32, to: u32) -> Option<Range<usize>> {
    let first = usize::try_from(from).ok()?.checked_sub(1)?;
    let last = usize::try_from(to).ok()?;
    if last < first.checked_add(1)? {
        return None;
    }
    let start = *starts.get(first)?;
    let end = starts.get(last).copied().unwrap_or(text.len());
    Some(start..end.min(text.len()))
}

/// Blockliste eines Dokuments. `code` ist der tatsächlich angezeigte Quelltext (Vorrang, damit Fremd-
/// dokumente ihren Originaltext behalten); ohne ihn gilt der Export des Dokuments.
pub fn blocks_view(doc: &Value, options: &ExportOptions, code: Option<&str>) -> BlockList {
    let (exported, codes) = export_with_block_codes(doc, options);
    let code_text = code.unwrap_or(&exported.latex);
    let nodes = children(doc);
    let located = locate_block_lines(code_text, &codes, nodes.len());
    let starts = line_starts(code_text);
    let mut all_located = true;
    let mut blocks = Vec::with_capacity(nodes.len());
    for (index, node) in nodes.iter().enumerate() {
        let range = located
            .get(index)
            .copied()
            .filter(|range| range[0] > 0 && range[1] >= range[0]);
        let exported_code = codes
            .iter()
            .find(|(at, _)| *at == index)
            .map(|(_, text)| text.trim_matches('\n'))
            .filter(|text| !text.is_empty());
        let exact_slice = range
            .and_then(|range| lines_range(code_text, &starts, range[0], range[1]))
            .and_then(|range| code_text.get(range));
        let (latex, exact) = match (exact_slice, exported_code) {
            (Some(slice), _) => (ensure_line_end(slice), true),
            (None, Some(text)) => {
                all_located = false;
                (ensure_line_end(text), false)
            }
            (None, None) => (String::new(), false),
        };
        let kind = block_kind(node_type(node));
        blocks.push(BlockView {
            index,
            kind,
            level: (kind == "heading")
                .then(|| attr(node, "level").and_then(Value::as_u64))
                .flatten(),
            text: plain_text(node),
            latex,
            lines: if exact { range } else { None },
            exact,
        });
    }
    BlockList {
        format: 1,
        blocks,
        preamble_end: begin_document_line(code_text),
        block_lines_located: all_located,
    }
}

fn ensure_line_end(text: &str) -> String {
    if text.ends_with('\n') {
        text.to_string()
    } else {
        format!("{text}\n")
    }
}

// ------------------------------------------------------------------ LaTeX → Blöcke

/// Ergebnis des Fragment-Imports.
#[derive(Clone, Debug, PartialEq)]
pub struct LatexBlocks {
    /// Tiptap-Knoten (oberste Ebene), mit `sourceLatex`/`sourceKey`/`sourceTight` wie beim Öffnen.
    pub blocks: Vec<Value>,
    pub warnings: Vec<String>,
    /// Anzahl der Blöcke, die als Roh-LaTeX erhalten bleiben.
    pub raw_block_count: usize,
}

/// LaTeX-Fragment in Dokumentblöcke umsetzen (gleicher Weg wie beim Öffnen; `settings` und
/// `preamble` sind die des Dokuments, damit eigene Umgebungen/Makros erkannt werden; `context` ist das
/// gesamte LaTeX des Dokuments für Abkürzungsdefinitionen). Leeres
/// Fragment → keine Blöcke (Löschen). Fehler als Protokollfehler (`TooLarge`, `ImportFailed`).
pub fn latex_to_blocks(
    fragment: &str,
    settings: &DocumentSettings,
    preamble: Option<&str>,
    context: Option<&str>,
) -> Result<LatexBlocks, RpcError> {
    if fragment.len() > MAX_CHANGE_BYTES {
        return Err(RpcError::new(
            ErrorCode::TooLarge,
            "Das LaTeX-Fragment ist größer als 4 MB.",
        )
        .with_data(json!({ "limit": MAX_CHANGE_BYTES })));
    }
    if fragment.trim().is_empty() {
        return Ok(LatexBlocks {
            blocks: Vec::new(),
            warnings: Vec::new(),
            raw_block_count: 0,
        });
    }
    for forbidden in ["\\documentclass", "\\begin{document}", "\\end{document}"] {
        if fragment.contains(forbidden) {
            return Err(RpcError::new(
                ErrorCode::ImportFailed,
                format!("Ein Fragment darf kein Dokumentgerüst enthalten ({forbidden})."),
            )
            .with_data(json!({ "warnings": [format!("enthält {forbidden}")] })));
        }
    }
    // Abschnittsumbrüche (Spalten/Querformat) hängen vom Layoutzustand davor ab: einzeln importiert
    // würden sie zu Roh-LaTeX und den Zustand der folgenden Blöcke verschieben. Nur in der Code-Ansicht.
    for marker in ["sectionbreak", "layout-start", "layout-end"] {
        if fragment.contains(&format!("VisuTeX-begin: {marker}")) {
            return Err(RpcError::new(
                ErrorCode::ImportFailed,
                "Abschnittsumbrüche und Layoutbereiche (Spalten, Querformat) lassen sich nur in der Code-Ansicht ändern.",
            )
            .with_data(json!({ "warnings": [format!("enthält den Marker {marker}")] })));
        }
    }
    // Eine Präambel mit \begin{document} wird davor abgeschnitten.
    let preamble = preamble
        .map(str::trim_end)
        .filter(|text| !text.is_empty())
        .map(|text| text.split("\\begin{document}").next().unwrap_or(text));
    let result = import_fragment(fragment, settings, preamble, context);
    let blocks = result
        .doc
        .get("content")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if blocks.len() > MAX_CHANGE_BLOCKS {
        return Err(RpcError::new(
            ErrorCode::TooLarge,
            "Das Fragment ergibt mehr als 500 Blöcke.",
        )
        .with_data(json!({ "limit": MAX_CHANGE_BLOCKS })));
    }
    Ok(LatexBlocks {
        blocks,
        warnings: result.warnings,
        raw_block_count: result.raw_block_count,
    })
}

// ------------------------------------------------------------------ Änderung eines Blocks

/// Der Abstand vor einem Block (`sourceTight`: im Original ohne Leerzeile angeschlossen) gehört zur
/// Stelle im Dokument, nicht zum Inhalt: beim Ersetzen übernimmt der erste neue Block ihn vom ersten
/// ersetzten Block (sonst entstünde nach dem Ersetzen durch das eigene LaTeX eine zusätzliche Leerzeile).
pub fn inherit_leading_gap(replaced_first: Option<&Value>, new_blocks: &mut [Value]) {
    let tight = replaced_first
        .and_then(|node| attr(node, "sourceTight"))
        .filter(|value| **value == Value::Bool(true))
        .cloned();
    let (Some(tight), Some(first)) = (tight, new_blocks.first_mut()) else {
        return;
    };
    if let Some(object) = first.as_object_mut() {
        let attrs = object
            .entry("attrs")
            .or_insert_with(|| Value::Object(serde_json::Map::new()));
        if let Some(attrs) = attrs.as_object_mut() {
            attrs.insert("sourceTight".into(), tight);
        }
    }
}

/// Warum sich ein Text nicht eindeutig einem Block zuordnen lässt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    /// Leerer Suchtext.
    Empty,
    NotFound,
    /// Mehrfach vorhanden (Anzahl).
    Ambiguous(usize),
    /// Liegt in der Präambel, über Blockgrenzen oder außerhalb der Blöcke (Begründung für den Nutzer).
    SpansBlocks(&'static str),
}

impl EditError {
    pub fn to_rpc(&self) -> RpcError {
        match self {
            EditError::Empty => RpcError::new(ErrorCode::InvalidParams, "Der Suchtext ist leer."),
            EditError::NotFound => RpcError::new(
                ErrorCode::NotFound,
                "Der Text kommt im LaTeX-Code nicht vor.",
            ),
            EditError::Ambiguous(count) => RpcError::new(
                ErrorCode::Ambiguous,
                format!("Der Text kommt {count}-mal vor; bitte mehr Umgebung angeben."),
            )
            .with_data(json!({ "count": count })),
            EditError::SpansBlocks(reason) => RpcError::new(ErrorCode::SpansBlocks, *reason),
        }
    }
}

/// Zugeordnete Änderung: Treffer (`start..end`) und der Block, in dem er vollständig liegt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocatedEdit {
    pub block: usize,
    /// Bytebereich des Treffers im LaTeX-Text.
    pub start: usize,
    pub end: usize,
    /// Bytebereich der Blockzeilen im LaTeX-Text (mit Zeilenende).
    pub block_start: usize,
    pub block_end: usize,
    /// Erste Zeile des Treffers (1-basiert).
    pub line: u32,
}

impl LocatedEdit {
    /// LaTeX des Blocks nach der Änderung (Treffer durch `new_text` ersetzt).
    pub fn edited_block(&self, latex: &str, new_text: &str) -> Option<String> {
        let before = latex.get(self.block_start..self.start)?;
        let after = latex.get(self.end..self.block_end)?;
        Some(format!("{before}{new_text}{after}"))
    }
}

/// Einziges Vorkommen von `old` im Text (überlappende Treffer zählen mit, damit „aa“ in „aaa“ mehrdeutig ist).
pub fn find_unique(latex: &str, old: &str) -> Result<Range<usize>, EditError> {
    if old.is_empty() {
        return Err(EditError::Empty);
    }
    let mut count = 0usize;
    let mut first = None;
    let mut from = 0usize;
    while let Some(found) = latex.get(from..).and_then(|rest| rest.find(old)) {
        let start = from + found;
        count += 1;
        if first.is_none() {
            first = Some(start);
        }
        let step = latex
            .get(start..)
            .and_then(|rest| rest.chars().next())
            .map_or(1, char::len_utf8);
        from = start + step;
    }
    match (count, first) {
        (0, _) | (_, None) => Err(EditError::NotFound),
        (1, Some(start)) => Ok(start..start + old.len()),
        (count, _) => Err(EditError::Ambiguous(count)),
    }
}

/// Ordnet einen eindeutig gefundenen Text einem Block zu (visuelle Ansicht). `block_lines` sind die
/// Blockzeilen im `latex` (`[0, 0]` = nicht gefunden). Treffer in der Präambel, über Blockgrenzen
/// oder zwischen Blöcken → `SpansBlocks`.
pub fn locate_latex_edit(
    latex: &str,
    block_lines: &[[u32; 2]],
    old: &str,
) -> Result<LocatedEdit, EditError> {
    let found = find_unique(latex, old)?;
    let starts = line_starts(latex);
    let line_of = |offset: usize| -> u32 {
        let index = starts.partition_point(|start| *start <= offset);
        u32::try_from(index).unwrap_or(u32::MAX).max(1)
    };
    let first_line = line_of(found.start);
    let last_line = line_of(found.end.saturating_sub(1).max(found.start));
    let begin_line = begin_document_line(latex);
    if begin_line > 0 && first_line <= begin_line {
        return Err(EditError::SpansBlocks(
            "Der Text liegt in der Präambel; sie lässt sich in der Code-Ansicht bearbeiten.",
        ));
    }
    let mut overlaps = false;
    for (block, range) in block_lines.iter().enumerate() {
        if range[0] == 0 || range[1] < range[0] {
            continue;
        }
        if first_line >= range[0] && last_line <= range[1] {
            let Some(span) = lines_range(latex, &starts, range[0], range[1]) else {
                continue;
            };
            return Ok(LocatedEdit {
                block,
                start: found.start,
                end: found.end,
                block_start: span.start,
                block_end: span.end,
                line: first_line,
            });
        }
        if first_line <= range[1] && last_line >= range[0] {
            overlaps = true;
        }
    }
    Err(EditError::SpansBlocks(if overlaps {
        "Der Text erstreckt sich über mehrere Blöcke."
    } else {
        "Der Text liegt außerhalb der Blöcke (zwischen Blöcken oder nach dem Dokument)."
    }))
}

// ------------------------------------------------------------------ Suchen

/// Suchoptionen (`document.find`, `document.replaceText`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    pub query: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    /// 0 = Vorgabe ([`DEFAULT_FIND_LIMIT`]); höchstens [`MAX_FIND_LIMIT`].
    pub limit: usize,
}

impl FindOptions {
    pub fn effective_limit(&self) -> usize {
        match self.limit {
            0 => DEFAULT_FIND_LIMIT,
            limit => limit.min(MAX_FIND_LIMIT),
        }
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn chars_equal_ignore_case(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// Länge (Bytes) des Treffers von `needle` am Anfang von `rest` (Groß/Klein ignoriert), sonst `None`.
fn match_ignore_case(rest: &str, needle: &[char]) -> Option<usize> {
    let mut chars = rest.char_indices();
    let mut end = 0;
    for expected in needle {
        let (index, actual) = chars.next()?;
        if !chars_equal_ignore_case(*expected, actual) {
            return None;
        }
        end = index + actual.len_utf8();
    }
    Some(end)
}

fn word_boundaries_ok(text: &str, range: &Range<usize>) -> bool {
    let before = text
        .get(..range.start)
        .and_then(|head| head.chars().next_back());
    let after = text.get(range.end..).and_then(|tail| tail.chars().next());
    !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
}

/// Regulärer Ausdruck der Suche (Groß/Klein, ganze Wörter wie die Suchleiste).
fn build_regex(options: &FindOptions) -> Result<regex::Regex, String> {
    let pattern = if options.whole_word {
        format!("\\b(?:{})\\b", options.query)
    } else {
        options.query.clone()
    };
    regex::RegexBuilder::new(&pattern)
        .case_insensitive(!options.case_sensitive)
        .size_limit(1 << 20)
        .build()
        .map_err(|error| {
            let message = error.to_string();
            format!(
                "Ungültiger regulärer Ausdruck: {}",
                message.lines().last().unwrap_or("").trim()
            )
        })
}

/// Ersetzungstexte für Treffer aus [`find_ranges`] (`document.replaceText`): ohne regulären Ausdruck
/// wörtlich, mit regulärem Ausdruck mit Gruppenbezügen (`$1`, `${name}`, `$$` für `$`) wie
/// `regex::Captures::expand`. Der Ausdruck wird am Trefferanfang im ganzen Text angewandt (Anker
/// und Wortgrenzen wirken wie beim Suchen).
pub fn replacement_texts(
    text: &str,
    options: &FindOptions,
    ranges: &[Range<usize>],
    replacement: &str,
) -> Result<Vec<String>, String> {
    if !options.regex {
        return Ok(vec![replacement.to_string(); ranges.len()]);
    }
    let regex = build_regex(options)?;
    let mut texts = Vec::with_capacity(ranges.len());
    for range in ranges {
        let mut expanded = String::new();
        match regex.captures_at(text, range.start) {
            Some(captures) if captures.get(0).map(|whole| whole.range()) == Some(range.clone()) => {
                captures.expand(replacement, &mut expanded);
            }
            _ => expanded.push_str(replacement),
        }
        texts.push(expanded);
    }
    Ok(texts)
}

/// Alle Treffer (Byte-Bereiche, nicht überlappend, ohne leere Treffer), höchstens `limit`.
/// Fehler (leere/zu lange Suche, ungültiger regulärer Ausdruck) als Text für `InvalidParams`.
pub fn find_ranges(
    text: &str,
    options: &FindOptions,
    limit: usize,
) -> Result<Vec<Range<usize>>, String> {
    if options.query.is_empty() {
        return Err("Der Suchtext ist leer.".into());
    }
    if options.query.len() > 1000 {
        return Err("Der Suchtext ist länger als 1000 Zeichen.".into());
    }
    let mut found: Vec<Range<usize>> = Vec::new();
    if options.regex {
        let regex = build_regex(options)?;
        for matched in regex.find_iter(text) {
            if matched.is_empty() {
                continue;
            }
            found.push(matched.range());
            if found.len() >= limit {
                break;
            }
        }
        return Ok(found);
    }
    if options.case_sensitive {
        for (start, matched) in text.match_indices(options.query.as_str()) {
            let range = start..start + matched.len();
            if options.whole_word && !word_boundaries_ok(text, &range) {
                continue;
            }
            found.push(range);
            if found.len() >= limit {
                break;
            }
        }
        return Ok(found);
    }
    let needle: Vec<char> = options.query.chars().collect();
    let mut position = 0usize;
    while position < text.len() && found.len() < limit {
        let Some(rest) = text.get(position..) else {
            break;
        };
        let Some((offset, _)) = rest
            .char_indices()
            .find(|(offset, _)| match_ignore_case(&rest[*offset..], &needle).is_some())
        else {
            break;
        };
        let start = position + offset;
        let Some(length) = text
            .get(start..)
            .and_then(|tail| match_ignore_case(tail, &needle))
        else {
            break;
        };
        let range = start..start + length;
        position = range.end.max(start + 1);
        if options.whole_word && !word_boundaries_ok(text, &range) {
            continue;
        }
        found.push(range);
    }
    Ok(found)
}

/// UTF-16-Länge eines Textstücks (Spalten und Längen zählen wie Monaco/JavaScript).
fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Umgebung eines Treffers: höchstens 40 Zeichen davor/danach, Zeilenumbrüche als Leerzeichen.
fn context_around(text: &str, range: &Range<usize>) -> String {
    let before: Vec<char> = text
        .get(..range.start)
        .map(|head| head.chars().rev().take(40).collect())
        .unwrap_or_default();
    let before: String = before.into_iter().rev().collect();
    let matched: String = text
        .get(range.clone())
        .map(|slice| slice.chars().take(200).collect())
        .unwrap_or_default();
    let after: String = text
        .get(range.end..)
        .map(|tail| tail.chars().take(40).collect())
        .unwrap_or_default();
    format!("{before}{matched}{after}").replace(['\r', '\n'], " ")
}

fn matched_text(text: &str, range: &Range<usize>) -> String {
    text.get(range.clone())
        .map(|slice| slice.chars().take(200).collect())
        .unwrap_or_default()
}

/// Treffer im Quelltext (Code-Ansicht): Zeile/Spalte 1-basiert, Spalte und Länge in UTF-16-Einheiten.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeMatch {
    pub line: u32,
    pub column: u32,
    pub length: u32,
    pub text: String,
    pub context: String,
}

/// Treffer im Klartext eines Blocks (visuelle Ansicht): `offset`/`length` in UTF-16-Einheiten.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockMatch {
    pub block: usize,
    pub offset: u32,
    pub length: u32,
    pub text: String,
    pub context: String,
}

fn invalid_params(reason: String) -> RpcError {
    RpcError::new(ErrorCode::InvalidParams, reason)
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Suchen im Quelltext (`document.find` in der Code-Ansicht).
pub fn find_in_code(text: &str, options: &FindOptions) -> Result<Vec<CodeMatch>, RpcError> {
    let ranges = find_ranges(text, options, options.effective_limit()).map_err(invalid_params)?;
    let starts = line_starts(text);
    Ok(ranges
        .iter()
        .map(|range| {
            let index = starts.partition_point(|start| *start <= range.start);
            let line_start = starts
                .get(index.saturating_sub(1))
                .copied()
                .unwrap_or_default();
            let column = text.get(line_start..range.start).map_or(0, utf16_len);
            CodeMatch {
                line: to_u32(index.max(1)),
                column: to_u32(column + 1),
                length: to_u32(text.get(range.clone()).map_or(0, utf16_len)),
                text: matched_text(text, range),
                context: context_around(text, range),
            }
        })
        .collect())
}

/// Suchen im Klartext der Blöcke (`document.find` in der visuellen Ansicht); Treffer überspannen keine Blöcke.
pub fn find_in_blocks(
    texts: &[String],
    options: &FindOptions,
) -> Result<Vec<BlockMatch>, RpcError> {
    let limit = options.effective_limit();
    let mut matches = Vec::new();
    for (block, text) in texts.iter().enumerate() {
        if matches.len() >= limit {
            break;
        }
        let remaining = limit - matches.len();
        for range in find_ranges(text, options, remaining).map_err(invalid_params)? {
            matches.push(BlockMatch {
                block,
                offset: to_u32(text.get(..range.start).map_or(0, utf16_len)),
                length: to_u32(text.get(range.clone()).map_or(0, utf16_len)),
                text: matched_text(text, &range),
                context: context_around(text, &range),
            });
        }
    }
    Ok(matches)
}

/// Klartext je Block (für [`find_in_blocks`]).
pub fn block_texts(doc: &Value) -> Vec<String> {
    children(doc).iter().map(plain_text).collect()
}

// ------------------------------------------------------------------ Projektpfade

/// Pfad nicht erlaubt (Begründung für die Meldung; Code `PathNotAllowed`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathError(pub String);

impl PathError {
    pub fn to_rpc(&self) -> RpcError {
        RpcError::new(ErrorCode::PathNotAllowed, self.0.clone())
    }
}

fn path_error(reason: &str) -> PathError {
    PathError(reason.to_string())
}

const RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

fn segment_allowed(segment: &str) -> Result<(), PathError> {
    if segment.chars().count() > 255 {
        return Err(path_error("Ein Pfadteil ist länger als 255 Zeichen."));
    }
    if segment
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
    {
        return Err(path_error(
            "Der Pfad enthält ein unzulässiges Zeichen (Laufwerk, Steuerzeichen oder < > : \" | ? *).",
        ));
    }
    if segment.ends_with('.') || segment.ends_with(' ') {
        return Err(path_error(
            "Pfadteile dürfen nicht auf „.“ oder Leerzeichen enden.",
        ));
    }
    let stem = segment.split('.').next().unwrap_or("").to_ascii_lowercase();
    if RESERVED_NAMES.contains(&stem.as_str()) {
        return Err(path_error(
            "Der Name ist unter Windows für Geräte reserviert.",
        ));
    }
    Ok(())
}

/// Prüft einen vom Add-on genannten Pfad relativ zum Projektordner und liefert den aufgelösten Pfad
/// (`project.*`, A.4.7). Erlaubt: Unterordner, Leerzeichen, `#`, `%`, `~` … in Dateinamen; `/` und `\`
/// als Trenner. Abgelehnt: leer, absolut (`/…`, `\…`, `\\server`), Laufwerke, `..`, NUL und andere
/// Steuerzeichen, reservierte Windows-Namen, Verknüpfungen nach außen.
///
/// Der vorhandene Teil des Pfades wird mit `canonicalize` aufgelöst (Verknüpfungen, Kurznamen wie
/// `PROGRA~1`, Groß/Klein) und muss im kanonischen Projektordner liegen; für neue Dateien wird der
/// vorhandene Elternordner geprüft und der Rest angehängt. Restrisiko (dokumentiert): zwischen Prüfen
/// und Schreiben kann ein anderer Prozess eine Verknüpfung austauschen (Wettlauf).
pub fn project_path(root: &Path, relative: &str) -> Result<PathBuf, PathError> {
    let normalized = relative.replace('\\', "/");
    if normalized.is_empty() || normalized.trim().is_empty() {
        return Err(path_error("Der Pfad ist leer."));
    }
    if normalized.contains('\0') {
        return Err(path_error("Der Pfad enthält ein NUL-Zeichen."));
    }
    if normalized.starts_with('/') {
        return Err(path_error(
            "Absolute Pfade und Netzwerkpfade sind nicht erlaubt; der Pfad muss relativ zum Projektordner sein.",
        ));
    }
    let mut segments: Vec<&str> = Vec::new();
    for segment in normalized.split('/') {
        match segment {
            "" | "." => continue,
            ".." => {
                return Err(path_error(
                    "„..“ ist nicht erlaubt; der Pfad muss im Projektordner bleiben.",
                ))
            }
            other => {
                segment_allowed(other)?;
                segments.push(other);
            }
        }
    }
    if segments.is_empty() {
        return Err(path_error("Der Pfad enthält keinen Dateinamen."));
    }
    let root = root
        .canonicalize()
        .map_err(|_| path_error("Der Projektordner ist nicht lesbar."))?;
    let mut candidate = root.clone();
    for segment in &segments {
        candidate.push(segment);
    }
    // Längsten vorhandenen Teil suchen (auch eine Verknüpfung zählt als vorhanden).
    let mut existing = candidate;
    let mut tail: Vec<OsString> = Vec::new();
    while std::fs::symlink_metadata(&existing).is_err() {
        let Some(name) = existing.file_name().map(|name| name.to_os_string()) else {
            return Err(path_error("Der Pfad ist nicht auflösbar."));
        };
        tail.push(name);
        if !existing.pop() {
            return Err(path_error("Der Pfad ist nicht auflösbar."));
        }
    }
    let resolved = existing
        .canonicalize()
        .map_err(|_| path_error("Der Pfad lässt sich nicht auflösen (defekte Verknüpfung?)."))?;
    if !resolved.starts_with(&root) {
        return Err(path_error(
            "Der Pfad liegt außerhalb des Projektordners (Verknüpfung nach außen?).",
        ));
    }
    if !tail.is_empty() && !resolved.is_dir() {
        return Err(path_error(
            "Ein Teil des Pfades ist eine Datei, kein Ordner.",
        ));
    }
    let mut result = resolved;
    for name in tail.iter().rev() {
        result.push(name);
    }
    Ok(result)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings() -> DocumentSettings {
        DocumentSettings::default()
    }

    fn doc() -> Value {
        json!({ "type": "doc", "content": [
            { "type": "heading", "attrs": { "level": 1 }, "content": [{ "type": "text", "text": "Einleitung" }] },
            { "type": "paragraph", "content": [{ "type": "text", "text": "Dies ist ein Absatz." }] },
            { "type": "mathBlock", "attrs": { "latex": "x^2", "numbered": false } },
            { "type": "pageBreak", "attrs": { "breakType": "page" } },
            { "type": "paragraph", "content": [{ "type": "text", "text": "Zweiter Absatz mit Wort." }] }
        ]})
    }

    fn options(settings: &DocumentSettings) -> ExportOptions<'_> {
        ExportOptions {
            settings,
            custom_preamble: None,
            addon_preamble: &[],
        }
    }

    #[test]
    fn block_list_has_types_text_latex_and_lines() {
        let settings = settings();
        let list = blocks_view(&doc(), &options(&settings), None);
        assert_eq!(list.format, 1);
        assert_eq!(list.blocks.len(), 5);
        let kinds: Vec<&str> = list.blocks.iter().map(|b| b.kind).collect();
        assert_eq!(
            kinds,
            ["heading", "paragraph", "math", "break", "paragraph"]
        );
        assert_eq!(list.blocks[0].level, Some(1));
        assert_eq!(list.blocks[0].text, "Einleitung");
        assert_eq!(list.blocks[0].latex, "\\chapter{Einleitung}\n");
        assert!(list.blocks.iter().all(|block| block.exact));
        assert!(list.block_lines_located);
        assert!(list.preamble_end > 1);
        // Zeilen sind aufsteigend und stimmen mit dem Export überein
        let latex = export_with_block_codes(&doc(), &options(&settings)).0.latex;
        let lines: Vec<&str> = latex.lines().collect();
        for block in &list.blocks {
            let [from, to] = block.lines.unwrap();
            let slice = lines[(from as usize - 1)..(to as usize)].join("\n") + "\n";
            assert_eq!(slice, block.latex);
        }
        let json = serde_json::to_value(&list).unwrap();
        assert_eq!(json["blocks"][0]["type"], "heading");
        assert_eq!(json["blocks"][1].get("level"), None);
        assert!(json["preambleEnd"].is_number());
    }

    #[test]
    fn block_list_prefers_given_code_and_falls_back_to_export() {
        let settings = settings();
        let exported = export_with_block_codes(&doc(), &options(&settings)).0.latex;
        // Fremder Code mit anderem Text: nur der Absatz stimmt noch → übrige Blöcke nicht gefunden
        let code =
            "\\documentclass{article}\n\\begin{document}\nDies ist ein Absatz.\n\\end{document}\n";
        let list = blocks_view(&doc(), &options(&settings), Some(code));
        assert!(!list.block_lines_located);
        let paragraph = &list.blocks[1];
        assert!(paragraph.exact);
        assert_eq!(paragraph.lines, Some([3, 3]));
        assert_eq!(list.preamble_end, 2);
        let heading = &list.blocks[0];
        assert!(!heading.exact);
        assert_eq!(heading.lines, None);
        assert_eq!(heading.latex, "\\chapter{Einleitung}\n");
        assert!(exported.contains("\\chapter{Einleitung}"));
    }

    #[test]
    fn every_known_node_type_maps_to_a_documented_kind() {
        let known = [
            "heading",
            "paragraph",
            "list",
            "quote",
            "math",
            "figure",
            "table",
            "code",
            "tikz",
            "latex",
            "directory",
            "break",
            "other",
        ];
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/full-document.json");
        let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let mut seen = std::collections::BTreeSet::new();
        for node in children(&fixture) {
            let kind = block_kind(node_type(node));
            assert!(known.contains(&kind), "{}", node_type(node));
            seen.insert((node_type(node).to_string(), kind));
        }
        for (node, kind) in [
            ("heading", "heading"),
            ("bulletList", "list"),
            ("orderedList", "list"),
            ("blockquote", "quote"),
            ("mathBlock", "math"),
            ("image", "figure"),
            ("subfigures", "figure"),
            ("table", "table"),
            ("codeBlock", "code"),
            ("tikzBlock", "tikz"),
            ("rawLatexBlock", "latex"),
            ("directoryBlock", "directory"),
            ("pageBreak", "break"),
            ("titlePage", "other"),
            ("etwasNeues", "other"),
        ] {
            assert_eq!(block_kind(node), kind);
        }
        // die ganze Fixture lässt sich in eine Blockliste umsetzen
        let settings = settings();
        let list = blocks_view(&fixture, &options(&settings), None);
        assert_eq!(list.blocks.len(), children(&fixture).len());
        assert!(list.blocks.iter().filter(|b| b.exact).count() > 0);
    }

    #[test]
    fn latex_to_blocks_covers_paragraph_list_math_environment_and_unknown() {
        let settings = settings();
        let blocks = |fragment: &str| latex_to_blocks(fragment, &settings, None, None).unwrap();
        let paragraph = blocks("Ein Absatz mit \\textbf{fett}.");
        assert_eq!(paragraph.blocks.len(), 1);
        assert_eq!(paragraph.blocks[0]["type"], "paragraph");
        assert!(paragraph.warnings.is_empty());

        let list = blocks("\\begin{itemize}\n\\item eins\n\\item zwei\n\\end{itemize}");
        assert_eq!(list.blocks[0]["type"], "bulletList");

        let math = blocks("\\[\n x^2 + y^2 = z^2\n\\]");
        assert_eq!(math.blocks[0]["type"], "mathBlock");

        let two = blocks("\\section{Titel}\n\nText danach.");
        let types: Vec<&str> = two
            .blocks
            .iter()
            .filter_map(|b| b["type"].as_str())
            .collect();
        assert_eq!(types, ["heading", "paragraph"]);

        let raw = blocks("\\begin{unbekanntesding}\ninhalt\n\\end{unbekanntesding}");
        assert_eq!(raw.blocks[0]["type"], "rawLatexBlock");
        assert_eq!(raw.raw_block_count, 1);
        assert!(!raw.warnings.is_empty());

        // leer = löschen
        assert!(blocks("  \n\n ").blocks.is_empty());
        assert!(blocks("").blocks.is_empty());
    }

    #[test]
    fn replaced_block_inherits_the_leading_gap() {
        let tight = json!({ "type": "paragraph", "attrs": { "sourceTight": true } });
        let loose = json!({ "type": "paragraph", "attrs": { "sourceTight": false } });
        let mut blocks = vec![json!({ "type": "paragraph" }), json!({ "type": "heading" })];
        inherit_leading_gap(Some(&loose), &mut blocks);
        assert!(blocks[0].get("attrs").is_none());
        inherit_leading_gap(None, &mut blocks);
        assert!(blocks[0].get("attrs").is_none());
        inherit_leading_gap(Some(&tight), &mut blocks);
        assert_eq!(blocks[0]["attrs"]["sourceTight"], true);
        assert!(blocks[1].get("attrs").is_none());
        inherit_leading_gap(Some(&tight), &mut []);
    }

    #[test]
    fn latex_to_blocks_rejects_document_structure_and_oversize() {
        let settings = settings();
        for fragment in [
            "\\documentclass{article}",
            "x \\begin{document} y",
            "\\end{document}",
        ] {
            let error = latex_to_blocks(fragment, &settings, None, None).unwrap_err();
            assert_eq!(
                error.known_code(),
                Some(ErrorCode::ImportFailed),
                "{fragment}"
            );
        }
        let section = r#"%% VisuTeX-begin: sectionbreak {"columns":2}
\clearpage
%% VisuTeX-end: sectionbreak
"#;
        let error = latex_to_blocks(section, &settings, None, None).unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::ImportFailed));
        let big = "a".repeat(MAX_CHANGE_BYTES + 1);
        let error = latex_to_blocks(&big, &settings, None, None).unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::TooLarge));
        let many = (0..MAX_CHANGE_BLOCKS + 1)
            .map(|i| format!("Absatz {i}"))
            .collect::<Vec<_>>()
            .join("\n\n");
        let error = latex_to_blocks(&many, &settings, None, None).unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::TooLarge));
        let exact = (0..MAX_CHANGE_BLOCKS)
            .map(|i| format!("Absatz {i}"))
            .collect::<Vec<_>>()
            .join("\n\n");
        assert_eq!(
            latex_to_blocks(&exact, &settings, None, None)
                .unwrap()
                .blocks
                .len(),
            MAX_CHANGE_BLOCKS
        );
    }

    #[test]
    fn latex_to_blocks_uses_the_document_preamble_for_custom_environments() {
        let settings = settings();
        let preamble = "\\documentclass{article}\n\\usepackage{tcolorbox}\n\\newtcolorbox{hinweis}{colback=blue!5}";
        let with = latex_to_blocks(
            "\\begin{hinweis}\nText\n\\end{hinweis}",
            &settings,
            Some(preamble),
            None,
        )
        .unwrap();
        assert_eq!(with.blocks[0]["type"], "environmentBlock");
        let without = latex_to_blocks(
            "\\begin{hinweis}\nText\n\\end{hinweis}",
            &settings,
            None,
            None,
        )
        .unwrap();
        assert_eq!(without.blocks[0]["type"], "rawLatexBlock");
        // eine Präambel mit \begin{document} wird davor abgeschnitten
        let full = format!("{preamble}\n\\begin{{document}}\nAlt\n\\end{{document}}");
        let again = latex_to_blocks("Neu", &settings, Some(&full), None).unwrap();
        assert_eq!(again.blocks.len(), 1);
    }

    fn sample_latex() -> String {
        "\\documentclass{article}\n\\usepackage{x}\n\\begin{document}\n\n\\section{Eins}\n\nHallo Welt,\nzweite Zeile.\n\nAnderer Absatz.\n\n\\end{document}\n".to_string()
    }

    // Blockzeilen von `sample_latex`: Zeile 5 (Überschrift), 7–8 (Absatz), 10 (Absatz)
    fn sample_lines() -> Vec<[u32; 2]> {
        vec![[5, 5], [7, 8], [10, 10]]
    }

    #[test]
    fn locate_edit_finds_unique_text_in_one_block() {
        let latex = sample_latex();
        let edit = locate_latex_edit(&latex, &sample_lines(), "Welt").unwrap();
        assert_eq!(edit.block, 1);
        assert_eq!(edit.line, 7);
        assert_eq!(&latex[edit.start..edit.end], "Welt");
        let block = &latex[edit.block_start..edit.block_end];
        assert_eq!(block, "Hallo Welt,\nzweite Zeile.\n");
        assert_eq!(
            edit.edited_block(&latex, "Erde").unwrap(),
            "Hallo Erde,\nzweite Zeile.\n"
        );
        // über zwei Zeilen innerhalb eines Blocks
        let multi = locate_latex_edit(&latex, &sample_lines(), "Welt,\nzweite").unwrap();
        assert_eq!(multi.block, 1);
        // Überschrift
        assert_eq!(
            locate_latex_edit(&latex, &sample_lines(), "Eins")
                .unwrap()
                .block,
            0
        );
    }

    #[test]
    fn locate_edit_reports_errors() {
        let latex = sample_latex();
        let lines = sample_lines();
        assert_eq!(
            locate_latex_edit(&latex, &lines, "gibtsnicht"),
            Err(EditError::NotFound)
        );
        assert_eq!(locate_latex_edit(&latex, &lines, ""), Err(EditError::Empty));
        // „Ab“ kommt genau einmal vor, „e“ mehrfach
        assert!(locate_latex_edit(&latex, &lines, "Ab").is_ok());
        let ambiguous = locate_latex_edit(&latex, &lines, "e").unwrap_err();
        assert!(matches!(ambiguous, EditError::Ambiguous(count) if count > 1));
    }

    #[test]
    fn locate_edit_rejects_preamble_block_spans_and_gaps() {
        let latex = sample_latex();
        let lines = sample_lines();
        let preamble = locate_latex_edit(&latex, &lines, "usepackage").unwrap_err();
        assert!(matches!(preamble, EditError::SpansBlocks(reason) if reason.contains("Präambel")));
        let begin = locate_latex_edit(&latex, &lines, "\\begin{document}").unwrap_err();
        assert!(matches!(begin, EditError::SpansBlocks(_)));
        let spans = locate_latex_edit(&latex, &lines, "Eins}\n\nHallo").unwrap_err();
        assert!(
            matches!(spans, EditError::SpansBlocks(reason) if reason.contains("mehrere Blöcke"))
        );
        let after = locate_latex_edit(&latex, &lines, "\\end{document}").unwrap_err();
        assert!(matches!(after, EditError::SpansBlocks(reason) if reason.contains("außerhalb")));
        // Fremddokument mit nicht gefundenen Blockzeilen ([0, 0]): nichts zuordenbar
        let unlocated = locate_latex_edit(&latex, &[[0, 0], [0, 0]], "Welt").unwrap_err();
        assert!(matches!(unlocated, EditError::SpansBlocks(_)));
        // Fehler werden zu Protokollfehlern mit Daten
        assert_eq!(
            EditError::Ambiguous(3).to_rpc().data,
            Some(json!({"count": 3}))
        );
        assert_eq!(
            EditError::NotFound.to_rpc().known_code(),
            Some(ErrorCode::NotFound)
        );
        assert_eq!(spans_code(&spans), Some(ErrorCode::SpansBlocks));
    }

    fn spans_code(error: &EditError) -> Option<ErrorCode> {
        error.to_rpc().known_code()
    }

    #[test]
    fn find_unique_counts_overlaps_and_handles_multibyte() {
        assert_eq!(find_unique("aaa", "aa"), Err(EditError::Ambiguous(2)));
        assert_eq!(find_unique("äöü ä", "ö"), Ok(2..4));
        assert_eq!(find_unique("ää", "ä"), Err(EditError::Ambiguous(2)));
        assert_eq!(find_unique("abc", "abcd"), Err(EditError::NotFound));
    }

    #[test]
    fn replacement_texts_literal_and_with_groups() {
        let text = "Max Muster, Erika Beispiel";
        let literal = FindOptions {
            query: "Max".into(),
            case_sensitive: true,
            ..Default::default()
        };
        let ranges = find_ranges(text, &literal, 10).unwrap();
        assert_eq!(
            replacement_texts(text, &literal, &ranges, "$1 x").unwrap(),
            ["$1 x"]
        );
        let regex = FindOptions {
            query: r"(\w+) (\w+)".into(),
            regex: true,
            case_sensitive: true,
            ..Default::default()
        };
        let ranges = find_ranges(text, &regex, 10).unwrap();
        assert_eq!(
            replacement_texts(text, &regex, &ranges, "$2, $1 ($$)").unwrap(),
            ["Muster, Max ($)", "Beispiel, Erika ($)"]
        );
        // Anker wirken im ganzen Text, nicht im Trefferausschnitt
        let anchored = FindOptions {
            query: r"^(\w)".into(),
            regex: true,
            case_sensitive: true,
            ..Default::default()
        };
        let ranges = find_ranges(text, &anchored, 10).unwrap();
        assert_eq!(ranges, [0..1]);
        assert_eq!(
            replacement_texts(text, &anchored, &ranges, "[$1]").unwrap(),
            ["[M]"]
        );
    }

    #[test]
    fn find_in_code_reports_line_column_and_utf16() {
        let text = "Zeile eins\nÄpfel und 😀 Äpfel\nletzte";
        let matches = find_in_code(
            text,
            &FindOptions {
                query: "Äpfel".into(),
                case_sensitive: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(matches.len(), 2);
        assert_eq!(
            (matches[0].line, matches[0].column, matches[0].length),
            (2, 1, 5)
        );
        // 😀 zählt als 2 UTF-16-Einheiten: „Äpfel und 😀 “ = 5+1+3+1+2+1 = 13 → Spalte 14
        assert_eq!((matches[1].line, matches[1].column), (2, 14));
        assert!(matches[1].context.contains("und"));
        assert!(!matches[1].context.contains('\n'));
    }

    #[test]
    fn find_options_case_word_regex_limit() {
        let text = "Wort wortwahl WORT\nwort_x wort.";
        let find = |query: &str, regex: bool, cs: bool, ww: bool, limit: usize| {
            find_in_code(
                text,
                &FindOptions {
                    query: query.into(),
                    regex,
                    case_sensitive: cs,
                    whole_word: ww,
                    limit,
                },
            )
            .unwrap()
            .len()
        };
        assert_eq!(find("wort", false, false, false, 0), 5);
        assert_eq!(find("wort", false, true, false, 0), 3);
        assert_eq!(find("wort", false, false, true, 0), 3); // Wort, WORT, wort. (nicht wortwahl, wort_x)
        assert_eq!(find("wort", false, false, false, 2), 2);
        assert_eq!(find("w[o]rt", true, false, false, 0), 5);
        assert_eq!(find("w[o]rt", true, true, true, 0), 1);
        assert_eq!(find("\\w+", true, true, false, 0), 5);
        // Grenzen
        assert_eq!(
            FindOptions {
                limit: 5000,
                ..Default::default()
            }
            .effective_limit(),
            MAX_FIND_LIMIT
        );
        assert_eq!(FindOptions::default().effective_limit(), DEFAULT_FIND_LIMIT);
        // Fehler
        let error = find_in_code(text, &FindOptions::default()).unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::InvalidParams));
        let bad = FindOptions {
            query: "(".into(),
            regex: true,
            ..Default::default()
        };
        assert_eq!(
            find_in_code(text, &bad).unwrap_err().known_code(),
            Some(ErrorCode::InvalidParams)
        );
        let long = FindOptions {
            query: "a".repeat(1001),
            ..Default::default()
        };
        assert!(find_in_code(text, &long).is_err());
        // leere Treffer (a*) hängen nicht
        let empty = FindOptions {
            query: "x*".into(),
            regex: true,
            case_sensitive: true,
            ..Default::default()
        };
        assert!(find_in_code("abc", &empty).unwrap().is_empty());
        // Groß/Klein mit Umlauten
        let umlaut = FindOptions {
            query: "ÄPFEL".into(),
            ..Default::default()
        };
        assert_eq!(find_in_code("äpfel Äpfel", &umlaut).unwrap().len(), 2);
    }

    #[test]
    fn find_in_blocks_does_not_cross_blocks() {
        let texts = vec![
            "Alpha Beta".to_string(),
            "Beta Gamma".to_string(),
            "Ende".to_string(),
        ];
        let matches = find_in_blocks(
            &texts,
            &FindOptions {
                query: "beta".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(matches.len(), 2);
        assert_eq!(
            (matches[0].block, matches[0].offset, matches[0].length),
            (0, 6, 4)
        );
        assert_eq!((matches[1].block, matches[1].offset), (1, 0));
        let spanning = find_in_blocks(
            &texts,
            &FindOptions {
                query: "Beta Beta".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(spanning.is_empty());
        let limited = find_in_blocks(
            &texts,
            &FindOptions {
                query: "a".into(),
                limit: 3,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(limited.len(), 3);
        assert_eq!(block_texts(&doc())[0], "Einleitung");
    }

    // ---- project_path

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "visutex-addonapi-{label}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn project_path_accepts_relative_paths_and_new_files() {
        let dir = TempDir::new("ok");
        std::fs::create_dir_all(dir.0.join("sub ordner")).unwrap();
        std::fs::write(dir.0.join("sub ordner").join("a#1 %b.tex"), "x").unwrap();
        std::fs::write(dir.0.join("haupt.tex"), "x").unwrap();
        let root = dir.0.canonicalize().unwrap();
        for relative in [
            "haupt.tex",
            "./haupt.tex",
            "sub ordner/a#1 %b.tex",
            "sub ordner\\a#1 %b.tex",
            "sub ordner//a#1 %b.tex",
            "neu.tex",
            "neuer/unter/ordner/datei mit Leerzeichen.tex",
            "PROGRA~1/x.tex",
        ] {
            let path = project_path(&dir.0, relative)
                .unwrap_or_else(|error| panic!("{relative}: {error:?}"));
            assert!(path.starts_with(&root), "{relative}: {}", path.display());
        }
        assert!(project_path(&dir.0, "neuer/unter/x.tex")
            .unwrap()
            .ends_with("neuer/unter/x.tex"));
        assert!(project_path(&dir.0, "haupt.tex").unwrap().is_file());
        // nichts wurde angelegt
        assert!(!dir.0.join("neuer").exists());
    }

    #[test]
    fn project_path_rejects_dangerous_paths() {
        let dir = TempDir::new("bad");
        std::fs::write(dir.0.join("datei.txt"), "x").unwrap();
        for relative in [
            "",
            " ",
            ".",
            "..",
            "../x",
            "a/../../x",
            "a/..",
            "..\\x",
            "C:\\x",
            "C:x",
            "c:/windows",
            "\\\\server\\share\\x",
            "//server/share",
            "/etc/passwd",
            "\\x",
            "a\0b",
            "a\nb",
            "datei.txt/unter",
            "aux",
            "NUL.txt",
            "com1",
            "ende.",
            "ende ",
            "a<b",
            "a|b",
            "a?b",
            "a*b",
            "a\"b",
            "x:y",
        ] {
            assert!(project_path(&dir.0, relative).is_err(), "{relative:?}");
        }
        let missing = dir.0.join("gibtsnicht");
        assert!(project_path(&missing, "x.tex").is_err());
        let error = project_path(&dir.0, "../x").unwrap_err();
        assert_eq!(error.to_rpc().known_code(), Some(ErrorCode::PathNotAllowed));
    }

    #[cfg(windows)]
    #[test]
    fn project_path_is_case_insensitive_on_windows() {
        let dir = TempDir::new("case");
        std::fs::create_dir_all(dir.0.join("Sub")).unwrap();
        std::fs::write(dir.0.join("Sub").join("Datei.tex"), "x").unwrap();
        let root = dir.0.canonicalize().unwrap();
        let path = project_path(&dir.0, "sub/DATEI.TEX").unwrap();
        assert!(path.starts_with(&root), "{}", path.display());
        let path = project_path(&dir.0, "SUB/neu.tex").unwrap();
        assert!(path.starts_with(&root), "{}", path.display());
    }

    #[test]
    fn project_path_rejects_links_pointing_outside() {
        let dir = TempDir::new("link");
        let outside = TempDir::new("outside");
        std::fs::write(outside.0.join("geheim.txt"), "x").unwrap();
        let inside_dir = dir.0.join("innen");
        std::fs::create_dir_all(&inside_dir).unwrap();
        #[cfg(unix)]
        let linked = {
            std::os::unix::fs::symlink(&outside.0, dir.0.join("aussen")).is_ok()
                && std::os::unix::fs::symlink(outside.0.join("geheim.txt"), dir.0.join("g.txt"))
                    .is_ok()
                && std::os::unix::fs::symlink(&inside_dir, dir.0.join("lokal")).is_ok()
        };
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_dir(&outside.0, dir.0.join("aussen")).is_ok()
            && std::os::windows::fs::symlink_file(
                outside.0.join("geheim.txt"),
                dir.0.join("g.txt"),
            )
            .is_ok()
            && std::os::windows::fs::symlink_dir(&inside_dir, dir.0.join("lokal")).is_ok();
        #[cfg(not(any(unix, windows)))]
        let linked = false;
        if !linked {
            eprintln!("Verknüpfungen nicht anlegbar (fehlende Rechte) – Teil übersprungen");
            return;
        }
        assert!(project_path(&dir.0, "aussen/geheim.txt").is_err());
        assert!(project_path(&dir.0, "aussen/neu.txt").is_err());
        assert!(project_path(&dir.0, "g.txt").is_err());
        // Verknüpfung innerhalb des Projekts ist erlaubt
        assert!(project_path(&dir.0, "lokal/neu.txt").is_ok());
    }
}
