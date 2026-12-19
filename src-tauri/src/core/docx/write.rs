//! Export: Dokument-JSON → Word-Dokument (`.docx`, WordprocessingML).
//!
//! Ein Durchlauf erzeugt `word/document.xml` samt Fußnoten, Kommentaren, Nummerierung, Fußzeile und
//! Bildern. Ein Vorlauf vergibt Nummern für Querverweise (Überschriften, Abbildungen, Tabellen,
//! Gleichungen) und Zitate. Was Word nicht selbst darstellen kann (TikZ, eigene Umgebungen,
//! Titelseiten, nicht übersetzbare Formeln), wird über `render` als Bild eingesetzt: alle solchen
//! Blöcke werden gesammelt und in **einem** Lauf gesetzt; im Text stehen bis dahin Platzhalter
//! (Steuerzeichen, die `xml::escape` aus Nutzertext entfernt). Ohne Bild bleibt der LaTeX-Code als
//! Code-Absatz stehen, mit Warnung.
//!
//! VisuTeX-eigene Inhalte, die Word nicht kennt, stehen in `ADDIN`-Feldern (Zitate,
//! Literatur- und Abkürzungsverzeichnis): Word zeigt das Feldergebnis und lässt es beim
//! Aktualisieren unverändert, der Import (`read.rs`) stellt daraus wieder die Knoten her.

use super::math_write::latex_to_omml;
use super::numbering::word_level_from_label;
use super::xml::escape;
use super::Warnings;
use crate::core::bibtex::{self, BibEntry};
use crate::core::escape::is_valid_key;
use crate::core::export::{
    attr, attr_bool, attr_f64, attr_str, children, content_hash, css_color_to_hex,
    effective_has_chapters, node_type, parse_data_url, text_content, tracked_change, Exporter,
};
use crate::core::import::latex_to_plain_text;
use crate::core::languages;
use crate::core::settings::DocumentSettings;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write};

/// Bild für den Export (vom Aufrufer geladen bzw. gesetzt).
#[derive(Clone, Debug)]
pub struct LoadedImage {
    pub bytes: Vec<u8>,
    /// `png`, `jpeg`, `gif`, `bmp` oder `tiff`
    pub extension: String,
    /// Natürliche Größe in EMU (1 mm = 36 000 EMU); bestimmt bei Bildern nur das Seitenverhältnis.
    pub width_emu: u64,
    pub height_emu: u64,
}

/// Optionen des Exportdialogs.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DocxExportOptions {
    /// `%`-Kommentarblöcke als Word-Kommentare mitnehmen (sonst weglassen)
    pub include_comments: bool,
    /// Nachverfolgte Änderungen als Word-Änderungen mitnehmen (sonst alle annehmen)
    pub include_changes: bool,
}

impl Default for DocxExportOptions {
    fn default() -> Self {
        Self {
            include_comments: true,
            include_changes: true,
        }
    }
}

/// Eingaben des Exports außer dem Dokument.
pub struct DocxSources<'a> {
    pub settings: &'a DocumentSettings,
    /// Eigene Präambel (für Kapitel-Erkennung)
    pub custom_preamble: Option<&'a str>,
    /// Inhalt der .bib-Datei (Zitate, Literaturverzeichnis)
    pub bibliography: Option<&'a str>,
    pub options: DocxExportOptions,
}

#[derive(Debug)]
pub struct DocxExport {
    pub bytes: Vec<u8>,
    pub warnings: Vec<String>,
}

const MAX_DEPTH: usize = 40;
const EMU_PER_MM: f64 = 36_000.0;
const TWIPS_PER_MM: f64 = 56.692_913;
/// Platzhalter-Begrenzer (Steuerzeichen kommen in maskiertem Text nie vor)
const MARK: char = '\u{1}';

const NAMESPACES: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture""#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

// ------------------------------------------------------------------ Hilfen

fn mm_to_twips(mm: f64) -> i64 {
    (mm * TWIPS_PER_MM).round() as i64
}

fn run_text(text: &str, deleted: bool) -> String {
    let tag = if deleted { "w:delText" } else { "w:t" };
    let mut out = String::new();
    let mut buffer = String::new();
    let flush = |buffer: &mut String, out: &mut String| {
        if !buffer.is_empty() {
            out.push_str(&format!(
                "<{tag} xml:space=\"preserve\">{}</{tag}>",
                escape(buffer)
            ));
            buffer.clear();
        }
    };
    for character in text.chars() {
        match character {
            '\t' => {
                flush(&mut buffer, &mut out);
                out.push_str("<w:tab/>");
            }
            '\n' => {
                flush(&mut buffer, &mut out);
                out.push_str("<w:br/>");
            }
            other => buffer.push(other),
        }
    }
    flush(&mut buffer, &mut out);
    out
}

fn field(instruction: &str, result: &str) -> String {
    format!(
        "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> {} </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>{result}<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>",
        escape(instruction)
    )
}

fn plain_run(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    format!("<w:r>{}</w:r>", run_text(text, false))
}

/// Wort für Abbildung/Tabelle in der Dokumentsprache (Beschriftungen, `SEQ`-Felder).
fn caption_words(bcp47: &str) -> (&'static str, &'static str) {
    match bcp47
        .split('-')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "de" => ("Abbildung", "Tabelle"),
        "fr" => ("Figure", "Tableau"),
        "es" => ("Figura", "Tabla"),
        "it" => ("Figura", "Tabella"),
        "pt" => ("Figura", "Tabela"),
        "nl" => ("Figuur", "Tabel"),
        "pl" => ("Rysunek", "Tabela"),
        "cs" => ("Obrázek", "Tabulka"),
        "sk" => ("Obrázok", "Tabuľka"),
        "sv" | "nb" | "no" => ("Figur", "Tabell"),
        "da" => ("Figur", "Tabel"),
        "fi" => ("Kuva", "Taulukko"),
        "tr" => ("Şekil", "Tablo"),
        "hr" | "sl" => ("Slika", "Tablica"),
        "hu" => ("ábra", "táblázat"),
        "ro" => ("Figura", "Tabelul"),
        "ca" => ("Figura", "Taula"),
        _ => ("Figure", "Table"),
    }
}

fn and_word(bcp47: &str) -> &'static str {
    match bcp47
        .split('-')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "de" => "und",
        "fr" => "et",
        "es" => "y",
        "it" | "pt" => "e",
        "nl" => "en",
        "pl" => "i",
        _ => "and",
    }
}

/// siunitx-Einheit → Text (häufige Makros; Unbekanntes ohne Backslash).
fn unit_text(unit: &str) -> String {
    const UNITS: &[(&str, &str)] = &[
        ("degreeCelsius", "°C"),
        ("celsius", "°C"),
        ("electronvolt", "eV"),
        ("candela", "cd"),
        ("coulomb", "C"),
        ("ampere", "A"),
        ("kelvin", "K"),
        ("second", "s"),
        ("minute", "min"),
        ("percent", "%"),
        ("pascal", "Pa"),
        ("newton", "N"),
        ("joule", "J"),
        ("hertz", "Hz"),
        ("henry", "H"),
        ("tesla", "T"),
        ("farad", "F"),
        ("metre", "m"),
        ("meter", "m"),
        ("litre", "l"),
        ("liter", "l"),
        ("gram", "g"),
        ("mole", "mol"),
        ("volt", "V"),
        ("watt", "W"),
        ("hour", "h"),
        ("byte", "B"),
        ("degree", "°"),
        ("ohm", "Ω"),
        ("kilo", "k"),
        ("milli", "m"),
        ("micro", "µ"),
        ("nano", "n"),
        ("centi", "c"),
        ("mega", "M"),
        ("giga", "G"),
        ("squared", "²"),
        ("cubed", "³"),
        ("per", "/"),
        ("bar", "bar"),
        ("bit", "bit"),
    ];
    let mut out = String::new();
    let mut rest = unit;
    while let Some(index) = rest.find('\\') {
        out.push_str(&rest[..index]);
        let after = &rest[index + 1..];
        let length = after
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(after.len());
        let name = &after[..length];
        match UNITS.iter().find(|(command, _)| *command == name) {
            Some((_, text)) => out.push_str(text),
            None => out.push_str(name),
        }
        rest = &after[length..];
    }
    out.push_str(rest);
    out.replace(['{', '}', '~'], "").replace('.', "·")
}

/// Nachnamen der Autoren eines BibTeX-Eintrags („Müller und Schmidt“, „Müller et al.“).
fn short_authors(entry: &BibEntry, and: &str) -> String {
    let names: Vec<String> = latex_to_plain_text(&entry.author)
        .split(" and ")
        .map(|name| {
            let name = name.trim();
            match name.split_once(',') {
                Some((last, _)) => last.trim().to_string(),
                None => name.rsplit(' ').next().unwrap_or(name).to_string(),
            }
        })
        .filter(|name| !name.is_empty())
        .collect();
    match names.len() {
        0 => latex_to_plain_text(&entry.title),
        1 => names[0].clone(),
        2 => format!("{} {and} {}", names[0], names[1]),
        _ => format!("{} et al.", names[0]),
    }
}

// ------------------------------------------------------------------ Zustände

#[derive(Clone, Copy, PartialEq)]
enum TargetKind {
    Heading,
    /// Überschrift ohne Nummer: Verweis zeigt ihren Text
    HeadingText,
    Figure,
    Table,
    Equation,
}

#[derive(Clone)]
struct Target {
    bookmark: String,
    number: String,
    kind: TargetKind,
}

#[derive(Clone, Copy)]
struct Section {
    columns: u8,
    landscape: bool,
    continuous: bool,
}

struct Pending {
    latex: String,
    inline: bool,
    fallback: String,
    alt: String,
}

#[derive(Clone, Default)]
struct RunProps {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    vert: Option<&'static str>,
    code: bool,
    color: Option<String>,
    background: Option<String>,
    size_half: Option<u32>,
    font: Option<String>,
    style: Option<&'static str>,
}

impl RunProps {
    fn xml(&self) -> String {
        let mut out = String::new();
        if let Some(style) = self.style {
            out.push_str(&format!("<w:rStyle w:val=\"{style}\"/>"));
        } else if self.code {
            out.push_str("<w:rStyle w:val=\"HTMLCode\"/>");
        }
        if let Some(font) = &self.font {
            let font = escape(font);
            out.push_str(&format!(
                "<w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\" w:cs=\"{font}\"/>"
            ));
        }
        if self.bold {
            out.push_str("<w:b/>");
        }
        if self.italic {
            out.push_str("<w:i/>");
        }
        if self.strike {
            out.push_str("<w:strike/>");
        }
        if let Some(color) = &self.color {
            out.push_str(&format!("<w:color w:val=\"{color}\"/>"));
        }
        if let Some(size) = self.size_half {
            out.push_str(&format!(
                "<w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>"
            ));
        }
        if self.underline {
            out.push_str("<w:u w:val=\"single\"/>");
        }
        if let Some(fill) = &self.background {
            out.push_str(&format!(
                "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>"
            ));
        }
        if let Some(vert) = self.vert {
            out.push_str(&format!("<w:vertAlign w:val=\"{vert}\"/>"));
        }
        if out.is_empty() {
            out
        } else {
            format!("<w:rPr>{out}</w:rPr>")
        }
    }
}

#[derive(Default)]
struct ParagraphProps {
    style: Option<String>,
    keep_next: bool,
    numbering: Option<(i64, u8)>,
    no_numbering: bool,
    border: bool,
    shading: Option<String>,
    tabs: Option<String>,
    line: Option<i64>,
    indent: Option<i64>,
    jc: Option<&'static str>,
    section: Option<String>,
}

impl ParagraphProps {
    fn xml(&self) -> String {
        let mut out = String::new();
        if let Some(style) = &self.style {
            out.push_str(&format!("<w:pStyle w:val=\"{style}\"/>"));
        }
        if self.keep_next {
            out.push_str("<w:keepNext/>");
        }
        if let Some((num_id, level)) = self.numbering {
            out.push_str(&format!(
                "<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{num_id}\"/></w:numPr>"
            ));
        } else if self.no_numbering {
            out.push_str("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"0\"/></w:numPr>");
        }
        if self.border {
            let line = "w:val=\"single\" w:sz=\"4\" w:space=\"4\" w:color=\"auto\"";
            out.push_str(&format!(
                "<w:pBdr><w:top {line}/><w:left {line}/><w:bottom {line}/><w:right {line}/></w:pBdr>"
            ));
        }
        if let Some(fill) = &self.shading {
            out.push_str(&format!(
                "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>"
            ));
        }
        if let Some(tabs) = &self.tabs {
            out.push_str(tabs);
        }
        if let Some(line) = self.line {
            out.push_str(&format!(
                "<w:spacing w:line=\"{line}\" w:lineRule=\"auto\"/>"
            ));
        }
        if let Some(indent) = self.indent {
            out.push_str(&format!("<w:ind w:left=\"{indent}\" w:firstLine=\"0\"/>"));
        }
        if let Some(jc) = self.jc {
            out.push_str(&format!("<w:jc w:val=\"{jc}\"/>"));
        }
        if let Some(section) = &self.section {
            out.push_str(section);
        }
        if out.is_empty() {
            out
        } else {
            format!("<w:pPr>{out}</w:pPr>")
        }
    }

    fn paragraph(&self, content: &str) -> String {
        format!("<w:p>{}{content}</w:p>", self.xml())
    }
}

/// Ebene einer Liste (eigene Nummerierungsdefinition je Liste).
struct ListLevel {
    ordered: bool,
    start: i64,
    format: String,
    text: String,
}

struct Writer<'a> {
    settings: &'a DocumentSettings,
    options: DocxExportOptions,
    exporter: Exporter<'a>,
    load_image: &'a mut dyn FnMut(&str, &str) -> Option<LoadedImage>,
    warnings: Warnings,
    language: Option<&'static languages::DocumentLanguage>,
    bcp47: String,
    text_width_emu: f64,
    text_width_twips: i64,
    // Teile und Beziehungen
    relationships: Vec<String>,
    hyperlinks: HashMap<String, String>,
    media: Vec<(String, Vec<u8>)>,
    media_by_hash: HashMap<String, String>,
    footnotes: Vec<String>,
    comments: Vec<String>,
    abstracts: Vec<String>,
    nums: Vec<String>,
    next_id: i64,
    next_rel: usize,
    doc_pr: u32,
    pending: Vec<Pending>,
    // Vorlauf
    targets: HashMap<String, Target>,
    citations: Vec<String>,
    bib: HashMap<String, BibEntry>,
    acronyms: Vec<(String, String, String)>,
    acronyms_used: HashSet<String>,
    has_bibliography_block: bool,
    // Zähler im Schreiblauf (gleiche Reihenfolge wie der Vorlauf)
    figure_no: usize,
    table_no: usize,
    equation_no: usize,
    has_fields: bool,
    section: Section,
    quote: bool,
    cell_align: Option<&'static str>,
    depth: usize,
}

impl<'a> Writer<'a> {
    fn id(&mut self) -> i64 {
        self.next_id += 1;
        self.next_id
    }

    fn rel(&mut self, kind: &str, target: &str, external: bool) -> String {
        self.next_rel += 1;
        let id = format!("rId{}", self.next_rel);
        self.relationships.push(format!(
            "<Relationship Id=\"{id}\" Type=\"{REL}/{kind}\" Target=\"{}\"{}/>",
            escape(target),
            if external {
                " TargetMode=\"External\""
            } else {
                ""
            }
        ));
        id
    }

    fn author_name(&self, id: &str) -> String {
        let id = id.trim();
        self.settings
            .review
            .authors
            .iter()
            .find(|author| author.id == id)
            .map(|author| author.name.trim().to_string())
            .filter(|name| !name.is_empty())
            .or_else(|| (!id.is_empty()).then(|| id.to_string()))
            .unwrap_or_else(|| "VisuTeX".to_string())
    }

    fn uses_author_year(&self) -> bool {
        self.settings.bibliography.style == "plainnat-authoryear"
    }

    // -------------------------------------------------------------- Vorlauf

    fn scan(&mut self, nodes: &[Value], heading_counters: &mut [usize; 6], depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let (mut figures, mut tables, mut equations) = (0usize, 0usize, 0usize);
        for node in nodes {
            let label = attr_str(node, "label");
            let label = label.trim();
            let mut target = None;
            match node_type(node) {
                "heading" => {
                    let level = attr_f64(node, "level").unwrap_or(1.0).clamp(1.0, 6.0) as usize;
                    if self.heading_numbered(node, level) {
                        heading_counters[level - 1] += 1;
                        for counter in heading_counters.iter_mut().skip(level) {
                            *counter = 0;
                        }
                        let number: Vec<String> = heading_counters[..level]
                            .iter()
                            .map(usize::to_string)
                            .collect();
                        target = Some((number.join("."), TargetKind::Heading));
                    } else {
                        target = Some((text_content(node), TargetKind::HeadingText));
                    }
                }
                "image" | "subfigures" if has_caption(node) => {
                    figures += 1;
                    target = Some(((self.figure_no + figures).to_string(), TargetKind::Figure));
                }
                "table" if has_caption(node) => {
                    tables += 1;
                    target = Some(((self.table_no + tables).to_string(), TargetKind::Table));
                }
                "mathBlock" if attr_bool(node, "numbered") == Some(true) => {
                    equations += 1;
                    target = Some((
                        (self.equation_no + equations).to_string(),
                        TargetKind::Equation,
                    ));
                }
                "citation" => {
                    for key in attr_str(node, "keys").split(',').map(str::trim) {
                        if is_valid_key(key) && !self.citations.iter().any(|seen| seen == key) {
                            self.citations.push(key.to_string());
                        }
                    }
                }
                "acronym" => {
                    let key = attr_str(node, "key");
                    if is_valid_key(&key) && !self.acronyms.iter().any(|(seen, _, _)| *seen == key)
                    {
                        let short = Some(attr_str(node, "short"))
                            .filter(|text| !text.is_empty())
                            .unwrap_or_else(|| key.clone());
                        let long = Some(attr_str(node, "long"))
                            .filter(|text| !text.is_empty())
                            .unwrap_or_else(|| key.clone());
                        self.acronyms.push((key, short, long));
                    }
                }
                "directoryBlock" if attr_str(node, "kind") == "bibliography" => {
                    self.has_bibliography_block = true;
                }
                _ => {}
            }
            if let Some((number, kind)) = target {
                if is_valid_key(label) && !self.targets.contains_key(label) {
                    let bookmark = format!("_Ref{:09}", 100_000 + self.targets.len());
                    self.targets.insert(
                        label.to_string(),
                        Target {
                            bookmark,
                            number,
                            kind,
                        },
                    );
                }
            }
            self.scan(children(node), heading_counters, depth + 1);
        }
        // Nummern fortlaufend über verschachtelte Inhalte (Tabellenzellen …)
        self.figure_no += figures;
        self.table_no += tables;
        self.equation_no += equations;
    }

    fn heading_numbered(&self, node: &Value, level: usize) -> bool {
        attr_bool(node, "numbered") != Some(false)
            && level <= self.settings.numbering_depth as usize
    }

    // -------------------------------------------------------------- Inline

    fn marks(&mut self, node: &Value) -> (RunProps, Option<String>) {
        let mut props = RunProps::default();
        let mut link = None;
        for mark in node
            .get("marks")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            match mark.get("type").and_then(Value::as_str).unwrap_or("") {
                "bold" => props.bold = true,
                "italic" => props.italic = true,
                "underline" => props.underline = true,
                "strike" => props.strike = true,
                "subscript" => props.vert = Some("subscript"),
                "superscript" => props.vert = Some("superscript"),
                "code" => props.code = true,
                "link" => {
                    let href = mark
                        .pointer("/attrs/href")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let lower = href.to_ascii_lowercase();
                    if lower.starts_with("https://")
                        || lower.starts_with("http://")
                        || lower.starts_with("mailto:")
                    {
                        link = Some(href);
                    }
                }
                "textStyle" => {
                    let get = |key: &str| {
                        mark.pointer(&format!("/attrs/{key}"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_string()
                    };
                    props.color = css_color_to_hex(&get("color"));
                    props.background = css_color_to_hex(&get("backgroundColor"));
                    props.size_half = get("fontSize")
                        .trim_end_matches("pt")
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|size| (4.0..=96.0).contains(size))
                        .map(|size| (size * 2.0).round() as u32);
                    let font = get("fontFamily");
                    if !font.is_empty() && font.len() < 64 {
                        props.font = Some(font.trim_matches(['"', '\'']).to_string());
                    }
                }
                _ => {}
            }
        }
        if props.code {
            props.font = None;
        }
        (props, link)
    }

    fn inline(&mut self, nodes: &[Value]) -> String {
        let nodes = reorder_replacements(nodes);
        let mut out = String::new();
        for node in &nodes {
            let change = tracked_change(node);
            let mut deleted = false;
            let mut wrap: Option<(&str, String)> = None;
            if let Some(change) = &change {
                let removes = matches!(change.kind.as_str(), "deleted" | "replacedOld");
                if !self.options.include_changes {
                    if removes {
                        continue;
                    }
                } else {
                    deleted = removes;
                    wrap = Some((
                        if removes { "w:del" } else { "w:ins" },
                        self.author_name(&change.author),
                    ));
                }
            }
            let (props, link) = self.marks(node);
            let mut xml = self.inline_node(node, &props, deleted);
            if xml.is_empty() {
                continue;
            }
            if let Some((tag, author)) = wrap {
                // Formeln/Felder lassen sich nicht als gelöschter Text markieren
                if !xml.contains("<m:oMath") && !xml.contains("w:fldChar") {
                    let id = self.id();
                    let date = change_date(node)
                        .map(|date| format!(" w:date=\"{}\"", escape(&date)))
                        .unwrap_or_default();
                    xml = format!(
                        "<{tag} w:id=\"{id}\" w:author=\"{}\"{date}>{xml}</{tag}>",
                        escape(&author)
                    );
                }
            }
            if let Some(href) = link {
                let id = match self.hyperlinks.get(&href) {
                    Some(id) => id.clone(),
                    None => {
                        let id = self.rel("hyperlink", &href, true);
                        self.hyperlinks.insert(href.clone(), id.clone());
                        id
                    }
                };
                xml = format!("<w:hyperlink r:id=\"{id}\">{xml}</w:hyperlink>");
            }
            out.push_str(&xml);
        }
        out
    }

    fn inline_node(&mut self, node: &Value, props: &RunProps, deleted: bool) -> String {
        let run = |text: &str, props: &RunProps| {
            if text.is_empty() {
                String::new()
            } else {
                format!("<w:r>{}{}</w:r>", props.xml(), run_text(text, deleted))
            }
        };
        match node_type(node) {
            "text" => {
                let mut props = props.clone();
                if node
                    .get("marks")
                    .and_then(Value::as_array)
                    .is_some_and(|marks| marks.iter().any(|mark| mark["type"] == "link"))
                    && props.style.is_none()
                {
                    props.style = Some("Hyperlink");
                }
                run(
                    node.get("text").and_then(Value::as_str).unwrap_or(""),
                    &props,
                )
            }
            "hardBreak" => "<w:r><w:br/></w:r>".to_string(),
            "inlineMath" => {
                let latex = attr_str(node, "latex");
                let latex = latex.trim();
                if latex.is_empty() {
                    return String::new();
                }
                match latex_to_omml(latex) {
                    Ok(inner) => format!("<m:oMath>{inner}</m:oMath>"),
                    Err(_) => {
                        let mut code = RunProps {
                            code: true,
                            ..RunProps::default()
                        };
                        code.vert = None;
                        let fallback = run(&format!("${latex}$"), &code);
                        self.defer(format!("${latex}$"), true, fallback, latex.to_string())
                    }
                }
            }
            "footnote" => {
                let id = self.footnotes.len() as i64 + 1;
                let text = attr_str(node, "text");
                self.footnotes.push(format!(
                    "<w:footnote w:id=\"{id}\"><w:p><w:pPr><w:pStyle w:val=\"FootnoteText\"/></w:pPr><w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr><w:footnoteRef/></w:r>{}</w:p></w:footnote>",
                    plain_run(&format!(" {}", text.trim()))
                ));
                format!(
                    "<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr><w:footnoteReference w:id=\"{id}\"/></w:r>"
                )
            }
            "citation" => self.citation(node, props),
            "crossReference" => self.cross_reference(node, props),
            "acronym" => {
                let key = attr_str(node, "key");
                let Some((_, short, long)) = self
                    .acronyms
                    .iter()
                    .find(|(existing, _, _)| *existing == key)
                    .cloned()
                else {
                    return run(&attr_str(node, "short"), props);
                };
                let first = self.acronyms_used.insert(key);
                let command = attr_str(node, "command");
                let plural = command.ends_with('p');
                let suffix = if plural { "s" } else { "" };
                let text = match command.trim_end_matches('p') {
                    "acs" => format!("{short}{suffix}"),
                    "acl" => format!("{long}{suffix}"),
                    "acf" => format!("{long}{suffix} ({short}{suffix})"),
                    _ if first => format!("{long}{suffix} ({short}{suffix})"),
                    _ => format!("{short}{suffix}"),
                };
                run(&text, props)
            }
            // Glossarbegriff: in Word der Begriff bzw. seine Beschreibung
            "glossaryTerm" => {
                let text = match attr_str(node, "command").as_str() {
                    "glsdesc" => attr_str(node, "description"),
                    _ => attr_str(node, "name"),
                };
                run(&text, props)
            }
            // verknüpfter Wert: in Word gewöhnlicher Text
            "dataValue" => run(&attr_str(node, "text"), props),
            "quantity" => {
                let decimal = self
                    .language
                    .map(|language| language.decimal.clone())
                    .unwrap_or_else(|| ".".into());
                let number = |text: String| {
                    let text = latex_to_plain_text(text.trim());
                    if decimal == "," {
                        text.replace('.', ",")
                    } else {
                        text
                    }
                };
                let value = number(attr_str(node, "value"));
                let value2 = number(attr_str(node, "value2"));
                let unit = unit_text(&attr_str(node, "unit"));
                let range = self
                    .language
                    .map(|language| language.range.clone())
                    .unwrap_or_else(|| " to ".into());
                let mut text = value;
                if !value2.is_empty() {
                    text.push_str(&range);
                    text.push_str(&value2);
                }
                if attr_str(node, "command") == "ang" {
                    text.push('°');
                } else if !unit.is_empty() {
                    if !text.is_empty() {
                        text.push('\u{202F}');
                    }
                    text.push_str(&unit);
                }
                run(&text, props)
            }
            "rawLatexInline" => {
                let latex = attr_str(node, "latex");
                if latex.trim().is_empty() {
                    return String::new();
                }
                self.warnings
                    .add("LaTeX-Befehl im Text als Code übernommen");
                let code = RunProps {
                    code: true,
                    ..RunProps::default()
                };
                run(&latex, &code)
            }
            _ => {
                let content = children(node);
                if content.is_empty() {
                    run(&text_content(node), props)
                } else {
                    self.inline(content)
                }
            }
        }
    }

    fn citation(&mut self, node: &Value, props: &RunProps) -> String {
        let keys: Vec<String> = attr_str(node, "keys")
            .split(',')
            .map(|key| key.trim().to_string())
            .filter(|key| is_valid_key(key))
            .collect();
        if keys.is_empty() {
            return String::new();
        }
        let command = attr_str(node, "command");
        let and = and_word(&self.bcp47);
        let mut parts = Vec::new();
        let textual = command == "citet";
        for key in &keys {
            let number = self
                .citations
                .iter()
                .position(|seen| seen == key)
                .map(|index| index + 1)
                .unwrap_or(0);
            let entry = self.bib.get(key);
            if entry.is_none() {
                self.warnings
                    .add("Zitat ohne Eintrag in der Literaturdatei als Schlüssel übernommen");
            }
            parts.push(match (entry, self.uses_author_year()) {
                (Some(entry), true) if textual => {
                    format!("{} ({})", short_authors(entry, and), entry.year.trim())
                }
                (Some(entry), true) => {
                    format!("{} {}", short_authors(entry, and), entry.year.trim())
                }
                (Some(entry), false) if textual => {
                    format!("{} [{number}]", short_authors(entry, and))
                }
                (Some(_), false) => number.to_string(),
                (None, _) => key.clone(),
            });
        }
        let prenote = attr_str(node, "prenote");
        let postnote = attr_str(node, "postnote");
        let mut inner = parts.join(if self.uses_author_year() { "; " } else { ", " });
        if !prenote.trim().is_empty() {
            inner = format!("{} {inner}", prenote.trim());
        }
        if !postnote.trim().is_empty() {
            inner = format!("{inner}, {}", postnote.trim());
        }
        let text = if textual {
            inner
        } else if self.uses_author_year() {
            format!("({inner})")
        } else {
            format!("[{inner}]")
        };
        let command = if command.chars().all(|c| c.is_ascii_alphabetic()) && !command.is_empty() {
            command
        } else {
            "cite".into()
        };
        self.has_fields = true;
        field(
            &format!("ADDIN VISUTEX_CITE {command} {}", keys.join(",")),
            &format!("<w:r>{}{}</w:r>", props.xml(), run_text(&text, false)),
        )
    }

    fn cross_reference(&mut self, node: &Value, props: &RunProps) -> String {
        let label = attr_str(node, "label");
        let kind = attr_str(node, "kind");
        let Some(target) = self.targets.get(label.trim()).cloned() else {
            self.warnings
                .add("Querverweis auf ein in Word nicht vorhandenes Ziel als „??“ übernommen");
            return format!("<w:r>{}{}</w:r>", props.xml(), run_text("??", false));
        };
        self.has_fields = true;
        let result = |text: &str| format!("<w:r>{}{}</w:r>", props.xml(), run_text(text, false));
        let switch = if target.kind == TargetKind::Heading {
            " \\r"
        } else {
            ""
        };
        match kind.as_str() {
            "pageref" => field(&format!("PAGEREF {} \\h", target.bookmark), &result("1")),
            "eqref" => format!(
                "{}{}{}",
                result("("),
                field(
                    &format!("REF {}{switch} \\h", target.bookmark),
                    &result(&target.number)
                ),
                result(")")
            ),
            "autoref" => {
                let (figure, table) = caption_words(&self.bcp47);
                let word = match target.kind {
                    TargetKind::Figure => figure,
                    TargetKind::Table => table,
                    TargetKind::Equation | TargetKind::Heading | TargetKind::HeadingText => "",
                };
                let reference = field(
                    &format!("REF {}{switch} \\h", target.bookmark),
                    &result(&target.number),
                );
                if word.is_empty() {
                    reference
                } else {
                    format!("{}{reference}", result(&format!("{word}\u{a0}")))
                }
            }
            _ => field(
                &format!("REF {}{switch} \\h", target.bookmark),
                &result(&target.number),
            ),
        }
    }

    /// Block/Formel später als Bild setzen; bis dahin Platzhalter im Text.
    fn defer(&mut self, latex: String, inline: bool, fallback: String, alt: String) -> String {
        self.pending.push(Pending {
            latex,
            inline,
            fallback,
            alt,
        });
        format!("{MARK}{}{MARK}", self.pending.len() - 1)
    }

    fn bookmarked(&mut self, label: &str, content: &str) -> String {
        match self
            .targets
            .get(label.trim())
            .map(|target| target.bookmark.clone())
        {
            Some(name) => {
                let id = self.id();
                format!(
                    "<w:bookmarkStart w:id=\"{id}\" w:name=\"{name}\"/>{content}<w:bookmarkEnd w:id=\"{id}\"/>"
                )
            }
            None => content.to_string(),
        }
    }

    // -------------------------------------------------------------- Blöcke

    fn blocks(&mut self, nodes: &[Value], body: &mut Vec<String>) {
        if self.depth > MAX_DEPTH {
            self.warnings
                .add("Zu tief verschachtelter Inhalt ausgelassen");
            return;
        }
        self.depth += 1;
        for node in nodes {
            self.block(node, body);
        }
        self.depth -= 1;
    }

    fn paragraph_props(&self, node: &Value) -> ParagraphProps {
        let mut props = ParagraphProps::default();
        if self.quote {
            props.style = Some("Quote".into());
        }
        props.jc = match attr_str(node, "textAlign").as_str() {
            "center" => Some("center"),
            "right" => Some("right"),
            "left" => Some("left"),
            "justify" => Some("both"),
            _ => self.cell_align,
        };
        if let Some(ratio) = attr_str(node, "lineHeight")
            .parse::<f64>()
            .ok()
            .filter(|ratio| (0.5..=4.0).contains(ratio))
        {
            props.line = Some((ratio * 240.0).round() as i64);
        }
        if let Some(steps) = attr_f64(node, "indent").filter(|steps| (1.0..=10.0).contains(steps)) {
            props.indent = Some((steps.round() as i64) * 709);
        }
        props.border = attr_str(node, "border") == "single";
        props.shading = css_color_to_hex(&attr_str(node, "paragraphShading"));
        props
    }

    fn block(&mut self, node: &Value, body: &mut Vec<String>) {
        match node_type(node) {
            "paragraph" => {
                let props = self.paragraph_props(node);
                let content = self.inline(children(node));
                body.push(props.paragraph(&content));
            }
            "heading" => {
                let level = attr_f64(node, "level").unwrap_or(1.0).clamp(1.0, 6.0) as usize;
                let mut props = ParagraphProps {
                    style: Some(format!("Heading{level}")),
                    no_numbering: !self.heading_numbered(node, level),
                    ..ParagraphProps::default()
                };
                props.jc = match attr_str(node, "textAlign").as_str() {
                    "center" => Some("center"),
                    "right" => Some("right"),
                    _ => None,
                };
                let content = self.inline(children(node));
                let content = self.bookmarked(&attr_str(node, "label"), &content);
                body.push(props.paragraph(&content));
            }
            "bulletList" | "orderedList" => self.list(node, 0, 0, 0, body),
            "blockquote" => {
                let previous = self.quote;
                self.quote = true;
                self.blocks(children(node), body);
                self.quote = previous;
            }
            "codeBlock" => {
                let text = text_content(node);
                for line in text.trim_end_matches('\n').split('\n') {
                    let props = ParagraphProps {
                        style: Some("Code".into()),
                        ..ParagraphProps::default()
                    };
                    let run = format!("<w:r>{}</w:r>", run_text(line, false));
                    body.push(props.paragraph(&run));
                }
            }
            "horizontalRule" => body.push(
                "<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"auto\"/></w:pBdr></w:pPr></w:p>".into(),
            ),
            "image" => self.image(node, body),
            "table" => self.table(node, body),
            "mathBlock" => self.math_block(node, body),
            "pageBreak" => self.page_break(node, body),
            "verticalSpace" => body.push("<w:p/>".into()),
            "maketitle" => self.title(body),
            "directoryBlock" => self.directory(node, body),
            "appendixMarker" => {}
            "rawLatexBlock" => self.raw_block(node, body),
            "include" | "includeBlock" => {
                self.warnings
                    .add("Eingebundene Teildatei (\\input) nicht übernommen");
            }
            _ => self.rendered_block(node, body),
        }
    }

    /// LaTeX-Code eines Blocks als Bild setzen lassen (Fallback: Code-Absatz).
    fn rendered_block(&mut self, node: &Value, body: &mut Vec<String>) {
        let latex = self.exporter.block(node);
        if latex.trim().is_empty() {
            return;
        }
        let fallback: String = latex
            .lines()
            .map(|line| {
                let props = ParagraphProps {
                    style: Some("Code".into()),
                    ..ParagraphProps::default()
                };
                props.paragraph(&plain_run(line))
            })
            .collect();
        let alt = match node_type(node) {
            "tikzBlock" => "Zeichnung",
            "titlePage" => "Titelseite",
            "mathBlock" => "Formel",
            _ => "LaTeX-Inhalt",
        };
        let token = self.defer(latex, false, fallback, alt.into());
        body.push(token);
    }

    fn raw_block(&mut self, node: &Value, body: &mut Vec<String>) {
        let raw = attr_str(node, "rawLatex");
        let lines: Vec<&str> = raw.lines().filter(|line| !line.trim().is_empty()).collect();
        if lines.is_empty() {
            return;
        }
        if lines.iter().all(|line| line.trim_start().starts_with('%')) {
            if self.options.include_comments {
                self.comment(&lines, body);
            }
            return;
        }
        // Einfache Layout-Befehle direkt abbilden
        let code: String = lines
            .iter()
            .map(|line| line.split('%').next().unwrap_or("").trim())
            .collect::<Vec<_>>()
            .join(" ");
        let commands: Vec<&str> = code.split_whitespace().collect();
        let page = [
            "\\newpage",
            "\\clearpage",
            "\\cleardoublepage",
            "\\pagebreak",
        ];
        let spacing = |command: &str| {
            matches!(
                command,
                "\\noindent" | "\\medskip" | "\\bigskip" | "\\smallskip" | "\\vfill" | "\\par"
            ) || command.starts_with("\\vspace")
                || command.starts_with("\\hfill")
        };
        if !commands.is_empty()
            && commands
                .iter()
                .all(|command| page.contains(command) || spacing(command))
        {
            if commands.iter().any(|command| page.contains(command)) {
                body.push("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>".into());
            }
            return;
        }
        self.rendered_block(node, body);
    }

    /// `%`-Kommentarblock → Word-Kommentar am vorigen Absatz.
    fn comment(&mut self, lines: &[&str], body: &mut Vec<String>) {
        let mut author = "VisuTeX".to_string();
        let mut date = String::new();
        let mut texts: Vec<String> = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let text = line.trim_start().trim_start_matches('%').trim().to_string();
            if index == 0 {
                // „% Kommentar (Autor, TT.MM.JJJJ): …“ (Word-Import) bzw. „% Notiz (…)“ (PDF-Notizen)
                let mut named = false;
                if let Some(rest) = text
                    .strip_prefix("Kommentar")
                    .or_else(|| text.strip_prefix("Notiz"))
                {
                    let rest = rest.trim_start();
                    let (head, message) = if let Some(inner) = rest.strip_prefix('(') {
                        match inner.split_once("):") {
                            Some((head, message)) => (head.to_string(), message.trim().to_string()),
                            None => (String::new(), rest.to_string()),
                        }
                    } else {
                        (
                            String::new(),
                            rest.trim_start_matches(':').trim().to_string(),
                        )
                    };
                    for part in head
                        .split(',')
                        .map(str::trim)
                        .filter(|part| !part.is_empty())
                    {
                        let pieces: Vec<&str> = part.split('.').collect();
                        if pieces.len() == 3
                            && pieces.iter().all(|piece| {
                                !piece.is_empty() && piece.chars().all(|c| c.is_ascii_digit())
                            })
                        {
                            date = format!(
                                "{:0>4}-{:0>2}-{:0>2}T00:00:00Z",
                                pieces[2], pieces[1], pieces[0]
                            );
                        } else if !named {
                            author = part.to_string();
                            named = true;
                        }
                    }
                    texts.push(message);
                    continue;
                }
            }
            texts.push(text);
        }
        let id = self.comments.len();
        let initials: String = author
            .split_whitespace()
            .filter_map(|part| part.chars().next())
            .take(4)
            .collect();
        let date_attr = if date.is_empty() {
            String::new()
        } else {
            format!(" w:date=\"{date}\"")
        };
        let mut paragraphs = String::new();
        for (index, text) in texts.iter().enumerate() {
            let reference = if index == 0 {
                "<w:r><w:rPr><w:rStyle w:val=\"CommentReference\"/></w:rPr><w:annotationRef/></w:r>"
            } else {
                ""
            };
            paragraphs.push_str(&format!(
                "<w:p><w:pPr><w:pStyle w:val=\"CommentText\"/></w:pPr>{reference}{}</w:p>",
                plain_run(text)
            ));
        }
        self.comments.push(format!(
            "<w:comment w:id=\"{id}\" w:author=\"{}\"{date_attr} w:initials=\"{}\">{paragraphs}</w:comment>",
            escape(&author),
            escape(&initials)
        ));
        let start = format!("<w:commentRangeStart w:id=\"{id}\"/>");
        let end = format!(
            "<w:commentRangeEnd w:id=\"{id}\"/><w:r><w:rPr><w:rStyle w:val=\"CommentReference\"/></w:rPr><w:commentReference w:id=\"{id}\"/></w:r>"
        );
        if let Some(last) = body.last_mut().filter(|last| last.ends_with("</w:p>")) {
            let open = [last.rfind("<w:p>"), last.rfind("<w:p ")]
                .into_iter()
                .flatten()
                .max();
            if let Some(open) = open {
                let after_open = last[open..].find('>').map(|index| open + index + 1);
                if let Some(after_open) = after_open {
                    let insert_at = if last[after_open..].starts_with("<w:pPr>") {
                        last[after_open..]
                            .find("</w:pPr>")
                            .map(|index| after_open + index + "</w:pPr>".len())
                            .unwrap_or(after_open)
                    } else {
                        after_open
                    };
                    let close = last.len() - "</w:p>".len();
                    last.insert_str(close, &end);
                    last.insert_str(insert_at, &start);
                    return;
                }
            }
        }
        body.push(format!("<w:p>{start}{end}</w:p>"));
    }

    /// Ebene dieser Liste; tiefere Listen bekommen eigene Definitionen (Word zählt je Definition,
    /// so beginnt jede Liste wie in LaTeX neu).
    fn list_level(&self, node: &Value) -> ListLevel {
        let ordered = node_type(node) == "orderedList";
        let start = attr_f64(node, "start")
            .filter(|start| (0.0..=100_000.0).contains(start))
            .unwrap_or(1.0) as i64;
        let custom = ordered
            .then(|| word_level_from_label(&attr_str(node, "listOptions"), 0))
            .flatten();
        let (format, text) = match custom {
            Some((format, text)) => (format.to_string(), text),
            None if ordered => ("decimal".to_string(), "%1.".to_string()),
            None => ("bullet".to_string(), "•".to_string()),
        };
        ListLevel {
            ordered,
            start,
            format,
            text,
        }
    }

    /// Nummerierungsdefinition samt `w:num` für eine Liste auf Ebene `ilvl`.
    fn list_definition(
        &mut self,
        level: &ListLevel,
        ilvl: u8,
        ordered_depth: usize,
        bullet_depth: usize,
    ) -> i64 {
        let abstract_id = self.abstracts.len() as i64 + 1;
        let num_id = abstract_id + 1;
        let mut levels = String::new();
        for index in 0u8..9 {
            let (format, text, start) = if index == ilvl {
                let text = if level.ordered {
                    // Standardmarken wie `enumerate` je Tiefe; eigene Marke aus `label=…`
                    if level.format == "decimal" && level.text == "%1." {
                        let defaults = [
                            ("decimal", "%n."),
                            ("lowerLetter", "(%n)"),
                            ("lowerRoman", "%n."),
                            ("upperLetter", "%n."),
                        ];
                        let (format, text) = defaults[ordered_depth.min(3)];
                        (
                            format.to_string(),
                            text.replace("%n", &format!("%{}", ilvl + 1)),
                        )
                    } else {
                        (
                            level.format.clone(),
                            level.text.replace("%1", &format!("%{}", ilvl + 1)),
                        )
                    }
                } else {
                    let bullets = ["•", "–", "*", "·"];
                    (
                        "bullet".to_string(),
                        bullets[bullet_depth.min(3)].to_string(),
                    )
                };
                (text.0, text.1, level.start)
            } else {
                ("decimal".to_string(), format!("%{}.", index + 1), 1)
            };
            let indent = 360 * (index as i64 + 1);
            levels.push_str(&format!(
                "<w:lvl w:ilvl=\"{index}\"><w:start w:val=\"{start}\"/><w:numFmt w:val=\"{format}\"/><w:lvlText w:val=\"{}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>",
                escape(&text),
                indent + 360
            ));
        }
        self.abstracts.push(format!(
            "<w:abstractNum w:abstractNumId=\"{abstract_id}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>{levels}</w:abstractNum>"
        ));
        self.nums.push(format!(
            "<w:num w:numId=\"{num_id}\"><w:abstractNumId w:val=\"{abstract_id}\"/></w:num>"
        ));
        num_id
    }

    fn list(
        &mut self,
        node: &Value,
        ilvl: u8,
        ordered_depth: usize,
        bullet_depth: usize,
        body: &mut Vec<String>,
    ) {
        if self.depth > MAX_DEPTH || ilvl > 8 {
            // Tiefer als Word erlaubt: als eingerückte Absätze
            self.blocks(children(node), body);
            return;
        }
        let level = self.list_level(node);
        let ordered = level.ordered;
        let num_id = self.list_definition(&level, ilvl, ordered_depth, bullet_depth);
        let (next_ordered, next_bullet) = if ordered {
            (ordered_depth + 1, bullet_depth)
        } else {
            (ordered_depth, bullet_depth + 1)
        };
        self.depth += 1;
        for item in children(node) {
            let mut numbered = false;
            for child in children(item) {
                match node_type(child) {
                    "paragraph" if !numbered => {
                        let mut props = self.paragraph_props(child);
                        props.style = Some("ListParagraph".into());
                        props.numbering = Some((num_id, ilvl));
                        props.indent = None;
                        let content = self.inline(children(child));
                        body.push(props.paragraph(&content));
                        numbered = true;
                    }
                    "paragraph" => {
                        let mut props = self.paragraph_props(child);
                        props.style = Some("ListParagraph".into());
                        props.indent = Some(360 * (ilvl as i64 + 2));
                        let content = self.inline(children(child));
                        body.push(props.paragraph(&content));
                    }
                    "bulletList" | "orderedList" => {
                        if !numbered {
                            // Punkt ohne eigenen Text: leere nummerierte Zeile
                            let props = ParagraphProps {
                                style: Some("ListParagraph".into()),
                                numbering: Some((num_id, ilvl)),
                                ..ParagraphProps::default()
                            };
                            body.push(props.paragraph(""));
                            numbered = true;
                        }
                        self.list(child, ilvl + 1, next_ordered, next_bullet, body);
                    }
                    _ => {
                        self.block(child, body);
                        numbered = true;
                    }
                }
            }
            if !numbered {
                let props = ParagraphProps {
                    style: Some("ListParagraph".into()),
                    numbering: Some((num_id, ilvl)),
                    ..ParagraphProps::default()
                };
                body.push(props.paragraph(""));
            }
        }
        self.depth -= 1;
    }

    fn caption_paragraph(&mut self, node: &Value, figure: bool) -> String {
        let (figure_word, table_word) = caption_words(&self.bcp47);
        let word = if figure { figure_word } else { table_word };
        let number = if figure {
            self.figure_no += 1;
            self.figure_no
        } else {
            self.table_no += 1;
            self.table_no
        };
        self.has_fields = true;
        let sequence = field(
            &format!("SEQ {} \\* ARABIC", word.replace(' ', "_")),
            &plain_run(&number.to_string()),
        );
        let sequence = self.bookmarked(&attr_str(node, "label"), &sequence);
        let caption = attr_str(node, "caption");
        let text = latex_to_plain_text(caption.trim());
        let props = ParagraphProps {
            style: Some("Caption".into()),
            keep_next: !figure,
            jc: Some("center"),
            ..ParagraphProps::default()
        };
        let tail = if text.is_empty() {
            String::new()
        } else {
            plain_run(&format!(": {text}"))
        };
        props.paragraph(&format!(
            "{}{sequence}{tail}",
            plain_run(&format!("{word} "))
        ))
    }

    fn drawing(&mut self, image: &LoadedImage, width_emu: f64, alt: &str) -> String {
        let hash = content_hash(&image.bytes);
        let rel_id = match self.media_by_hash.get(&hash) {
            Some(id) => id.clone(),
            None => {
                let name = format!("image{}.{}", self.media.len() + 1, image.extension);
                self.media
                    .push((format!("word/media/{name}"), image.bytes.clone()));
                let id = self.rel("image", &format!("media/{name}"), false);
                self.media_by_hash.insert(hash, id.clone());
                id
            }
        };
        let ratio = if image.width_emu > 0 {
            image.height_emu as f64 / image.width_emu as f64
        } else {
            0.75
        };
        let cx = width_emu.max(1.0).round() as u64;
        let cy = (width_emu * ratio).max(1.0).round() as u64;
        self.doc_pr += 1;
        let id = self.doc_pr;
        let alt = escape(alt);
        format!(
            "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Bild {id}\" descr=\"{alt}\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"Bild {id}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{rel_id}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
        )
    }

    fn image(&mut self, node: &Value, body: &mut Vec<String>) {
        let src = attr_str(node, "src");
        let path = attr_str(node, "latexPath");
        let alt = attr_str(node, "alt");
        let captioned = has_caption(node);
        let percent = attr_f64(node, "widthPercent")
            .filter(|percent| (1.0..=100.0).contains(percent))
            .unwrap_or(80.0);
        let props = ParagraphProps {
            keep_next: captioned,
            jc: Some("center"),
            ..ParagraphProps::default()
        };
        let loaded = if src.is_empty() && path.is_empty() {
            None
        } else {
            (self.load_image)(&src, &path)
        };
        match loaded {
            Some(image) => {
                let run = self.drawing(&image, self.text_width_emu * percent / 100.0, &alt);
                body.push(props.paragraph(&run));
            }
            None => {
                self.warnings
                    .add("Bild nicht gefunden – Platzhalter eingesetzt");
                let shown = if path.is_empty() {
                    alt.clone()
                } else {
                    path.clone()
                };
                let placeholder = RunProps {
                    italic: true,
                    ..RunProps::default()
                };
                body.push(props.paragraph(&format!(
                    "<w:r>{}{}</w:r>",
                    placeholder.xml(),
                    run_text(&format!("[Bild fehlt: {shown}]"), false)
                )));
            }
        }
        if captioned {
            let caption = self.caption_paragraph(node, true);
            body.push(caption);
        }
    }

    fn math_block(&mut self, node: &Value, body: &mut Vec<String>) {
        let latex = attr_str(node, "latex");
        let latex = latex.trim();
        if latex.is_empty() {
            return;
        }
        let environment = attr_str(node, "environment");
        let source = if matches!(
            environment.trim_end_matches('*'),
            "align" | "gather" | "multline" | "flalign" | "alignat" | "eqnarray"
        ) && !latex.starts_with("\\begin{")
        {
            format!("\\begin{{aligned}}{latex}\\end{{aligned}}")
        } else {
            latex.to_string()
        };
        let numbered = attr_bool(node, "numbered") == Some(true);
        let number = if numbered {
            self.equation_no += 1;
            Some(self.equation_no)
        } else {
            None
        };
        let omml = match latex_to_omml(&source) {
            Ok(inner) => inner,
            Err(_) => {
                self.warnings
                    .add("Formel ohne Word-Entsprechung als Bild eingesetzt");
                self.rendered_block(node, body);
                return;
            }
        };
        match number {
            None => body.push(format!(
                "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><m:oMathPara><m:oMath>{omml}</m:oMath></m:oMathPara></w:p>"
            )),
            Some(number) => {
                let middle = self.text_width_twips / 2;
                let props = ParagraphProps {
                    tabs: Some(format!(
                        "<w:tabs><w:tab w:val=\"center\" w:pos=\"{middle}\"/><w:tab w:val=\"right\" w:pos=\"{}\"/></w:tabs>",
                        self.text_width_twips
                    )),
                    ..ParagraphProps::default()
                };
                let number_run = self.bookmarked(&attr_str(node, "label"), &plain_run(&number.to_string()));
                body.push(props.paragraph(&format!(
                    "<w:r><w:tab/></w:r><m:oMath>{omml}</m:oMath><w:r><w:tab/><w:t>(</w:t></w:r>{number_run}<w:r><w:t>)</w:t></w:r>"
                )));
            }
        }
    }

    fn page_break(&mut self, node: &Value, body: &mut Vec<String>) {
        if attr_str(node, "breakType") != "section" {
            body.push("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>".into());
            return;
        }
        let columns = attr_f64(node, "columns")
            .filter(|columns| (1.0..=4.0).contains(columns))
            .map(|columns| columns as u8)
            .unwrap_or(self.section.columns);
        let landscape = match attr_str(node, "orientation").as_str() {
            "landscape" => true,
            "portrait" => false,
            _ => self.section.landscape,
        };
        let props = ParagraphProps {
            section: Some(self.section_properties(self.section)),
            ..ParagraphProps::default()
        };
        body.push(props.paragraph(""));
        self.section = Section {
            columns,
            landscape,
            continuous: landscape == self.section.landscape,
        };
    }

    fn section_properties(&self, section: Section) -> String {
        let (width, height) = self.settings.page_dimensions();
        let (short, long) = (width.min(height), width.max(height));
        let (width, height) = if section.landscape {
            (long, short)
        } else {
            (short, long)
        };
        let margins = &self.settings.margins;
        let kind = if section.continuous {
            "continuous"
        } else {
            "nextPage"
        };
        let orient = if section.landscape {
            " w:orient=\"landscape\""
        } else {
            ""
        };
        let columns = if section.columns > 1 {
            format!("<w:cols w:num=\"{}\" w:space=\"709\"/>", section.columns)
        } else {
            "<w:cols w:space=\"709\"/>".to_string()
        };
        format!(
            "<w:sectPr><w:footerReference w:type=\"default\" r:id=\"rIdFooter\"/><w:type w:val=\"{kind}\"/><w:pgSz w:w=\"{}\" w:h=\"{}\"{orient}/><w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"709\" w:footer=\"709\" w:gutter=\"0\"/>{columns}</w:sectPr>",
            mm_to_twips(width),
            mm_to_twips(height),
            mm_to_twips(margins.top),
            mm_to_twips(margins.right),
            mm_to_twips(margins.bottom),
            mm_to_twips(margins.left),
        )
    }

    fn title(&mut self, body: &mut Vec<String>) {
        let metadata = &self.settings.metadata;
        let title = metadata.title.trim().to_string();
        let author = metadata.author.trim().to_string();
        let props = ParagraphProps {
            style: Some("Title".into()),
            ..ParagraphProps::default()
        };
        body.push(props.paragraph(&plain_run(&title)));
        if !author.is_empty() {
            let props = ParagraphProps {
                style: Some("Author".into()),
                ..ParagraphProps::default()
            };
            body.push(props.paragraph(&plain_run(&author)));
        }
    }

    fn directory(&mut self, node: &Value, body: &mut Vec<String>) {
        let labels = self.language.map(|language| language.labels.clone());
        let label = |pick: fn(&languages::LanguageLabels) -> &String, fallback: &str| {
            labels
                .as_ref()
                .map(|labels| pick(labels).clone())
                .unwrap_or_else(|| fallback.to_string())
        };
        let (figure_word, table_word) = caption_words(&self.bcp47);
        match attr_str(node, "kind").as_str() {
            "contents" => {
                let heading = label(|labels| &labels.contents, "Contents");
                let depth = self.settings.toc_depth.clamp(1, 6);
                self.toc_field(
                    &heading,
                    &format!("TOC \\o \"1-{depth}\" \\h \\z \\u"),
                    body,
                );
            }
            "figures" => {
                let heading = label(|labels| &labels.figures, "List of Figures");
                self.toc_field(
                    &heading,
                    &format!("TOC \\h \\z \\c \"{figure_word}\""),
                    body,
                );
            }
            "tables" => {
                let heading = label(|labels| &labels.tables, "List of Tables");
                self.toc_field(&heading, &format!("TOC \\h \\z \\c \"{table_word}\""), body);
            }
            "bibliography" => self.bibliography(body),
            "acronyms" => self.acronym_list(body),
            _ => {}
        }
    }

    /// Verzeichnisfeld; Word füllt es beim Öffnen (Felder aktualisieren) bzw. per F9.
    fn toc_field(&mut self, heading: &str, instruction: &str, body: &mut Vec<String>) {
        self.has_fields = true;
        let props = ParagraphProps {
            style: Some("TOCHeading".into()),
            ..ParagraphProps::default()
        };
        body.push(props.paragraph(&plain_run(heading)));
        let hint = RunProps {
            italic: true,
            ..RunProps::default()
        };
        let result = format!(
            "<w:r>{}{}</w:r>",
            hint.xml(),
            run_text(
                "Verzeichnis wird beim Aktualisieren der Felder (F9) erstellt.",
                false
            )
        );
        body.push(format!("<w:p>{}</w:p>", field(instruction, &result)));
    }

    /// Feld über mehrere Absätze: Beginn im ersten, Ende im letzten Absatz.
    fn addin_block(
        &mut self,
        instruction: &str,
        paragraphs: Vec<(ParagraphProps, String)>,
        body: &mut Vec<String>,
    ) {
        self.has_fields = true;
        let count = paragraphs.len();
        for (index, (props, content)) in paragraphs.into_iter().enumerate() {
            let mut inner = String::new();
            if index == 0 {
                inner.push_str(&format!(
                    "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> {} </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>",
                    escape(instruction)
                ));
            }
            inner.push_str(&content);
            if index + 1 == count {
                inner.push_str("<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>");
            }
            body.push(props.paragraph(&inner));
        }
    }

    fn bibliography(&mut self, body: &mut Vec<String>) {
        let heading = self
            .language
            .map(|language| language.labels.bibliography.clone())
            .unwrap_or_else(|| "References".into());
        let and = and_word(&self.bcp47);
        let mut paragraphs = vec![(
            ParagraphProps {
                style: Some("BibliographyHeading".into()),
                ..ParagraphProps::default()
            },
            plain_run(&heading),
        )];
        let mut keys = self.citations.clone();
        if self.uses_author_year() {
            keys.sort_by_key(|key| {
                self.bib
                    .get(key)
                    .map(|entry| short_authors(entry, and).to_lowercase())
                    .unwrap_or_default()
            });
        }
        for key in &keys {
            let number = self
                .citations
                .iter()
                .position(|seen| seen == key)
                .map(|index| index + 1)
                .unwrap_or(0);
            let text = match self.bib.get(key) {
                Some(entry) => {
                    let authors = latex_to_plain_text(&entry.author).replace(" and ", "; ");
                    let title = latex_to_plain_text(&entry.title);
                    let container = latex_to_plain_text(&entry.container);
                    let mut parts = Vec::new();
                    if !authors.trim().is_empty() {
                        parts.push(format!("{}:", authors.trim()));
                    }
                    if !title.trim().is_empty() {
                        parts.push(format!("{}.", title.trim().trim_end_matches('.')));
                    }
                    if !container.trim().is_empty() {
                        parts.push(format!("{},", container.trim()));
                    }
                    if !entry.year.trim().is_empty() {
                        parts.push(format!("{}.", entry.year.trim()));
                    }
                    let text = parts.join(" ").trim_end_matches(',').to_string();
                    if self.uses_author_year() {
                        text
                    } else {
                        format!("[{number}]\t{text}")
                    }
                }
                None => format!("[{number}]\t{key}"),
            };
            paragraphs.push((
                ParagraphProps {
                    style: Some("Bibliography".into()),
                    ..ParagraphProps::default()
                },
                plain_run(&text),
            ));
        }
        self.addin_block("ADDIN VISUTEX_BIBLIOGRAPHY", paragraphs, body);
    }

    fn acronym_list(&mut self, body: &mut Vec<String>) {
        let heading = self
            .language
            .map(|language| language.labels.acronyms.clone())
            .unwrap_or_else(|| "Acronyms".into());
        let mut paragraphs = vec![(
            ParagraphProps {
                style: Some("BibliographyHeading".into()),
                ..ParagraphProps::default()
            },
            plain_run(&heading),
        )];
        let mut entries = self.acronyms.clone();
        entries.sort_by_key(|(_, short, _)| short.to_lowercase());
        for (_, short, long) in entries {
            let bold = RunProps {
                bold: true,
                ..RunProps::default()
            };
            paragraphs.push((
                ParagraphProps {
                    style: Some("AcronymEntry".into()),
                    ..ParagraphProps::default()
                },
                format!(
                    "<w:r>{}{}</w:r>{}",
                    bold.xml(),
                    run_text(&short, false),
                    plain_run(&format!("\t{long}"))
                ),
            ));
        }
        self.addin_block("ADDIN VISUTEX_ACRONYMS", paragraphs, body);
    }

    fn table(&mut self, node: &Value, body: &mut Vec<String>) {
        let rows = children(node);
        if rows.is_empty() {
            return;
        }
        if has_caption(node) {
            let caption = self.caption_paragraph(node, false);
            body.push(caption);
        }
        // Spaltenzahl: Zellen samt Spannen, belegte Spalten aus Zeilen darüber eingerechnet
        let span = |cell: &Value, key: &str| {
            attr_f64(cell, key)
                .filter(|value| (1.0..=63.0).contains(value))
                .unwrap_or(1.0) as usize
        };
        let mut columns = 0usize;
        {
            let mut carry: Vec<usize> = Vec::new();
            for row in rows {
                let mut column = 0usize;
                let mut next: Vec<usize> =
                    carry.iter().map(|rows| rows.saturating_sub(1)).collect();
                for cell in children(row) {
                    while carry.get(column).copied().unwrap_or(0) > 0 {
                        column += 1;
                    }
                    let (colspan, rowspan) = (span(cell, "colspan"), span(cell, "rowspan"));
                    if next.len() < column + colspan {
                        next.resize(column + colspan, 0);
                    }
                    for slot in next.iter_mut().skip(column).take(colspan) {
                        *slot = rowspan - 1;
                    }
                    column += colspan;
                }
                columns = columns.max(column).max(carry.len());
                carry = next;
            }
        }
        let columns = columns.clamp(1, 63);
        // Spaltenbreiten aus `colwidth` (Pixel) im Verhältnis, sonst gleich
        let mut widths = vec![0f64; columns];
        if let Some(first) = rows.first() {
            let mut column = 0;
            for cell in children(first) {
                let colspan = span(cell, "colspan");
                if let Some(values) = attr(cell, "colwidth").and_then(Value::as_array) {
                    for (offset, value) in values.iter().enumerate().take(colspan) {
                        if let (Some(width), Some(slot)) =
                            (value.as_f64(), widths.get_mut(column + offset))
                        {
                            *slot = width.max(0.0);
                        }
                    }
                }
                column += colspan;
            }
        }
        let known: f64 = widths.iter().sum();
        let twips: Vec<i64> = if known > 0.0 && widths.iter().all(|width| *width > 0.0) {
            widths
                .iter()
                .map(|width| (width / known * self.text_width_twips as f64).round() as i64)
                .collect()
        } else {
            vec![self.text_width_twips / columns as i64; columns]
        };
        let style = attr_str(node, "tableStyle");
        let line =
            |size: u32| format!("w:val=\"single\" w:sz=\"{size}\" w:space=\"0\" w:color=\"auto\"");
        let none = "w:val=\"nil\"";
        let borders = match style.as_str() {
            "booktabs" => format!(
                "<w:tblBorders><w:top {}/><w:left {none}/><w:bottom {}/><w:right {none}/><w:insideH {none}/><w:insideV {none}/></w:tblBorders>",
                line(12),
                line(12)
            ),
            "plain" => format!(
                "<w:tblBorders><w:top {none}/><w:left {none}/><w:bottom {none}/><w:right {none}/><w:insideH {none}/><w:insideV {none}/></w:tblBorders>"
            ),
            _ => format!(
                "<w:tblBorders><w:top {0}/><w:left {0}/><w:bottom {0}/><w:right {0}/><w:insideH {0}/><w:insideV {0}/></w:tblBorders>",
                line(4)
            ),
        };
        let mut xml = format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/><w:jc w:val=\"center\"/>{borders}<w:tblLayout w:type=\"fixed\"/><w:tblLook w:val=\"04A0\" w:firstRow=\"1\" w:lastRow=\"0\" w:firstColumn=\"0\" w:lastColumn=\"0\" w:noHBand=\"0\" w:noVBand=\"1\"/></w:tblPr><w:tblGrid>"
        );
        for width in &twips {
            xml.push_str(&format!("<w:gridCol w:w=\"{width}\"/>"));
        }
        xml.push_str("</w:tblGrid>");
        // carry[column] = (verbleibende Zeilen, Spaltenspanne)
        let mut carry: Vec<(usize, usize)> = vec![(0, 0); columns];
        let mut header_rows = true;
        let previous_align = self.cell_align;
        for row in rows {
            let cells = children(row);
            let header = header_rows
                && !cells.is_empty()
                && cells.iter().all(|cell| node_type(cell) == "tableHeader");
            header_rows = header;
            let mut row_xml = String::new();
            let mut column = 0usize;
            let emit_carried = |column: &mut usize,
                                row_xml: &mut String,
                                carry: &mut Vec<(usize, usize)>| {
                while *column < columns && carry[*column].0 > 0 {
                    let (remaining, colspan) = carry[*column];
                    carry[*column] = (remaining - 1, colspan);
                    let width: i64 = twips.iter().skip(*column).take(colspan).sum();
                    let grid = if colspan > 1 {
                        format!("<w:gridSpan w:val=\"{colspan}\"/>")
                    } else {
                        String::new()
                    };
                    row_xml.push_str(&format!(
                        "<w:tc><w:tcPr><w:tcW w:w=\"{width}\" w:type=\"dxa\"/>{grid}<w:vMerge/></w:tcPr><w:p/></w:tc>"
                    ));
                    *column += colspan.max(1);
                }
            };
            for cell in cells {
                emit_carried(&mut column, &mut row_xml, &mut carry);
                if column >= columns {
                    break;
                }
                let colspan = span(cell, "colspan").min(columns - column);
                let rowspan = span(cell, "rowspan");
                let width: i64 = twips.iter().skip(column).take(colspan).sum();
                let mut properties = format!("<w:tcW w:w=\"{width}\" w:type=\"dxa\"/>");
                if colspan > 1 {
                    properties.push_str(&format!("<w:gridSpan w:val=\"{colspan}\"/>"));
                }
                if rowspan > 1 {
                    properties.push_str("<w:vMerge w:val=\"restart\"/>");
                    carry[column] = (rowspan - 1, colspan);
                }
                if header && style == "booktabs" {
                    properties.push_str(&format!(
                        "<w:tcBorders><w:bottom {}/></w:tcBorders>",
                        line(6)
                    ));
                }
                self.cell_align = match attr_str(cell, "align").as_str() {
                    "center" => Some("center"),
                    "right" => Some("right"),
                    _ => Some("left"),
                };
                let mut content = Vec::new();
                self.blocks(children(cell), &mut content);
                let mut content = content.concat();
                if !content.ends_with("</w:p>") {
                    content.push_str("<w:p/>");
                }
                row_xml.push_str(&format!(
                    "<w:tc><w:tcPr>{properties}</w:tcPr>{content}</w:tc>"
                ));
                column += colspan;
            }
            emit_carried(&mut column, &mut row_xml, &mut carry);
            if row_xml.is_empty() {
                continue;
            }
            let row_props = if header {
                "<w:trPr><w:tblHeader/></w:trPr>"
            } else {
                ""
            };
            xml.push_str(&format!("<w:tr>{row_props}{row_xml}</w:tr>"));
        }
        self.cell_align = previous_align;
        xml.push_str("</w:tbl>");
        body.push(xml);
    }
}

/// Zeitpunkt einer Änderung (`date` der Marke, aus dem Word-Import), nur im ISO-Format.
fn change_date(node: &Value) -> Option<String> {
    let date = node
        .get("marks")?
        .as_array()?
        .iter()
        .find(|mark| mark.get("type").and_then(Value::as_str) == Some("trackedChange"))?
        .pointer("/attrs/date")?
        .as_str()?
        .trim();
    let valid = (10..=40).contains(&date.len())
        && date.chars().next().is_some_and(|c| c.is_ascii_digit())
        && date
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '-' | ':' | 'T' | 'Z' | '.' | '+'));
    valid.then(|| date.to_string())
}

fn has_caption(node: &Value) -> bool {
    !attr_str(node, "caption").trim().is_empty() || is_valid_key(attr_str(node, "label").trim())
}

/// `\replaced{neu}{alt}` steht im Dokument als „neu, alt“; Word erwartet erst die Löschung.
fn reorder_replacements(nodes: &[Value]) -> Vec<Value> {
    let kind_group = |node: &Value| {
        tracked_change(node)
            .filter(|change| !change.group.is_empty())
            .map(|change| (change.kind, change.group))
    };
    let mut out = Vec::with_capacity(nodes.len());
    let mut index = 0;
    while index < nodes.len() {
        if let Some((kind, group)) = kind_group(&nodes[index]) {
            if kind == "replacedNew" {
                let mut middle = index;
                while middle < nodes.len()
                    && kind_group(&nodes[middle]) == Some(("replacedNew".into(), group.clone()))
                {
                    middle += 1;
                }
                let mut end = middle;
                while end < nodes.len()
                    && kind_group(&nodes[end]) == Some(("replacedOld".into(), group.clone()))
                {
                    end += 1;
                }
                out.extend_from_slice(&nodes[middle..end]);
                out.extend_from_slice(&nodes[index..middle]);
                index = end;
                continue;
            }
        }
        out.push(nodes[index].clone());
        index += 1;
    }
    out
}

// ------------------------------------------------------------------ feste Teile

fn styles_xml(settings: &DocumentSettings, bcp47: &str, numbering_depth: usize) -> String {
    let font = escape(&settings.default_font_family);
    let size = (settings.default_font_size.clamp(6, 30) as u32) * 2;
    let line = (settings.line_spacing.clamp(0.5, 4.0) * 240.0).round() as i64;
    let lang = escape(bcp47);
    let normal_spacing = if settings.paragraph_style == "skip" {
        format!("<w:spacing w:after=\"120\" w:line=\"{line}\" w:lineRule=\"auto\"/>")
    } else {
        format!("<w:spacing w:after=\"0\" w:line=\"{line}\" w:lineRule=\"auto\"/><w:ind w:firstLine=\"340\"/>")
    };
    let mut styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:cs="{font}" w:eastAsia="{font}"/><w:sz w:val="{size}"/><w:szCs w:val="{size}"/><w:lang w:val="{lang}"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>"#
    );
    let mut paragraph = |id: &str, name: &str, extra_ppr: &str, rpr: &str, base: bool| {
        let based = if base {
            "<w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>"
        } else {
            ""
        };
        let ppr = if extra_ppr.is_empty() {
            String::new()
        } else {
            format!("<w:pPr>{extra_ppr}</w:pPr>")
        };
        let rpr = if rpr.is_empty() {
            String::new()
        } else {
            format!("<w:rPr>{rpr}</w:rPr>")
        };
        styles.push_str(&format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/>{based}<w:qFormat/>{ppr}{rpr}</w:style>"
        ));
    };
    paragraph(
        "Normal",
        "Normal",
        &format!("{normal_spacing}<w:jc w:val=\"both\"/>"),
        "",
        false,
    );
    let sizes = [32, 28, 26, 24, 22, 22];
    for level in 1..=6usize {
        let numbering = if level <= numbering_depth {
            format!(
                "<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"1\"/></w:numPr>",
                level - 1
            )
        } else {
            String::new()
        };
        paragraph(
            &format!("Heading{level}"),
            &format!("heading {level}"),
            &format!(
                "<w:keepNext/><w:keepLines/>{numbering}<w:spacing w:before=\"{}\" w:after=\"120\"/><w:ind w:left=\"0\" w:firstLine=\"0\"/><w:jc w:val=\"left\"/><w:outlineLvl w:val=\"{}\"/>",
                if level == 1 { 360 } else { 240 },
                level - 1
            ),
            &format!(
                "<w:b/><w:bCs/><w:sz w:val=\"{0}\"/><w:szCs w:val=\"{0}\"/>",
                sizes[level - 1]
            ),
            true,
        );
    }
    let plain = "<w:ind w:left=\"0\" w:firstLine=\"0\"/>";
    paragraph(
        "Title",
        "Title",
        &format!("<w:spacing w:before=\"240\" w:after=\"240\"/>{plain}<w:jc w:val=\"center\"/>"),
        "<w:sz w:val=\"40\"/><w:szCs w:val=\"40\"/>",
        true,
    );
    paragraph(
        "Author",
        "Author",
        &format!("<w:spacing w:after=\"360\"/>{plain}<w:jc w:val=\"center\"/>"),
        "<w:sz w:val=\"28\"/><w:szCs w:val=\"28\"/>",
        true,
    );
    paragraph(
        "Caption",
        "caption",
        &format!("<w:spacing w:before=\"120\" w:after=\"240\"/>{plain}<w:jc w:val=\"center\"/>"),
        "<w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/>",
        true,
    );
    paragraph(
        "Quote",
        "Quote",
        "<w:spacing w:before=\"120\" w:after=\"120\"/><w:ind w:left=\"567\" w:right=\"567\" w:firstLine=\"0\"/>",
        "",
        true,
    );
    paragraph(
        "Code",
        "Code",
        &format!("<w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/>{plain}<w:jc w:val=\"left\"/>"),
        "<w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\" w:cs=\"Courier New\"/><w:noProof/><w:sz w:val=\"18\"/><w:szCs w:val=\"18\"/>",
        true,
    );
    paragraph(
        "ListParagraph",
        "List Paragraph",
        "<w:ind w:firstLine=\"0\"/><w:contextualSpacing/>",
        "",
        true,
    );
    paragraph(
        "FootnoteText",
        "footnote text",
        &format!("{plain}<w:jc w:val=\"left\"/>"),
        "<w:sz w:val=\"18\"/><w:szCs w:val=\"18\"/>",
        true,
    );
    paragraph(
        "CommentText",
        "annotation text",
        plain,
        "<w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/>",
        true,
    );
    paragraph(
        "TOCHeading",
        "TOC Heading",
        &format!("<w:keepNext/><w:spacing w:before=\"360\" w:after=\"120\"/>{plain}<w:jc w:val=\"left\"/><w:outlineLvl w:val=\"9\"/>"),
        "<w:b/><w:bCs/><w:sz w:val=\"32\"/><w:szCs w:val=\"32\"/>",
        true,
    );
    paragraph(
        "BibliographyHeading",
        "Bibliography Heading",
        &format!("<w:keepNext/><w:spacing w:before=\"360\" w:after=\"120\"/>{plain}<w:jc w:val=\"left\"/>"),
        "<w:b/><w:bCs/><w:sz w:val=\"32\"/><w:szCs w:val=\"32\"/>",
        true,
    );
    paragraph(
        "Bibliography",
        "Bibliography",
        "<w:spacing w:after=\"60\"/><w:ind w:left=\"567\" w:hanging=\"567\"/><w:jc w:val=\"left\"/>",
        "",
        true,
    );
    paragraph(
        "AcronymEntry",
        "Acronym Entry",
        "<w:tabs><w:tab w:val=\"left\" w:pos=\"1701\"/></w:tabs><w:spacing w:after=\"60\"/><w:ind w:left=\"1701\" w:hanging=\"1701\"/><w:jc w:val=\"left\"/>",
        "",
        true,
    );
    for level in 1..=3 {
        paragraph(
            &format!("TOC{level}"),
            &format!("toc {level}"),
            &format!(
                "<w:ind w:left=\"{}\" w:firstLine=\"0\"/>",
                (level - 1) * 220
            ),
            "",
            true,
        );
    }
    paragraph(
        "Footer",
        "footer",
        &format!("{plain}<w:jc w:val=\"center\"/>"),
        "",
        true,
    );
    let character = |styles: &mut String, id: &str, name: &str, rpr: &str| {
        styles.push_str(&format!(
            "<w:style w:type=\"character\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:rPr>{rpr}</w:rPr></w:style>"
        ));
    };
    character(
        &mut styles,
        "Hyperlink",
        "Hyperlink",
        "<w:color w:val=\"0563C1\"/><w:u w:val=\"single\"/>",
    );
    character(
        &mut styles,
        "HTMLCode",
        "HTML Code",
        "<w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\" w:cs=\"Courier New\"/><w:noProof/>",
    );
    character(
        &mut styles,
        "FootnoteReference",
        "footnote reference",
        "<w:vertAlign w:val=\"superscript\"/>",
    );
    character(
        &mut styles,
        "CommentReference",
        "annotation reference",
        "<w:sz w:val=\"16\"/><w:szCs w:val=\"16\"/>",
    );
    styles.push_str("<w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/><w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style>");
    styles.push_str("</w:styles>");
    styles
}

fn heading_abstract() -> String {
    let mut levels = String::new();
    for level in 0..9usize {
        let text: Vec<String> = (1..=level + 1).map(|index| format!("%{index}")).collect();
        let style = if level < 6 {
            format!("<w:pStyle w:val=\"Heading{}\"/>", level + 1)
        } else {
            String::new()
        };
        levels.push_str(&format!(
            "<w:lvl w:ilvl=\"{level}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/>{style}<w:suff w:val=\"space\"/><w:lvlText w:val=\"{}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"0\" w:firstLine=\"0\"/></w:pPr></w:lvl>",
            text.join(".")
        ));
    }
    format!(
        "<w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"multilevel\"/>{levels}</w:abstractNum>"
    )
}

fn footer_xml() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr {NAMESPACES}><w:p><w:pPr><w:pStyle w:val="Footer"/><w:jc w:val="center"/></w:pPr>{}</w:p></w:ftr>"#,
        field("PAGE", "<w:r><w:t>1</w:t></w:r>")
    )
}

fn core_xml(settings: &DocumentSettings) -> String {
    let metadata = &settings.metadata;
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>{}</dc:title><dc:subject>{}</dc:subject><dc:creator>{}</dc:creator><cp:keywords>{}</cp:keywords></cp:coreProperties>"#,
        escape(metadata.title.trim()),
        escape(metadata.subject.trim()),
        escape(metadata.author.trim()),
        escape(metadata.keywords.trim()),
    )
}

/// Platzhalter `MARK<n>MARK` (aus `defer`) durch `replacements[n]` ersetzen – ein Durchlauf.
/// `MARK` kann nicht aus Nutzertext stammen (Steuerzeichen, `xml::escape` entfernt sie).
fn fill_placeholders(body: &str, replacements: &[String]) -> String {
    let mut out = String::with_capacity(body.len());
    let mut parts = body.split(MARK);
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    while let Some(index) = parts.next() {
        match index
            .parse::<usize>()
            .ok()
            .and_then(|index| replacements.get(index))
        {
            Some(replacement) => out.push_str(replacement),
            None => {
                out.push(MARK);
                out.push_str(index);
                out.push(MARK);
            }
        }
        if let Some(text) = parts.next() {
            out.push_str(text);
        }
    }
    out
}

/// Dokument → `.docx`. `load_image(src, latexPath)` liefert eingebundene Bilder (PNG/JPEG/GIF …);
/// `render(blöcke)` setzt LaTeX-Blöcke als Bilder (ein Lauf für alle, `None` = nicht möglich).
pub fn export_docx(
    doc: &Value,
    sources: &DocxSources,
    load_image: &mut dyn FnMut(&str, &str) -> Option<LoadedImage>,
    render: &mut dyn FnMut(&[String]) -> Vec<Option<LoadedImage>>,
) -> Result<DocxExport, String> {
    let settings = sources.settings;
    let language = languages::all()
        .iter()
        .find(|language| language.id == settings.language);
    let bcp47 = language
        .map(|language| language.bcp47.clone())
        .unwrap_or_else(|| "de-DE".into());
    let (page_width, _) = settings.page_dimensions();
    // Satzspiegelbreite (`page_dimensions` berücksichtigt das Querformat schon)
    let text_mm = (page_width - settings.margins.left - settings.margins.right).max(20.0);
    let has_chapters = effective_has_chapters(settings, sources.custom_preamble);
    let mut writer = Writer {
        settings,
        options: sources.options,
        exporter: Exporter::new(settings, has_chapters),
        load_image,
        warnings: Warnings::default(),
        language,
        bcp47: bcp47.clone(),
        text_width_emu: text_mm * EMU_PER_MM,
        text_width_twips: mm_to_twips(text_mm),
        relationships: Vec::new(),
        hyperlinks: HashMap::new(),
        media: Vec::new(),
        media_by_hash: HashMap::new(),
        footnotes: Vec::new(),
        comments: Vec::new(),
        abstracts: Vec::new(),
        nums: Vec::new(),
        next_id: 0,
        next_rel: 10,
        doc_pr: 0,
        pending: Vec::new(),
        targets: HashMap::new(),
        citations: Vec::new(),
        bib: sources
            .bibliography
            .map(bibtex::parse)
            .unwrap_or_default()
            .into_iter()
            .map(|entry| (entry.key.clone(), entry))
            .collect(),
        acronyms: Vec::new(),
        acronyms_used: HashSet::new(),
        has_bibliography_block: false,
        figure_no: 0,
        table_no: 0,
        equation_no: 0,
        has_fields: false,
        section: Section {
            columns: settings.columns.clamp(1, 4),
            landscape: settings.orientation == "landscape",
            continuous: false,
        },
        quote: false,
        cell_align: None,
        depth: 0,
    };
    let content = children(doc);
    let mut counters = [0usize; 6];
    writer.scan(content, &mut counters, 0);
    writer.figure_no = 0;
    writer.table_no = 0;
    writer.equation_no = 0;

    let mut body = Vec::new();
    writer.blocks(content, &mut body);
    if !writer.citations.is_empty() && !writer.has_bibliography_block {
        writer.bibliography(&mut body);
    }
    let final_section = writer.section_properties(writer.section);
    let mut body = body.concat();

    // Gesammelte LaTeX-Blöcke in einem Lauf setzen
    if !writer.pending.is_empty() {
        let latex: Vec<String> = writer
            .pending
            .iter()
            .map(|item| item.latex.clone())
            .collect();
        let images = render(&latex);
        let pending = std::mem::take(&mut writer.pending);
        let mut failed = 0usize;
        let mut replacements = Vec::with_capacity(pending.len());
        for (index, item) in pending.iter().enumerate() {
            let image = images.get(index).cloned().flatten();
            let replacement = match image {
                Some(image) => {
                    let width = (image.width_emu as f64).min(writer.text_width_emu);
                    let run = writer.drawing(&image, width, &item.alt);
                    if item.inline {
                        run
                    } else {
                        format!("<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr>{run}</w:p>")
                    }
                }
                None => {
                    failed += 1;
                    item.fallback.clone()
                }
            };
            replacements.push(replacement);
        }
        // einmal an den Platzhaltern teilen (früher je Block `replacen` über den ganzen Text)
        body = fill_placeholders(&body, &replacements);
        for _ in 0..failed {
            writer
                .warnings
                .add("LaTeX-Inhalt ließ sich nicht als Bild setzen – als Code übernommen");
        }
    }

    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document {NAMESPACES}><w:body>{body}{final_section}</w:body></w:document>"
    );

    // Nummerierung: Definition 0 = Überschriften (numId 1), danach je Liste eine eigene
    let mut numbering = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">{}",
        heading_abstract()
    );
    for item in &writer.abstracts {
        numbering.push_str(item);
    }
    numbering.push_str("<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>");
    for item in &writer.nums {
        numbering.push_str(item);
    }
    numbering.push_str("</w:numbering>");

    let separator = "<w:footnote w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>";
    let footnotes = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:footnotes {NAMESPACES}>{separator}{}</w:footnotes>",
        writer.footnotes.concat()
    );
    let update = if writer.has_fields {
        "<w:updateFields w:val=\"true\"/>"
    } else {
        ""
    };
    let settings_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\"><w:defaultTabStop w:val=\"709\"/><w:characterSpacingControl w:val=\"doNotCompress\"/>{update}<w:footnotePr><w:footnote w:id=\"-1\"/><w:footnote w:id=\"0\"/></w:footnotePr><w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat><m:mathPr><m:mathFont m:val=\"Cambria Math\"/></m:mathPr></w:settings>"
    );

    let mut rels = vec![
        format!("<Relationship Id=\"rId1\" Type=\"{REL}/styles\" Target=\"styles.xml\"/>"),
        format!("<Relationship Id=\"rId2\" Type=\"{REL}/numbering\" Target=\"numbering.xml\"/>"),
        format!("<Relationship Id=\"rId3\" Type=\"{REL}/settings\" Target=\"settings.xml\"/>"),
        format!("<Relationship Id=\"rId4\" Type=\"{REL}/footnotes\" Target=\"footnotes.xml\"/>"),
        format!("<Relationship Id=\"rIdFooter\" Type=\"{REL}/footer\" Target=\"footer1.xml\"/>"),
    ];
    let has_comments = !writer.comments.is_empty();
    if has_comments {
        rels.push(format!(
            "<Relationship Id=\"rId5\" Type=\"{REL}/comments\" Target=\"comments.xml\"/>"
        ));
    }
    rels.extend(writer.relationships.iter().cloned());
    let document_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>",
        rels.concat()
    );
    let package_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>";

    let wordml = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let mut types = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"jpg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/><Default Extension=\"bmp\" ContentType=\"image/bmp\"/><Default Extension=\"tiff\" ContentType=\"image/tiff\"/><Override PartName=\"/word/document.xml\" ContentType=\"{wordml}.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"{wordml}.styles+xml\"/><Override PartName=\"/word/numbering.xml\" ContentType=\"{wordml}.numbering+xml\"/><Override PartName=\"/word/settings.xml\" ContentType=\"{wordml}.settings+xml\"/><Override PartName=\"/word/footnotes.xml\" ContentType=\"{wordml}.footnotes+xml\"/><Override PartName=\"/word/footer1.xml\" ContentType=\"{wordml}.footer+xml\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>"
    );
    if has_comments {
        types.push_str(&format!(
            "<Override PartName=\"/word/comments.xml\" ContentType=\"{wordml}.comments+xml\"/>"
        ));
    }
    types.push_str("</Types>");

    let mut parts: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), types.into_bytes()),
        ("_rels/.rels".into(), package_rels.as_bytes().to_vec()),
        ("docProps/core.xml".into(), core_xml(settings).into_bytes()),
        ("word/document.xml".into(), document.into_bytes()),
        (
            "word/_rels/document.xml.rels".into(),
            document_rels.into_bytes(),
        ),
        (
            "word/styles.xml".into(),
            styles_xml(settings, &bcp47, settings.numbering_depth as usize).into_bytes(),
        ),
        ("word/numbering.xml".into(), numbering.into_bytes()),
        ("word/settings.xml".into(), settings_xml.into_bytes()),
        ("word/footnotes.xml".into(), footnotes.into_bytes()),
        ("word/footer1.xml".into(), footer_xml().into_bytes()),
    ];
    if has_comments {
        parts.push((
            "word/comments.xml".into(),
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:comments {NAMESPACES}>{}</w:comments>",
                writer.comments.concat()
            )
            .into_bytes(),
        ));
    }
    parts.extend(std::mem::take(&mut writer.media));

    let mut buffer = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buffer);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in &parts {
            zip.start_file(name.as_str(), options)
                .map_err(|error| format!("Word-Datei konnte nicht geschrieben werden: {error}"))?;
            zip.write_all(bytes)
                .map_err(|error| format!("Word-Datei konnte nicht geschrieben werden: {error}"))?;
        }
        zip.finish()
            .map_err(|error| format!("Word-Datei konnte nicht geschrieben werden: {error}"))?;
    }
    Ok(DocxExport {
        bytes: buffer.into_inner(),
        warnings: writer.warnings.into_list(),
    })
}

/// Bild aus einer data:-URL (eingebettete Bilder im Dokument).
pub fn image_from_data_url(src: &str) -> Option<(String, Vec<u8>)> {
    use base64::Engine;
    let (mime, data) = parse_data_url(src)?;
    let extension = match mime.as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpeg",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        _ => return None,
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .ok()?;
    Some((extension.to_string(), bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::docx::{import_docx, xml};
    use serde_json::json;

    fn png() -> LoadedImage {
        LoadedImage {
            bytes: vec![0x89, b'P', b'N', b'G', 1, 2, 3],
            extension: "png".into(),
            width_emu: 3_600_000,
            height_emu: 1_800_000,
        }
    }

    fn export(doc: &Value, settings: &DocumentSettings) -> DocxExport {
        let mut load = |_: &str, _: &str| Some(png());
        let mut render = |blocks: &[String]| blocks.iter().map(|_| None).collect::<Vec<_>>();
        export_docx(
            doc,
            &DocxSources {
                settings,
                custom_preamble: None,
                bibliography: Some("@article{knuth84, author={Knuth, Donald E.}, title={Literate Programming}, journal={The Computer Journal}, year={1984}}"),
                options: DocxExportOptions::default(),
            },
            &mut load,
            &mut render,
        )
        .expect("Export")
    }

    fn part(bytes: &[u8], name: &str) -> String {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("ZIP");
        let mut file = archive.by_name(name).expect("Teil vorhanden");
        let mut text = String::new();
        std::io::Read::read_to_string(&mut file, &mut text).expect("UTF-8");
        text
    }

    fn sample() -> Value {
        json!({ "type": "doc", "content": [
            { "type": "maketitle" },
            { "type": "heading", "attrs": { "level": 1, "label": "sec:einl" }, "content": [{ "type": "text", "text": "Einleitung" }] },
            { "type": "paragraph", "content": [
                { "type": "text", "text": "Fett", "marks": [{ "type": "bold" }] },
                { "type": "text", "text": " siehe " },
                { "type": "crossReference", "attrs": { "label": "fig:a", "kind": "ref" } },
                { "type": "text", "text": " und " },
                { "type": "citation", "attrs": { "keys": "knuth84" } },
                { "type": "footnote", "attrs": { "text": "Eine Fußnote & mehr" } },
                { "type": "inlineMath", "attrs": { "latex": "x^2" } },
                { "type": "text", "text": "neu", "marks": [{ "type": "trackedChange", "attrs": { "kind": "replacedNew", "author": "AB", "group": "g1" } }] },
                { "type": "text", "text": "alt", "marks": [{ "type": "trackedChange", "attrs": { "kind": "replacedOld", "author": "AB", "group": "g1" } }] },
                { "type": "text", "text": "Link", "marks": [{ "type": "link", "attrs": { "href": "https://example.com/?a=1&b=2" } }] },
                { "type": "text", "text": "böse", "marks": [{ "type": "link", "attrs": { "href": "javascript:alert(1)" } }] }
            ]},
            { "type": "rawLatexBlock", "attrs": { "rawLatex": "% Kommentar (Anna, 05.12.2026): Bitte prüfen\n%   zweite Zeile" } },
            { "type": "bulletList", "content": [
                { "type": "listItem", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "Punkt" }] },
                    { "type": "orderedList", "attrs": { "start": 3 }, "content": [
                        { "type": "listItem", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "Drei" }] }] }
                    ]}
                ]}
            ]},
            { "type": "image", "attrs": { "src": "", "latexPath": "Abbildungen/a.png", "caption": "Ein Bild", "label": "fig:a", "widthPercent": 50 } },
            { "type": "table", "attrs": { "caption": "Werte", "label": "tab:w", "tableStyle": "booktabs" }, "content": [
                { "type": "tableRow", "content": [
                    { "type": "tableHeader", "attrs": { "colspan": 2 }, "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "Kopf" }] }] }
                ]},
                { "type": "tableRow", "content": [
                    { "type": "tableCell", "attrs": { "rowspan": 2 }, "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "A" }] }] },
                    { "type": "tableCell", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "B" }] }] }
                ]},
                { "type": "tableRow", "content": [
                    { "type": "tableCell", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "C" }] }] }
                ]}
            ]},
            { "type": "mathBlock", "attrs": { "latex": "E=mc^2", "numbered": true, "label": "eq:e" } },
            { "type": "tikzBlock", "attrs": { "code": "\\draw (0,0) -- (1,1);" } },
            { "type": "directoryBlock", "attrs": { "kind": "contents" } }
        ]})
    }

    #[test]
    fn parts_are_well_formed_xml() {
        let settings = DocumentSettings::default();
        let result = export(&sample(), &settings);
        for name in [
            "[Content_Types].xml",
            "_rels/.rels",
            "word/document.xml",
            "word/_rels/document.xml.rels",
            "word/styles.xml",
            "word/numbering.xml",
            "word/settings.xml",
            "word/footnotes.xml",
            "word/comments.xml",
            "word/footer1.xml",
            "docProps/core.xml",
        ] {
            let text = part(&result.bytes, name);
            xml::parse(&text).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        let document = part(&result.bytes, "word/document.xml");
        assert!(!document.contains(MARK), "Platzhalter ersetzt");
        assert!(!document.contains("javascript"));
        assert!(document.contains("<w:del "), "Ersetzung: erst Löschung");
        assert!(document.find("<w:del ").unwrap_or(0) < document.find("<w:ins ").unwrap_or(0));
        assert!(document.contains("ADDIN VISUTEX_CITE cite knuth84"));
        assert!(document.contains("<w:vMerge w:val=\"restart\"/>"));
        assert!(document.contains("<w:gridSpan w:val=\"2\"/>"));
        // TikZ ohne Bild: Code-Absatz und Warnung
        assert!(document.contains("\\draw (0,0) -- (1,1);"));
        assert!(result
            .warnings
            .iter()
            .any(|warning| warning.contains("als Code")));
    }

    #[test]
    fn round_trip_keeps_structure() {
        let settings = DocumentSettings::default();
        let result = export(&sample(), &settings);
        let mut stored = Vec::new();
        let mut sink = |image: &crate::core::docx::DocxImage| {
            stored.push(image.extension.clone());
            Ok(format!("Abbildungen/{}.{}", image.stem, image.extension))
        };
        let imported = import_docx(&result.bytes, &mut sink).expect("Import");
        let text = serde_json::to_string(&imported.doc).expect("JSON");
        for expected in [
            "\"maketitle\"",
            "Einleitung",
            "\"crossReference\"",
            "\"citation\"",
            "knuth84",
            "Eine Fußnote & mehr",
            "\"inlineMath\"",
            "replacedNew",
            "replacedOld",
            "https://example.com/?a=1&b=2",
            "Bitte prüfen",
            "\"bulletList\"",
            "\"orderedList\"",
            "Ein Bild",
            "\"table\"",
            "\"mathBlock\"",
            "\"directoryBlock\"",
        ] {
            assert!(text.contains(expected), "{expected} fehlt in {text}");
        }
        assert_eq!(stored, vec!["png".to_string()]);
    }

    #[test]
    fn placeholders_are_filled_in_one_pass() {
        let body = format!("a{MARK}0{MARK}b{MARK}1{MARK}c{MARK}9{MARK}");
        let filled = fill_placeholders(&body, &["X".into(), "Y".into()]);
        assert_eq!(filled, format!("aXbYc{MARK}9{MARK}"));
        assert_eq!(fill_placeholders("ohne", &[]), "ohne");
    }
}
