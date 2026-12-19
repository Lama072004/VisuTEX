//! Import: WordprocessingML → Dokument-JSON.
//!
//! Regeln (Plan R2.2, Abschnitt 4.4): Überschriften nur über Formatvorlagen/Gliederungsebene (kein
//! Raten aus Schriftgröße), Listen über `w:numPr`, Tabellen mit verbundenen Zellen, Bilder über den
//! Rückruf des Aufrufers (externe Bilder werden nie geladen), Fußnoten als Klartext, Formeln über
//! `omml`, Felder (Verzeichnis, Querverweis, Hyperlink, Beschriftungsnummer), Kommentare als
//! `%`-Kommentarblöcke, Änderungen als `trackedChange`. Alles nicht Abbildbare landet gezählt in den
//! Warnungen.

use super::authors::Authors;
use super::numbering::{enumitem_label, Numbering};
use super::omml;
use super::package::{rel_target, Package, Relationship};
use super::styles::{read_rpr, RunProps, Semantic, Styles};
use super::xml::{self, Ns};
use super::{DocxImage, DocxImport, Warnings};
use crate::core::escape::{is_valid_key, slugify};
use crate::core::languages;
use crate::core::settings::AVAILABLE_FONTS;
use roxmltree::Node;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

/// Höchste Verschachtelung (Tabellen in Tabellen, Inhaltssteuerelemente …).
const MAX_DEPTH: usize = 24;
/// Textbreite in EMU, wenn das Dokument keine Seitenangaben hat (A4, 2,5-cm-Ränder).
const DEFAULT_TEXT_WIDTH_EMU: f64 = 5_760_720.0;
const EMU_PER_TWIP: f64 = 635.0;
/// Arbeitsbudget je Import: so viele Körper-/Inline-Elemente werden höchstens gelesen.
const MAX_WORK: usize = 5_000_000;
/// Höchstzahl der Blöcke, die an die Oberfläche gehen.
const MAX_BLOCKS: usize = 50_000;
/// Höchstzahl offener (verschachtelter) Felder.
const MAX_FIELDS: usize = 32;
/// Höchstzahl verschiedener Kommentare je Absatz.
const MAX_COMMENTS_PER_PARAGRAPH: usize = 256;

type ImageSink<'s> = &'s mut dyn FnMut(&DocxImage) -> Result<String, String>;

/// Word-Felder (Querverweise, Verzeichnisse, Hyperlinks, VisuTeX-Zitate).
mod fields;

/// Liest ein Word-Dokument. `store_image` legt ein Bild ab und liefert den relativen Projektpfad
/// (`Abbildungen/…`); ein Fehler dort wird zur Warnung, der Import läuft weiter.
pub fn import_docx(
    bytes: &[u8],
    store_image: &mut dyn FnMut(&DocxImage) -> Result<String, String>,
) -> Result<DocxImport, String> {
    import_docx_limited(bytes, store_image, ImportLimits::default())
}

/// Grenzen eines Imports (Tests setzen kleinere Werte).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ImportLimits {
    /// Arbeitsbudget: so viele Körper-/Inline-Elemente werden höchstens gelesen
    pub work: usize,
    /// Höchstzahl der Blöcke, die an die Oberfläche gehen
    pub blocks: usize,
}

impl Default for ImportLimits {
    fn default() -> Self {
        Self {
            work: MAX_WORK,
            blocks: MAX_BLOCKS,
        }
    }
}

pub(crate) fn import_docx_limited(
    bytes: &[u8],
    store_image: &mut dyn FnMut(&DocxImage) -> Result<String, String>,
    limits: ImportLimits,
) -> Result<DocxImport, String> {
    let package = Package::open(bytes)?;
    let main = package.main_document()?;
    let text = package
        .text(&main)?
        .ok_or_else(|| "Kein Word-Dokument: Hauptteil fehlt.".to_string())?;
    let document = xml::parse(&text)?;
    let root = document.root_element();
    if !xml::is(root, Ns::W, "document") {
        return Err("Kein Word-Dokument (WordprocessingML erwartet).".into());
    }
    let body = xml::child(root, Ns::W, "body")
        .ok_or_else(|| "Das Word-Dokument hat keinen Inhalt (w:body fehlt).".to_string())?;
    let rels = package.relationships(&main)?;
    let mut warnings = Warnings::default();

    let styles = match part_of(&package, &rels, "styles")? {
        Some(text) => Styles::parse(&text).unwrap_or_else(|error| {
            warnings.add(&format!("Formatvorlagen nicht lesbar: {error}"));
            Styles::default()
        }),
        None => Styles::default(),
    };
    let numbering = match part_of(&package, &rels, "numbering")? {
        Some(text) => Numbering::parse(&text).unwrap_or_else(|error| {
            warnings.add(&format!("Nummerierung nicht lesbar: {error}"));
            Numbering::default()
        }),
        None => Numbering::default(),
    };
    let footnotes = notes(&package, &rels, "footnotes", "footnote", &mut warnings)?;
    let endnotes = notes(&package, &rels, "endnotes", "endnote", &mut warnings)?;
    let comments = read_comments(&package, &rels, &mut warnings)?;

    // Vorlauf: Abschnitte, Felder (Querverweise, Verzeichnis)
    let sections = collect_sections(body);
    let mut instructions = String::new();
    let (mut field_begins, mut field_ends) = (0usize, 0usize);
    for node in body.descendants() {
        if xml::is(node, Ns::W, "fldChar") {
            match xml::wattr(node, "fldCharType") {
                Some("begin") => field_begins += 1,
                Some("end") => field_ends += 1,
                _ => {}
            }
        } else if xml::is(node, Ns::W, "instrText") {
            instructions.push_str(node.text().unwrap_or(""));
        } else if xml::is(node, Ns::W, "fldSimple") {
            instructions.push(' ');
            instructions.push_str(xml::wattr(node, "instr").unwrap_or(""));
            instructions.push(' ');
        }
    }
    let referenced_bookmarks = referenced_bookmarks(&instructions);
    let has_toc = instructions
        .split_whitespace()
        .any(|word| word.eq_ignore_ascii_case("TOC"))
        || body.descendants().any(|node| is_toc_sdt(node));

    // Kerneigenschaften vorab: der Autor dort entscheidet, ob eine Autorzeile unter dem Titel
    // in die Metadaten wandert (gleich) oder als Absatz bleibt (abweichend)
    let core_text = package.text("docProps/core.xml")?;
    let creator = core_text.as_deref().and_then(core_creator);

    let has_sections = !sections.is_empty();
    let first = sections.first().cloned().unwrap_or_default();
    let mut reader = Reader {
        package: &package,
        rels,
        styles,
        numbering,
        footnotes,
        endnotes,
        comments,
        warnings,
        store_image,
        image_cache: HashMap::new(),
        authors: Authors::default(),
        change_groups: 0,
        referenced_bookmarks,
        bookmark_labels: HashMap::new(),
        used_labels: HashSet::new(),
        text_width_emu: first.text_width_emu(),
        sections,
        section_index: 0,
        fields: Vec::new(),
        has_toc,
        depth: 0,
        title: None,
        list_counters: HashMap::new(),
        restarted: HashSet::new(),
        footnote_formatting_lost: false,
        work: 0,
        work_limit: limits.work,
        work_exhausted: false,
        field_overflow: 0,
        lenient_fields: field_begins != field_ends,
        creator,
        author_line: None,
    };
    if reader.lenient_fields {
        reader
            .warnings
            .add("Felder im Word-Dokument unvollständig – Feldergebnisse absatzweise übernommen");
    }
    let mut blocks = Vec::new();
    reader.body_blocks(body, &mut blocks);
    if !reader.fields.is_empty() {
        reader.warnings.add(
            "Feld ohne Ende im Word-Dokument – folgender Text möglicherweise nicht übernommen",
        );
    }
    let mut content = reader.finish_blocks(blocks);
    while content
        .last()
        .is_some_and(|node| node["type"] == "paragraph" && node.get("content").is_none())
    {
        content.pop();
    }
    reader.resolve_references(&mut content);
    if content.len() > limits.blocks {
        content.truncate(limits.blocks);
        reader.warnings.add(&format!(
            "Das Word-Dokument ist zu umfangreich – nur die ersten {} Absätze/Blöcke übernommen",
            limits.blocks
        ));
    }
    if content.is_empty() {
        content.push(json!({ "type": "paragraph" }));
    }

    let mut settings = reader.settings_patch(has_sections.then_some(&first));
    reader.core_properties(core_text.as_deref(), &mut settings);
    if reader.footnote_formatting_lost {
        reader
            .warnings
            .add("Formatierung und Formeln in Fußnoten als Klartext übernommen");
    }
    Ok(DocxImport {
        doc: json!({ "type": "doc", "content": content }),
        settings_patch: Value::Object(settings),
        warnings: reader.warnings.into_list(),
    })
}

fn part_of(package: &Package, rels: &[Relationship], kind: &str) -> Result<Option<String>, String> {
    match rels.iter().find(|rel| rel.kind == kind && !rel.external) {
        Some(rel) => package.text(&rel.target),
        None => Ok(None),
    }
}

// ------------------------------------------------------------------ Vorlauf

#[derive(Clone, Debug, PartialEq)]
struct Section {
    width_twips: f64,
    height_twips: f64,
    landscape: bool,
    /// top, right, bottom, left (Twips)
    margins: [f64; 4],
    columns: u8,
    /// nextPage | continuous | evenPage | oddPage | nextColumn
    start: String,
}

impl Default for Section {
    fn default() -> Self {
        Self {
            width_twips: 11906.0,
            height_twips: 16838.0,
            landscape: false,
            margins: [1417.0, 1417.0, 1134.0, 1417.0],
            columns: 1,
            start: "nextPage".into(),
        }
    }
}

impl Section {
    fn read(node: Node) -> Self {
        let mut section = Section::default();
        if let Some(size) = xml::child(node, Ns::W, "pgSz") {
            if let (Some(width), Some(height)) = (
                xml::int(xml::wattr(size, "w")),
                xml::int(xml::wattr(size, "h")),
            ) {
                if width > 1000 && height > 1000 && width < 100_000 && height < 100_000 {
                    section.width_twips = width as f64;
                    section.height_twips = height as f64;
                }
            }
            section.landscape = xml::wattr(size, "orient") == Some("landscape")
                || section.width_twips > section.height_twips;
        }
        if let Some(margins) = xml::child(node, Ns::W, "pgMar") {
            for (index, name) in ["top", "right", "bottom", "left"].iter().enumerate() {
                if let Some(value) = xml::int(xml::wattr(margins, name)) {
                    // `unsigned_abs`: `i64::MIN.abs()` liefe über
                    let value = value.unsigned_abs();
                    if value < 20_000 {
                        section.margins[index] = value as f64;
                    }
                }
            }
        }
        if let Some(columns) = xml::child(node, Ns::W, "cols") {
            section.columns = xml::int(xml::wattr(columns, "num"))
                .unwrap_or(1)
                .clamp(1, 4) as u8;
        }
        if let Some(start) = xml::child_val(node, "type") {
            section.start = start.to_string();
        }
        section
    }

    fn text_width_emu(&self) -> f64 {
        let width = self.width_twips - self.margins[1] - self.margins[3];
        if width > 500.0 {
            width * EMU_PER_TWIP
        } else {
            DEFAULT_TEXT_WIDTH_EMU
        }
    }
}

/// Abschnitte in Dokumentreihenfolge (Absatz-`sectPr` im Körper, dann das letzte `sectPr`).
fn collect_sections(body: Node) -> Vec<Section> {
    let mut result = Vec::new();
    for child in xml::elements(body) {
        if xml::is(child, Ns::W, "p") {
            if let Some(section) =
                xml::child(child, Ns::W, "pPr").and_then(|ppr| xml::child(ppr, Ns::W, "sectPr"))
            {
                result.push(Section::read(section));
            }
        } else if xml::is(child, Ns::W, "sectPr") {
            result.push(Section::read(child));
        }
    }
    result
}

fn referenced_bookmarks(instructions: &str) -> HashSet<String> {
    let words: Vec<&str> = instructions.split_whitespace().collect();
    let mut result = HashSet::new();
    for pair in words.windows(2) {
        if pair[0].eq_ignore_ascii_case("REF") || pair[0].eq_ignore_ascii_case("PAGEREF") {
            result.insert(pair[1].trim_matches('"').to_string());
        }
    }
    result
}

fn is_toc_sdt(node: Node) -> bool {
    xml::is(node, Ns::W, "sdt")
        && xml::child(node, Ns::W, "sdtPr")
            .and_then(|pr| xml::child(pr, Ns::W, "docPartObj"))
            .and_then(|obj| xml::child_val(obj, "docPartGallery"))
            .is_some_and(|gallery| gallery.contains("Table of Contents"))
}

/// Klartext eines Teilbaums (Fußnoten, Kommentare, Beschriftungen).
///
/// Ein Durchlauf über den Teilbaum: Text gehört zum nächstgelegenen umgebenden `w:p` (verschachtelte
/// Absätze, z. B. in Textfeldern, werden eigene Zeilen statt doppelt gezählt). Früher wurde je Absatz
/// der ganze Unterbaum durchsucht – quadratisch bei tief verschachtelten Absätzen.
fn plain_text(node: Node, warnings: &mut Warnings) -> (String, bool) {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut formatted = false;
    let mut stack: Vec<(Node, Option<usize>)> = vec![(node, None)];
    while let Some((current, paragraph)) = stack.pop() {
        let paragraph = if xml::is(current, Ns::W, "p") {
            paragraphs.push(String::new());
            Some(paragraphs.len() - 1)
        } else {
            paragraph
        };
        let text = paragraph.and_then(|index| paragraphs.get_mut(index));
        if xml::is(current, Ns::M, "oMath") {
            // Formel als Ganzes (innere m:t nicht noch einmal als Text)
            formatted = true;
            let latex = omml::to_latex(current, warnings);
            if let Some(text) = text {
                text.push_str(&latex);
            }
            continue;
        }
        if xml::is(current, Ns::W, "t") {
            if let Some(text) = text {
                text.push_str(current.text().unwrap_or(""));
            }
        } else if xml::is(current, Ns::W, "tab") || xml::is(current, Ns::W, "br") {
            if let Some(text) = text {
                text.push(' ');
            }
        } else if xml::is(current, Ns::W, "rPr")
            && (xml::on_off(current, "b") == Some(true) || xml::on_off(current, "i") == Some(true))
        {
            formatted = true;
        }
        let children: Vec<Node> = xml::elements(current).collect();
        for child in children.into_iter().rev() {
            stack.push((child, paragraph));
        }
    }
    (
        paragraphs
            .into_iter()
            .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        formatted,
    )
}

fn notes(
    package: &Package,
    rels: &[Relationship],
    kind: &str,
    element: &str,
    warnings: &mut Warnings,
) -> Result<HashMap<String, (String, bool)>, String> {
    let mut result = HashMap::new();
    let Some(text) = part_of(package, rels, kind)? else {
        return Ok(result);
    };
    let document = match xml::parse(&text) {
        Ok(document) => document,
        Err(error) => {
            warnings.add(&format!("Fuß-/Endnoten nicht lesbar: {error}"));
            return Ok(result);
        }
    };
    for note in xml::children(document.root_element(), Ns::W, element) {
        if matches!(
            xml::wattr(note, "type"),
            Some("separator" | "continuationSeparator" | "continuationNotice")
        ) {
            continue;
        }
        let Some(id) = xml::wattr(note, "id") else {
            continue;
        };
        let (text, formatted) = plain_text(note, warnings);
        result.insert(id.to_string(), (text.replace('\n', " "), formatted));
    }
    Ok(result)
}

#[derive(Clone, Debug)]
struct Comment {
    author: String,
    date: String,
    text: String,
}

fn read_comments(
    package: &Package,
    rels: &[Relationship],
    warnings: &mut Warnings,
) -> Result<HashMap<String, Comment>, String> {
    let mut result = HashMap::new();
    let Some(text) = part_of(package, rels, "comments")? else {
        return Ok(result);
    };
    let document = match xml::parse(&text) {
        Ok(document) => document,
        Err(error) => {
            warnings.add(&format!("Kommentare nicht lesbar: {error}"));
            return Ok(result);
        }
    };
    for comment in xml::children(document.root_element(), Ns::W, "comment") {
        let Some(id) = xml::wattr(comment, "id") else {
            continue;
        };
        let (text, _) = plain_text(comment, warnings);
        result.insert(
            id.to_string(),
            Comment {
                author: xml::wattr(comment, "author").unwrap_or("").to_string(),
                date: xml::wattr(comment, "date").unwrap_or("").to_string(),
                text,
            },
        );
    }
    Ok(result)
}

// ------------------------------------------------------------------ Lesen

#[derive(Clone, Debug, Default)]
struct Change {
    /// added | deleted
    kind: String,
    author: String,
    date: String,
}

#[derive(Clone, Debug, Default)]
struct RunContext {
    link: Option<String>,
    change: Option<Change>,
}

#[derive(Clone, Debug, PartialEq)]
enum FieldKind {
    /// Ergebnis normal übernehmen
    Plain,
    /// Ergebnis verwerfen (Verzeichnis, schon als Knoten erzeugt)
    Suppress,
    /// Querverweis auf ein Lesezeichen, Ergebnis = Rückfalltext
    Reference { bookmark: String, kind: String },
    /// Hyperlink-Feld
    Hyperlink(String),
    /// Beschriftungsnummer (`SEQ Abbildung`)
    Sequence(String),
}

#[derive(Clone, Debug)]
struct Field {
    instruction: String,
    separated: bool,
    kind: FieldKind,
    result: String,
}

/// Kennzeichen „bis hier Beschriftungsnummer“ im Absatzinhalt (wird beim Abschluss entfernt).
const SEQ_MARK: &str = "_seq";

#[derive(Debug)]
enum Segment {
    Inline(Vec<Value>),
    Block(Value),
}

#[derive(Debug, Default)]
struct Builder {
    segments: Vec<Segment>,
    bookmarks: Vec<String>,
    comments: Vec<String>,
    /// Beschriftungsart (`Abbildung`, `Table` …) aus einem SEQ-Feld
    sequence: Option<String>,
}

impl Builder {
    fn current(&mut self) -> &mut Vec<Value> {
        if !matches!(self.segments.last(), Some(Segment::Inline(_))) {
            self.segments.push(Segment::Inline(Vec::new()));
        }
        match self.segments.last_mut() {
            Some(Segment::Inline(nodes)) => nodes,
            _ => unreachable!("eben angelegt"),
        }
    }

    fn text(&mut self, text: &str, marks: Vec<Value>) {
        if text.is_empty() {
            return;
        }
        let nodes = self.current();
        if let Some(last) = nodes.last_mut() {
            let same_marks = last.get("marks").cloned().unwrap_or(Value::Null)
                == if marks.is_empty() {
                    Value::Null
                } else {
                    Value::Array(marks.clone())
                };
            if last["type"] == "text" && same_marks {
                // anhängen statt den bisherigen Text je Lauf neu zu kopieren (sonst quadratisch)
                if let Some(Value::String(existing)) = last.get_mut("text") {
                    existing.push_str(text);
                    return;
                }
            }
        }
        let mut node = json!({ "type": "text", "text": text });
        if !marks.is_empty() {
            node["marks"] = Value::Array(marks);
        }
        nodes.push(node);
    }

    fn node(&mut self, mut node: Value, marks: Vec<Value>) {
        if !marks.is_empty() {
            node["marks"] = Value::Array(marks);
        }
        self.current().push(node);
    }

    fn block(&mut self, node: Value) {
        self.segments.push(Segment::Block(node));
    }

    fn is_empty(&self) -> bool {
        self.segments.iter().all(|segment| match segment {
            Segment::Inline(nodes) => nodes.iter().all(|node| node["type"] == SEQ_MARK),
            Segment::Block(_) => false,
        })
    }
}

#[derive(Debug)]
enum Block {
    Node(Value),
    Paragraph(Value),
    ListItem {
        num_id: i64,
        ilvl: u8,
        paragraph: Value,
    },
    Caption {
        content: Vec<Value>,
        sequence: Option<String>,
        bookmarks: Vec<String>,
        alignment: Option<String>,
    },
    Quote(Value),
    Code(String),
    /// Überschrift mit Lesezeichen (Querverweise)
    Heading {
        node: Value,
        bookmarks: Vec<String>,
    },
}

struct Reader<'p, 'a, 's> {
    package: &'p Package<'a>,
    rels: Vec<Relationship>,
    styles: Styles,
    numbering: Numbering,
    footnotes: HashMap<String, (String, bool)>,
    endnotes: HashMap<String, (String, bool)>,
    comments: HashMap<String, Comment>,
    warnings: Warnings,
    store_image: ImageSink<'s>,
    image_cache: HashMap<String, Option<String>>,
    authors: Authors,
    change_groups: usize,
    referenced_bookmarks: HashSet<String>,
    bookmark_labels: HashMap<String, String>,
    used_labels: HashSet<String>,
    text_width_emu: f64,
    sections: Vec<Section>,
    section_index: usize,
    fields: Vec<Field>,
    has_toc: bool,
    depth: usize,
    title: Option<String>,
    /// (Listendefinition, Ebene) → letzter Zählerwert
    list_counters: HashMap<(i64, u8), i64>,
    /// (numId, Ebene) mit Neustart, die schon begonnen haben
    restarted: HashSet<(i64, u8)>,
    footnote_formatting_lost: bool,
    /// verbrauchtes Arbeitsbudget (`MAX_WORK`)
    work: usize,
    work_limit: usize,
    work_exhausted: bool,
    /// Felder jenseits von `MAX_FIELDS` (nur gezählt, damit Anfang/Ende zusammenpassen)
    field_overflow: usize,
    /// Anfang/Ende der Felder passen nicht zusammen: offene Felder enden mit dem Absatz
    lenient_fields: bool,
    /// Autor aus den Kerneigenschaften (`dc:creator`)
    creator: Option<String>,
    /// Autorzeile unter dem Titel (wird zu den Metadaten, wenn `creator` fehlt)
    author_line: Option<String>,
}

impl Reader<'_, '_, '_> {
    // -------------------------------------------------------------- Blöcke

    fn body_blocks(&mut self, container: Node, out: &mut Vec<Block>) {
        if self.depth >= MAX_DEPTH {
            self.warnings
                .add("Zu tief verschachtelter Inhalt nicht übernommen");
            return;
        }
        self.depth += 1;
        for child in xml::elements(container) {
            self.body_element(child, out, false);
        }
        self.depth -= 1;
    }

    /// Ein Element eines Körpers bzw. einer Tabellenzelle (`in_cell`: verschachtelte Tabelle als Text).
    fn body_element(&mut self, child: Node, out: &mut Vec<Block>, in_cell: bool) {
        if !self.spend_work() {
            return;
        }
        if xml::is(child, Ns::W, "p") {
            self.paragraph(child, out);
        } else if xml::is(child, Ns::W, "tbl") {
            if in_cell {
                self.warnings
                    .add("Verschachtelte Tabelle als Text übernommen");
                let (text, _) = plain_text(child, &mut self.warnings);
                for line in text.lines() {
                    out.push(Block::Paragraph(json!({
                        "type": "paragraph",
                        "content": [{ "type": "text", "text": line }]
                    })));
                }
            } else if let Some(table) = self.table(child) {
                out.push(Block::Node(table));
            }
        } else if is_toc_sdt(child) {
            out.push(Block::Node(
                json!({ "type": "directoryBlock", "attrs": { "kind": "contents" } }),
            ));
        } else if xml::is(child, Ns::W, "sdt") {
            if let Some(content) = xml::child(child, Ns::W, "sdtContent") {
                self.nested_blocks(content, out, in_cell);
            }
        } else if xml::is(child, Ns::W, "customXml")
            || xml::is(child, Ns::W, "ins")
            || xml::is(child, Ns::W, "moveTo")
            || xml::is(child, Ns::W, "smartTag")
        {
            self.nested_blocks(child, out, in_cell);
        } else if xml::is(child, Ns::Mc, "AlternateContent") {
            if let Some(choice) = xml::elements(child).next() {
                self.nested_blocks(choice, out, in_cell);
            }
        } else if xml::is(child, Ns::W, "del") || xml::is(child, Ns::W, "moveFrom") {
            self.warnings
                .add("Gelöschte Absätze/Tabellen (Änderungsverfolgung) nicht übernommen");
        } else if xml::is(child, Ns::W, "altChunk") {
            self.warnings.add(
                "Eingebettetes Fremddokument (altChunk) nicht übernommen – in Word öffnen und als normalen Text speichern",
            );
        } else if xml::is(child, Ns::M, "oMathPara") {
            let mut builder = Builder::default();
            self.math_para(child, &mut builder);
            for segment in builder.segments {
                if let Segment::Block(node) = segment {
                    out.push(Block::Node(node));
                }
            }
        }
    }

    /// Kinder eines Hüllelements (`sdt`, `customXml`, `ins` …) wie den umgebenden Körper lesen.
    fn nested_blocks(&mut self, container: Node, out: &mut Vec<Block>, in_cell: bool) {
        if self.depth >= MAX_DEPTH {
            self.warnings
                .add("Zu tief verschachtelter Inhalt nicht übernommen");
            return;
        }
        self.depth += 1;
        for child in xml::elements(container) {
            self.body_element(child, out, in_cell);
        }
        self.depth -= 1;
    }

    /// Arbeitsbudget je Import (gegen präparierte Dateien): zählt gelesene Elemente; ist es
    /// aufgebraucht, wird der Rest mit **einer** Warnung übersprungen.
    fn spend_work(&mut self) -> bool {
        self.work += 1;
        if self.work <= self.work_limit {
            return true;
        }
        if !self.work_exhausted {
            self.work_exhausted = true;
            self.warnings
                .add("Das Word-Dokument ist zu umfangreich – der Rest wurde nicht übernommen");
        }
        false
    }

    fn paragraph(&mut self, p: Node, out: &mut Vec<Block>) {
        let ppr = xml::child(p, Ns::W, "pPr");
        let style_id = ppr.and_then(|ppr| xml::child_val(ppr, "pStyle"));
        let semantic = self.styles.semantic(style_id);
        let suppressed_at_start = self.suppressing();
        if ppr.is_some_and(|ppr| xml::on_off(ppr, "pageBreakBefore") == Some(true)) {
            out.push(Block::Node(json!({ "type": "pageBreak" })));
        }
        let mut builder = Builder::default();
        self.inline_children(p, &RunContext::default(), &mut builder);
        let suppressed = suppressed_at_start || self.suppressing();
        if self.lenient_fields {
            // Anfang/Ende passen nicht zusammen: ein offenes Feld darf nicht allen Folgetext schlucken
            self.fields.clear();
            self.field_overflow = 0;
        }

        let attrs = self.paragraph_attrs(ppr, style_id);
        let numbering = self.paragraph_numbering(ppr, style_id);
        let comments = std::mem::take(&mut builder.comments);
        let bookmarks = std::mem::take(&mut builder.bookmarks);
        let sequence = builder.sequence.take();
        let empty = builder.is_empty();

        // Leerer Absatz, der nur einen Abschnitt beendet, ist kein Inhalt
        let section_only = empty
            && ppr
                .and_then(|ppr| xml::child(ppr, Ns::W, "sectPr"))
                .is_some();
        let skip = (suppressed && empty)
            || section_only
            || (semantic == Semantic::TocEntry && self.has_toc);
        if skip {
            // Verzeichniseinträge verwerfen, erzeugte Blöcke (z. B. das Verzeichnis selbst) behalten
            for segment in builder.segments {
                if let Segment::Block(node) = segment {
                    out.push(Block::Node(node));
                }
            }
        } else {
            match &semantic {
                Semantic::Caption if !empty => {
                    let mut content = Vec::new();
                    for segment in builder.segments {
                        match segment {
                            Segment::Inline(nodes) => content.extend(nodes),
                            Segment::Block(node) => out.push(Block::Node(node)),
                        }
                    }
                    out.push(Block::Caption {
                        content,
                        sequence,
                        bookmarks,
                        alignment: attrs
                            .get("textAlign")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    });
                }
                _ => self.emit_paragraph(builder, &semantic, attrs, numbering, bookmarks, out),
            }
        }

        for id in comments {
            if let Some(comment) = self.comments.get(&id) {
                out.push(Block::Node(comment_block(comment)));
            }
        }
        if ppr
            .and_then(|ppr| xml::child(ppr, Ns::W, "sectPr"))
            .is_some()
        {
            self.section_break(out);
        }
    }

    fn emit_paragraph(
        &mut self,
        builder: Builder,
        semantic: &Semantic,
        attrs: Map<String, Value>,
        numbering: Option<(i64, u8)>,
        bookmarks: Vec<String>,
        out: &mut Vec<Block>,
    ) {
        let only_inline = builder
            .segments
            .iter()
            .all(|segment| matches!(segment, Segment::Inline(_)));
        let mut segments = builder.segments;
        if segments.is_empty() {
            segments.push(Segment::Inline(Vec::new()));
        }
        for segment in segments {
            let nodes = match segment {
                Segment::Block(node) => {
                    out.push(Block::Node(node));
                    continue;
                }
                Segment::Inline(nodes) => strip_marks(nodes),
            };
            if nodes.is_empty() && !only_inline {
                continue;
            }
            let nodes = pair_replacements(nodes, &mut self.change_groups);
            // Nummerierte Gleichung (Formel, Tabulator, „(n)“ – so schreibt sie der Export)
            if let Some(latex) = numbered_equation(&nodes) {
                out.push(Block::Heading {
                    node: json!({ "type": "mathBlock", "attrs": { "latex": latex, "numbered": true } }),
                    bookmarks: bookmarks.clone(),
                });
                continue;
            }
            match semantic {
                Semantic::Heading(level) => {
                    if nodes.is_empty() {
                        continue;
                    }
                    let mut heading_attrs = Map::new();
                    heading_attrs.insert("level".into(), json!(level));
                    heading_attrs.insert("numbered".into(), json!(numbering.is_some()));
                    if let Some(align) = attrs.get("textAlign") {
                        heading_attrs.insert("textAlign".into(), align.clone());
                    }
                    out.push(Block::Heading {
                        node: json!({ "type": "heading", "attrs": heading_attrs, "content": nodes }),
                        bookmarks: bookmarks.clone(),
                    });
                }
                // Erster Titel → \maketitle (auch leer: so schreibt ihn der Export ohne Titel)
                Semantic::Title if !nodes.is_empty() || self.title.is_none() => {
                    let text = inline_plain(&nodes);
                    if self.title.is_none() {
                        self.title = Some(text);
                        out.push(Block::Node(json!({ "type": "maketitle" })));
                    } else {
                        out.push(Block::Paragraph(paragraph_node(
                            nodes,
                            centered(attrs.clone()),
                        )));
                    }
                }
                // Autorzeile unter dem Titel: steckt in den Metadaten (\maketitle) – nur verwerfen,
                // wenn sie dem Autor der Kerneigenschaften entspricht bzw. dorthin übernommen wird
                Semantic::Author if self.title.is_some() && self.author_in_metadata(&nodes) => {}
                Semantic::Subtitle | Semantic::Author if !nodes.is_empty() => {
                    out.push(Block::Paragraph(paragraph_node(
                        nodes,
                        centered(attrs.clone()),
                    )));
                }
                Semantic::Quote => out.push(Block::Quote(paragraph_node(nodes, attrs.clone()))),
                Semantic::Code => out.push(Block::Code(inline_code(&nodes))),
                _ => {
                    let paragraph = paragraph_node(nodes, attrs.clone());
                    match numbering {
                        Some((num_id, ilvl)) => out.push(Block::ListItem {
                            num_id,
                            ilvl,
                            paragraph,
                        }),
                        None => out.push(Block::Paragraph(paragraph)),
                    }
                }
            }
        }
    }

    /// Gehört die Autorzeile unter dem Titel in die Metadaten? Gleich dem Autor der
    /// Kerneigenschaften → ja; ohne solchen Autor wird die erste Zeile zum Autor; sonst bleibt
    /// sie als Absatz stehen (kein stiller Verlust).
    fn author_in_metadata(&mut self, nodes: &[Value]) -> bool {
        let text = inline_plain(nodes);
        if text.trim().is_empty() {
            return true;
        }
        match &self.creator {
            Some(creator) => same_text(creator, &text),
            None if self.author_line.is_none() => {
                self.author_line = Some(text.trim().to_string());
                true
            }
            None => false,
        }
    }

    fn section_break(&mut self, out: &mut Vec<Block>) {
        let current = self.sections.get(self.section_index).cloned();
        self.section_index += 1;
        let next = self.sections.get(self.section_index).cloned();
        let (Some(current), Some(next)) = (current, next) else {
            return;
        };
        if current.columns != next.columns || current.landscape != next.landscape {
            let orientation = if current.landscape == next.landscape {
                "keep"
            } else if next.landscape {
                "landscape"
            } else {
                "portrait"
            };
            out.push(Block::Node(json!({
                "type": "pageBreak",
                "attrs": { "breakType": "section", "columns": next.columns, "orientation": orientation }
            })));
        } else if next.start != "continuous" && next.start != "nextColumn" {
            out.push(Block::Node(json!({ "type": "pageBreak" })));
        }
        if current.width_twips != next.width_twips || current.height_twips != next.height_twips {
            if current.landscape == next.landscape {
                self.warnings
                    .add("Abschnitte mit anderem Papierformat nicht übernommen");
            }
        }
    }

    fn paragraph_attrs(&self, ppr: Option<Node>, style_id: Option<&str>) -> Map<String, Value> {
        let mut attrs = Map::new();
        let jc = ppr
            .and_then(|ppr| xml::child_val(ppr, "jc"))
            .map(str::to_string)
            .or_else(|| style_id.and_then(|id| self.styles.jc(id)));
        match jc.as_deref() {
            Some("center") => {
                attrs.insert("textAlign".into(), json!("center"));
            }
            Some("right" | "end") => {
                attrs.insert("textAlign".into(), json!("right"));
            }
            _ => {}
        }
        let Some(ppr) = ppr else {
            return attrs;
        };
        if let Some(spacing) = xml::child(ppr, Ns::W, "spacing") {
            let auto = matches!(xml::wattr(spacing, "lineRule"), None | Some("auto"));
            if let Some(line) = xml::int(xml::wattr(spacing, "line")).filter(|_| auto) {
                let ratio = (line as f64 / 240.0 * 4.0).round() / 4.0;
                if (1.25..=3.0).contains(&ratio) {
                    attrs.insert("lineHeight".into(), json!(format_ratio(ratio)));
                }
            }
        }
        if xml::child(ppr, Ns::W, "numPr").is_none() {
            if let Some(indent) = xml::child(ppr, Ns::W, "ind") {
                let left = xml::int(xml::wattr(indent, "left"))
                    .or_else(|| xml::int(xml::wattr(indent, "start")))
                    .unwrap_or(0);
                let steps = (left as f64 / 709.0).round() as i64;
                if (1..=10).contains(&steps) {
                    attrs.insert("indent".into(), json!(steps));
                }
            }
        }
        if xml::child(ppr, Ns::W, "pBdr").is_some_and(|borders| {
            xml::elements(borders)
                .any(|border| !matches!(xml::wattr(border, "val"), Some("nil" | "none")))
        }) {
            attrs.insert("border".into(), json!("single"));
        }
        if let Some(fill) = xml::child(ppr, Ns::W, "shd")
            .and_then(|shading| super::styles::hex_color(xml::wattr(shading, "fill")))
        {
            if fill != "#ffffff" {
                attrs.insert("paragraphShading".into(), json!(fill));
            }
        }
        attrs
    }

    /// Listenzugehörigkeit (direkt oder über die Vorlage); `numId` 0 hebt sie auf.
    fn paragraph_numbering(&self, ppr: Option<Node>, style_id: Option<&str>) -> Option<(i64, u8)> {
        let direct = ppr.and_then(|ppr| xml::child(ppr, Ns::W, "numPr"));
        let from_style = style_id.and_then(|id| self.styles.numbering(id));
        let num_id = direct
            .and_then(|num| xml::int(xml::child_val(num, "numId")))
            .or(from_style.map(|(id, _)| id))?;
        let ilvl = direct
            .and_then(|num| xml::int(xml::child_val(num, "ilvl")))
            .and_then(|level| u8::try_from(level).ok())
            .or(from_style.map(|(_, level)| level))
            .unwrap_or(0)
            .min(8);
        if num_id <= 0 {
            return None;
        }
        self.numbering.level(num_id, ilvl).map(|_| (num_id, ilvl))
    }

    // -------------------------------------------------------------- Inline

    fn suppressing(&self) -> bool {
        self.fields.iter().any(|field| {
            !field.separated
                || matches!(
                    field.kind,
                    FieldKind::Suppress | FieldKind::Reference { .. }
                )
        })
    }

    fn inline_children(&mut self, parent: Node, context: &RunContext, out: &mut Builder) {
        if self.depth >= MAX_DEPTH {
            return;
        }
        self.depth += 1;
        for child in xml::elements(parent) {
            self.inline(child, context, out);
        }
        self.depth -= 1;
    }

    fn inline(&mut self, node: Node, context: &RunContext, out: &mut Builder) {
        if !self.spend_work() {
            return;
        }
        if xml::is_ns(node, Ns::M) {
            match node.tag_name().name() {
                "oMath" => {
                    if !self.suppressing() {
                        let latex = omml::to_latex(node, &mut self.warnings);
                        if !latex.is_empty() {
                            out.node(
                                json!({ "type": "inlineMath", "attrs": { "latex": latex } }),
                                self.context_marks(context),
                            );
                        }
                    }
                }
                "oMathPara" => {
                    if !self.suppressing() {
                        self.math_para(node, out);
                    }
                }
                _ => {}
            }
            return;
        }
        if xml::is(node, Ns::Mc, "AlternateContent") {
            if let Some(choice) = xml::elements(node).next() {
                self.inline_children(choice, context, out);
            }
            return;
        }
        if !xml::is_ns(node, Ns::W) {
            return;
        }
        match node.tag_name().name() {
            "r" => self.run(node, context, out),
            "hyperlink" => {
                let mut inner = context.clone();
                if let Some(id) = super::package::rel_id(node, "id") {
                    match rel_target(&self.rels, id) {
                        Some(rel) if rel.external && safe_link(&rel.target) => {
                            let mut href = rel.target.clone();
                            if let Some(anchor) = xml::wattr(node, "anchor") {
                                href.push('#');
                                href.push_str(anchor);
                            }
                            inner.link = Some(href);
                        }
                        Some(_) => self
                            .warnings
                            .add("Link mit nicht unterstütztem Ziel als Text übernommen"),
                        None => {}
                    }
                }
                self.inline_children(node, &inner, out);
            }
            "ins" | "moveTo" | "del" | "moveFrom" => {
                let mut inner = context.clone();
                let kind = if matches!(node.tag_name().name(), "ins" | "moveTo") {
                    "added"
                } else {
                    "deleted"
                };
                inner.change = Some(Change {
                    kind: kind.into(),
                    author: xml::wattr(node, "author").unwrap_or("").to_string(),
                    date: xml::wattr(node, "date").unwrap_or("").to_string(),
                });
                self.inline_children(node, &inner, out);
            }
            "smartTag" | "customXml" | "dir" | "bdo" => self.inline_children(node, context, out),
            "sdt" => {
                if let Some(content) = xml::child(node, Ns::W, "sdtContent") {
                    self.inline_children(content, context, out);
                }
            }
            "fldSimple" => {
                let instruction = xml::wattr(node, "instr").unwrap_or("").to_string();
                self.field_begin();
                if self.field_overflow == 0 {
                    if let Some(field) = self.fields.last_mut() {
                        field.instruction = instruction;
                    }
                }
                self.field_separate(context, out);
                self.inline_children(node, context, out);
                self.field_end(context, out);
            }
            "bookmarkStart" => {
                if let Some(name) = xml::wattr(node, "name") {
                    out.bookmarks.push(name.to_string());
                }
            }
            "commentRangeStart" => {
                if let Some(id) = xml::wattr(node, "id") {
                    if out.comments.len() >= MAX_COMMENTS_PER_PARAGRAPH {
                        self.warnings
                            .add("Sehr viele Kommentare in einem Absatz – nicht alle übernommen");
                    } else if !out.comments.iter().any(|existing| existing == id) {
                        out.comments.push(id.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    fn math_para(&mut self, node: Node, out: &mut Builder) {
        for math in xml::children(node, Ns::M, "oMath") {
            let latex = omml::to_latex(math, &mut self.warnings);
            if !latex.is_empty() {
                out.block(json!({
                    "type": "mathBlock",
                    "attrs": { "latex": latex, "numbered": false }
                }));
            }
        }
    }

    fn context_marks(&mut self, context: &RunContext) -> Vec<Value> {
        let mut marks = Vec::new();
        if let Some(change) = &context.change {
            let author = self.author_id(&change.author);
            let mut attrs = json!({ "kind": change.kind, "author": author, "comment": "", "group": "", "options": "" });
            if !change.date.is_empty() {
                attrs["date"] = json!(change.date);
            }
            marks.push(json!({ "type": "trackedChange", "attrs": attrs }));
        }
        let link = context.link.clone().or_else(|| {
            self.fields
                .iter()
                .rev()
                .find_map(|field| match &field.kind {
                    FieldKind::Hyperlink(href) if field.separated => Some(href.clone()),
                    _ => None,
                })
        });
        if let Some(href) = link {
            marks.push(json!({ "type": "link", "attrs": { "href": href } }));
        }
        marks
    }

    fn run_marks(&self, props: &RunProps, linked: bool) -> Vec<Value> {
        let mut marks = Vec::new();
        if props.bold == Some(true) {
            marks.push(json!({ "type": "bold" }));
        }
        if props.italic == Some(true) {
            marks.push(json!({ "type": "italic" }));
        }
        if props.underline == Some(true) && !linked {
            marks.push(json!({ "type": "underline" }));
        }
        if props.strike == Some(true) {
            marks.push(json!({ "type": "strike" }));
        }
        match props.vert.as_deref() {
            Some("superscript") => marks.push(json!({ "type": "superscript" })),
            Some("subscript") => marks.push(json!({ "type": "subscript" })),
            _ => {}
        }
        if props.code == Some(true) {
            marks.push(json!({ "type": "code" }));
        }
        let mut style = Map::new();
        if let Some(color) = props
            .color
            .as_deref()
            .filter(|color| *color != "#000000" && !linked)
        {
            style.insert("color".into(), json!(color));
            style.insert("userSetColor".into(), json!(true));
        }
        if let Some(background) = &props.background {
            style.insert("backgroundColor".into(), json!(background));
        }
        if let Some(size) = props.size_half {
            if Some(size) != self.styles.default_size_half && (8..=400).contains(&size) {
                style.insert(
                    "fontSize".into(),
                    json!(format!("{}pt", format_ratio(size as f64 / 2.0))),
                );
            }
        }
        if let Some(font) = props.font.as_deref() {
            let usable = !font.is_empty()
                && Some(font) != self.styles.default_font.as_deref()
                && font
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-'));
            if usable && props.code != Some(true) {
                style.insert("fontFamily".into(), json!(font));
            }
        }
        if !style.is_empty() {
            marks.push(json!({ "type": "textStyle", "attrs": style }));
        }
        marks
    }

    fn run(&mut self, r: Node, context: &RunContext, out: &mut Builder) {
        let rpr = xml::child(r, Ns::W, "rPr");
        let mut props = rpr
            .and_then(|rpr| xml::child_val(rpr, "rStyle"))
            .map(|id| self.styles.run_props(id))
            .unwrap_or_default();
        if let Some(rpr) = rpr {
            props.overlay(&read_rpr(rpr));
        }
        let hidden = props.hidden == Some(true);
        for child in xml::elements(r) {
            if xml::is(child, Ns::Mc, "AlternateContent") {
                if let Some(choice) = xml::elements(child).next() {
                    for inner in xml::elements(choice) {
                        self.run_child(inner, &props, hidden, context, out);
                    }
                }
                continue;
            }
            self.run_child(child, &props, hidden, context, out);
        }
    }

    fn push_text(&mut self, text: &str, props: &RunProps, context: &RunContext, out: &mut Builder) {
        if text.is_empty() {
            return;
        }
        if let Some(field) = self.fields.last_mut() {
            if !field.separated {
                return;
            }
            if matches!(field.kind, FieldKind::Reference { .. }) {
                field.result.push_str(text);
                return;
            }
        }
        if self.suppressing() {
            return;
        }
        let mut marks = self.context_marks(context);
        let linked = marks.iter().any(|mark| mark["type"] == "link");
        marks.extend(self.run_marks(props, linked));
        out.text(text, marks);
    }

    fn run_child(
        &mut self,
        child: Node,
        props: &RunProps,
        hidden: bool,
        context: &RunContext,
        out: &mut Builder,
    ) {
        if !xml::is_ns(child, Ns::W) {
            return;
        }
        match child.tag_name().name() {
            "t" | "delText" => {
                let text = child.text().unwrap_or("");
                if !hidden {
                    self.push_text(text, props, context, out);
                } else if !text.trim().is_empty() {
                    self.warnings
                        .add("Ausgeblendeter Text (Word: „Ausgeblendet“) nicht übernommen");
                }
            }
            "ruby" => {
                // Grundtext übernehmen, die Aussprachehilfe darüber (w:rt) geht verloren
                if let Some(base) = xml::child(child, Ns::W, "rubyBase") {
                    self.inline_children(base, context, out);
                }
                if xml::child(child, Ns::W, "rt").is_some() {
                    self.warnings
                        .add("Aussprachehilfe (Ruby-Text) nicht übernommen, nur der Grundtext");
                }
            }
            "tab" | "ptab" => self.push_text(" ", props, context, out),
            "noBreakHyphen" => self.push_text("-", props, context, out),
            "br" | "cr" => {
                if self.suppressing() {
                    return;
                }
                match xml::wattr(child, "type") {
                    Some("page") => out.block(json!({ "type": "pageBreak" })),
                    Some("column") => {}
                    _ => {
                        let marks = self.context_marks(context);
                        out.node(json!({ "type": "hardBreak" }), marks);
                    }
                }
            }
            "fldChar" => match xml::wattr(child, "fldCharType") {
                Some("begin") => self.field_begin(),
                Some("separate") => self.field_separate(context, out),
                Some("end") => self.field_end(context, out),
                _ => {}
            },
            "instrText" | "delInstrText" => {
                if let Some(field) = self.fields.last_mut() {
                    if !field.separated && field.instruction.len() < 100_000 {
                        field.instruction.push_str(child.text().unwrap_or(""));
                    }
                }
            }
            "footnoteReference" | "endnoteReference" => {
                if self.suppressing() {
                    return;
                }
                let id = xml::wattr(child, "id").unwrap_or("");
                let footnote = child.tag_name().name() == "footnoteReference";
                let note = if footnote {
                    self.footnotes.get(id).cloned()
                } else {
                    self.warnings.add("Endnoten als Fußnoten übernommen");
                    self.endnotes.get(id).cloned()
                };
                if let Some((text, formatted)) = note {
                    if formatted {
                        self.footnote_formatting_lost = true;
                    }
                    let marks = self.context_marks(context);
                    out.node(
                        json!({ "type": "footnote", "attrs": { "text": text } }),
                        marks,
                    );
                }
            }
            "drawing" => {
                if self.suppressing() {
                    return;
                }
                if let Some(node) = self.drawing(child) {
                    out.block(node);
                }
            }
            "pict" | "object" => {
                if self.suppressing() {
                    return;
                }
                let ole_equation = child.descendants().any(|node| {
                    node.attributes()
                        .any(|attribute| attribute.value().starts_with("Equation."))
                });
                if ole_equation {
                    self.warnings
                        .add("Formel im alten Formel-Editor-Format nicht übernommen");
                } else {
                    self.warnings
                        .add("Eingebettetes Objekt oder VML-Grafik nicht übernommen");
                }
            }
            "sym" => self
                .warnings
                .add("Sonderzeichen aus Symbolschrift nicht übernommen"),
            _ => {}
        }
    }

    // -------------------------------------------------------------- Bilder

    fn drawing(&mut self, drawing: Node) -> Option<Value> {
        let frame = xml::elements(drawing).find(|node| xml::is_ns(*node, Ns::Wp))?;
        let extent_cx = xml::child(frame, Ns::Wp, "extent")
            .and_then(|extent| xml::int(extent.attribute("cx")))
            .unwrap_or(0) as f64;
        let doc_pr = xml::child(frame, Ns::Wp, "docPr");
        let alt = doc_pr
            .and_then(|pr| pr.attribute("descr").or_else(|| pr.attribute("title")))
            .unwrap_or("")
            .to_string();
        let graphic_data = frame
            .descendants()
            .find(|node| xml::is(*node, Ns::A, "graphicData"))?;
        let uri = graphic_data.attribute("uri").unwrap_or("");
        if uri.contains("chart") {
            self.warnings.add(
                "Diagramm nicht übernommen (Daten bitte über Einfügen → Diagramm neu anlegen)",
            );
            return Some(placeholder("Diagramm"));
        }
        if uri.contains("diagram") {
            self.warnings.add("SmartArt-Grafik nicht übernommen");
            return Some(placeholder("SmartArt"));
        }
        let Some(blip) = graphic_data
            .descendants()
            .find(|node| xml::is(*node, Ns::A, "blip"))
        else {
            self.warnings.add("Form oder Textfeld nicht übernommen");
            return None;
        };
        if let Some(id) = super::package::rel_id(blip, "embed") {
            let rel = rel_target(&self.rels, id)?.clone();
            if rel.external {
                self.warnings
                    .add("Externes Bild nicht geladen (nur eingebettete Bilder werden übernommen)");
                return Some(placeholder(&alt));
            }
            let Some(latex_path) = self.store(&rel.target) else {
                return Some(placeholder(&alt));
            };
            let percent = if extent_cx > 0.0 {
                (extent_cx / self.text_width_emu * 100.0)
                    .round()
                    .clamp(5.0, 100.0) as i64
            } else {
                80
            };
            return Some(json!({
                "type": "image",
                "attrs": {
                    "src": Value::Null,
                    "alt": alt,
                    "title": "",
                    "latexPath": latex_path,
                    "caption": "",
                    "label": "",
                    "widthPercent": percent,
                }
            }));
        }
        if super::package::rel_id(blip, "link").is_some() {
            self.warnings
                .add("Externes Bild nicht geladen (nur eingebettete Bilder werden übernommen)");
            return Some(placeholder(&alt));
        }
        None
    }

    fn store(&mut self, target: &str) -> Option<String> {
        if let Some(cached) = self.image_cache.get(target) {
            return cached.clone();
        }
        let file = target.rsplit('/').next().unwrap_or("bild");
        let (stem, extension) = match file.rsplit_once('.') {
            Some((stem, extension)) => (stem.to_string(), extension.to_ascii_lowercase()),
            None => (file.to_string(), String::new()),
        };
        let result = if !matches!(
            extension.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "svg"
        ) {
            self.warnings.add(&format!(
                "Bildformat „{}“ nicht unterstützt (bitte als PNG/JPG neu einfügen)",
                extension.to_uppercase()
            ));
            None
        } else {
            match self.package.bytes(target) {
                Ok(Some(bytes)) => match (self.store_image)(&DocxImage {
                    stem,
                    extension,
                    bytes,
                }) {
                    Ok(path) => Some(path),
                    Err(error) => {
                        self.warnings
                            .add(&format!("Bild nicht übernommen: {error}"));
                        None
                    }
                },
                Ok(None) => {
                    self.warnings.add("Bilddatei fehlt im Word-Dokument");
                    None
                }
                Err(error) => {
                    self.warnings.add(&error);
                    None
                }
            }
        };
        self.image_cache.insert(target.to_string(), result.clone());
        result
    }

    // -------------------------------------------------------------- Tabellen

    fn table(&mut self, tbl: Node) -> Option<Value> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let tbl_pr = xml::child(tbl, Ns::W, "tblPr");
        let style_id = tbl_pr.and_then(|pr| xml::child_val(pr, "tblStyle"));
        let inner = tbl_pr
            .and_then(super::styles::inner_borders)
            .or_else(|| self.styles.table_inner_borders(style_id));

        struct Cell {
            start: usize,
            /// None = keine, Some(true) = Beginn, Some(false) = Fortsetzung
            vmerge: Option<bool>,
            node: Value,
        }
        let mut rows: Vec<(bool, Vec<Cell>)> = Vec::new();
        let mut header_rows = true;
        for tr in table_rows(tbl) {
            let tr_pr = xml::child(tr, Ns::W, "trPr");
            let header =
                header_rows && tr_pr.is_some_and(|pr| xml::on_off(pr, "tblHeader") == Some(true));
            if !header {
                header_rows = false;
            }
            let mut column = tr_pr
                .and_then(|pr| xml::int(xml::child_val(pr, "gridBefore")))
                .unwrap_or(0)
                .clamp(0, 63) as usize;
            let mut cells = Vec::new();
            let cell_nodes: Vec<Node> = tr
                .children()
                .flat_map(|child| {
                    if xml::is(child, Ns::W, "sdt") {
                        xml::child(child, Ns::W, "sdtContent")
                            .map(|content| content.children().collect::<Vec<_>>())
                            .unwrap_or_default()
                    } else if xml::is(child, Ns::W, "customXml") {
                        child.children().collect::<Vec<_>>()
                    } else {
                        vec![child]
                    }
                })
                .filter(|child| xml::is(*child, Ns::W, "tc"))
                .collect();
            for tc in cell_nodes {
                let tc_pr = xml::child(tc, Ns::W, "tcPr");
                let span = tc_pr
                    .and_then(|pr| xml::int(xml::child_val(pr, "gridSpan")))
                    .unwrap_or(1)
                    .clamp(1, 63) as usize;
                let vmerge = tc_pr
                    .and_then(|pr| xml::child(pr, Ns::W, "vMerge"))
                    .map(|merge| xml::wattr(merge, "val") == Some("restart"));
                let mut blocks = Vec::new();
                for child in xml::elements(tc) {
                    // einzelne Elemente wie einen Körper lesen (auch `w:ins`, `mc:AlternateContent` …)
                    self.body_element(child, &mut blocks, true);
                }
                let mut content = self.finish_blocks(blocks);
                content.retain(|node| node["type"] != "directoryBlock");
                if content.is_empty() {
                    content.push(json!({ "type": "paragraph" }));
                }
                let align = content
                    .first()
                    .and_then(|first| first.pointer("/attrs/textAlign"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let mut attrs = json!({ "colspan": span, "rowspan": 1, "colwidth": Value::Null });
                if let Some(align) = align {
                    attrs["align"] = json!(align);
                }
                cells.push(Cell {
                    start: column,
                    vmerge,
                    node: json!({
                        "type": if header { "tableHeader" } else { "tableCell" },
                        "attrs": attrs,
                        "content": content,
                    }),
                });
                column += span;
            }
            rows.push((header, cells));
        }
        self.depth -= 1;
        if rows.is_empty() {
            return None;
        }
        // Senkrecht verbundene Zellen: Fortsetzungen entfernen, Zeilenspanne am Beginn erhöhen
        let mut origin: HashMap<usize, (usize, usize)> = HashMap::new();
        let mut remove: Vec<(usize, usize)> = Vec::new();
        for row_index in 0..rows.len() {
            for cell_index in 0..rows[row_index].1.len() {
                let (start, vmerge) = {
                    let cell = &rows[row_index].1[cell_index];
                    (cell.start, cell.vmerge)
                };
                match vmerge {
                    Some(false) => {
                        if let Some((origin_row, origin_cell)) = origin.get(&start).copied() {
                            let target = &mut rows[origin_row].1[origin_cell].node;
                            let span = target["attrs"]["rowspan"].as_i64().unwrap_or(1) + 1;
                            target["attrs"]["rowspan"] = json!(span);
                            // Inhalt der Fortsetzung anhängen, wenn sie Text hat
                            let continuation =
                                rows[row_index].1[cell_index].node["content"].clone();
                            if continuation.as_array().is_some_and(|items| {
                                items.iter().any(|item| item.get("content").is_some())
                            }) {
                                if let (Some(target_content), Some(items)) = (
                                    rows[origin_row].1[origin_cell].node["content"].as_array_mut(),
                                    continuation.as_array(),
                                ) {
                                    target_content.extend(items.iter().cloned());
                                }
                            }
                            remove.push((row_index, cell_index));
                        } else {
                            origin.insert(start, (row_index, cell_index));
                        }
                    }
                    _ => {
                        origin.insert(start, (row_index, cell_index));
                    }
                }
            }
        }
        for (row_index, cell_index) in remove.into_iter().rev() {
            rows[row_index].1.remove(cell_index);
        }
        let content: Vec<Value> = rows
            .into_iter()
            .filter(|(_, cells)| !cells.is_empty())
            .map(|(_, cells)| {
                json!({
                    "type": "tableRow",
                    "content": cells.into_iter().map(|cell| cell.node).collect::<Vec<_>>()
                })
            })
            .collect();
        if content.is_empty() {
            return None;
        }
        let mut attrs = json!({ "caption": "", "label": "" });
        if inner != Some(true) {
            // ganz ohne Linien → schlicht, sonst nur Außenlinien → booktabs
            let outer = tbl_pr.and_then(super::styles::outer_borders);
            attrs["tableStyle"] = json!(if outer == Some(false) {
                "plain"
            } else {
                "booktabs"
            });
        }
        Some(json!({ "type": "table", "attrs": attrs, "content": content }))
    }

    // -------------------------------------------------------------- Abschluss

    /// Listen bilden, Beschriftungen zuordnen, Zitat-/Code-Absätze zusammenfassen.
    fn finish_blocks(&mut self, blocks: Vec<Block>) -> Vec<Value> {
        let mut out: Vec<Value> = Vec::new();
        let mut pending_caption: Option<(Vec<Value>, Option<String>, Vec<String>)> = None;
        let mut list_group: Vec<(i64, u8, Value)> = Vec::new();
        let mut blocks = blocks.into_iter().peekable();
        while let Some(block) = blocks.next() {
            if !matches!(block, Block::ListItem { .. }) && !list_group.is_empty() {
                let lists = self.build_lists(std::mem::take(&mut list_group));
                out.extend(lists);
            }
            match block {
                Block::ListItem {
                    num_id,
                    ilvl,
                    paragraph,
                } => list_group.push((num_id, ilvl, paragraph)),
                Block::Paragraph(node) => out.push(node),
                Block::Heading {
                    mut node,
                    bookmarks,
                } => {
                    let label = if node["type"] == "mathBlock" {
                        self.label_for(&bookmarks, "eq", "gleichung")
                    } else {
                        self.label_for(&bookmarks, "sec", &inline_plain_value(&node))
                    };
                    if let Some(label) = label {
                        node["attrs"]["label"] = json!(label);
                    }
                    out.push(node);
                }
                Block::Node(mut node) => {
                    if let Some((content, sequence, bookmarks)) = pending_caption.take() {
                        if caption_fits(&node, sequence.as_deref()) {
                            self.attach_caption(&mut node, &content, &bookmarks);
                        } else {
                            out.push(paragraph_node(caption_inline(content, false), Map::new()));
                        }
                    }
                    out.push(node);
                }
                Block::Caption {
                    content,
                    sequence,
                    bookmarks,
                    alignment,
                } => {
                    let previous_fits = out.last().is_some_and(|last| {
                        caption_fits(last, sequence.as_deref())
                            && last.pointer("/attrs/caption").and_then(Value::as_str) == Some("")
                    });
                    let next_fits = matches!(blocks.peek(), Some(Block::Node(next)) if caption_fits(next, sequence.as_deref()));
                    let prefer_next = next_fits
                        && sequence
                            .as_deref()
                            .is_some_and(|name| caption_kind(name) == Some("table"));
                    if previous_fits && !prefer_next {
                        if let Some(last) = out.last_mut() {
                            let mut node = std::mem::take(last);
                            self.attach_caption(&mut node, &content, &bookmarks);
                            *last = node;
                        }
                    } else if next_fits {
                        pending_caption = Some((content, sequence, bookmarks));
                    } else {
                        let mut attrs = Map::new();
                        if let Some(alignment) = alignment {
                            attrs.insert("textAlign".into(), json!(alignment));
                        }
                        let inline = caption_inline(content, false);
                        if !inline.is_empty() {
                            out.push(paragraph_node(inline, attrs));
                        }
                    }
                }
                Block::Quote(paragraph) => {
                    let mut quote = vec![paragraph];
                    while let Some(Block::Quote(_)) = blocks.peek() {
                        if let Some(Block::Quote(next)) = blocks.next() {
                            quote.push(next);
                        }
                    }
                    out.push(json!({ "type": "blockquote", "content": quote }));
                }
                Block::Code(line) => {
                    let mut lines = vec![line];
                    while let Some(Block::Code(_)) = blocks.peek() {
                        if let Some(Block::Code(next)) = blocks.next() {
                            lines.push(next);
                        }
                    }
                    let text = lines.join("\n");
                    let mut node =
                        json!({ "type": "codeBlock", "attrs": { "language": Value::Null } });
                    if !text.is_empty() {
                        node["content"] = json!([{ "type": "text", "text": text }]);
                    }
                    out.push(node);
                }
            }
        }
        if !list_group.is_empty() {
            let lists = self.build_lists(list_group);
            out.extend(lists);
        }
        if let Some((content, _, _)) = pending_caption {
            out.push(paragraph_node(caption_inline(content, false), Map::new()));
        }
        out
    }

    fn attach_caption(&mut self, node: &mut Value, content: &[Value], bookmarks: &[String]) {
        let inline = caption_inline(content.to_vec(), true);
        let text = inline_plain(&inline);
        let prefix = if node["type"] == "table" {
            "tab"
        } else {
            "fig"
        };
        if let Some(label) = self.label_for(bookmarks, prefix, &text) {
            node["attrs"]["label"] = json!(label);
        }
        node["attrs"]["caption"] = json!(text);
    }

    /// Label für ein Ziel mit Lesezeichen, wenn ein Querverweis darauf zeigt.
    fn label_for(&mut self, bookmarks: &[String], prefix: &str, text: &str) -> Option<String> {
        let referenced: Vec<&String> = bookmarks
            .iter()
            .filter(|name| self.referenced_bookmarks.contains(*name))
            .collect();
        if referenced.is_empty() {
            return None;
        }
        let base = format!("{prefix}:{}", slugify(text, "ziel"));
        let mut label = base.clone();
        let mut counter = 2;
        while self.used_labels.contains(&label) || !is_valid_key(&label) {
            label = format!("{base}-{counter}");
            counter += 1;
            if counter > 10_000 {
                return None;
            }
        }
        self.used_labels.insert(label.clone());
        for name in referenced {
            self.bookmark_labels.insert(name.clone(), label.clone());
        }
        Some(label)
    }

    fn build_lists(&mut self, items: Vec<(i64, u8, Value)>) -> Vec<Value> {
        struct Open {
            level: u8,
            ordered: bool,
            abstract_id: Option<i64>,
            num_id: i64,
            node: Value,
        }
        fn close(stack: &mut Vec<Open>, out: &mut Vec<Value>) {
            if let Some(open) = stack.pop() {
                match stack.last_mut() {
                    Some(parent) => {
                        let items = parent.node["content"].as_array_mut();
                        match items.and_then(|items| items.last_mut()) {
                            Some(item) => {
                                if let Some(content) = item["content"].as_array_mut() {
                                    content.push(open.node);
                                }
                            }
                            None => out.push(open.node),
                        }
                    }
                    None => out.push(open.node),
                }
            }
        }
        let mut out = Vec::new();
        let mut stack: Vec<Open> = Vec::new();
        for (num_id, ilvl, paragraph) in items {
            let Some(level) = self.numbering.level(num_id, ilvl) else {
                continue;
            };
            let abstract_id = self.numbering.abstract_of(num_id);
            // Zähler je Listendefinition: Word zählt über Unterbrechungen und andere `numId` derselben
            // Definition weiter, außer die `numId` setzt neu an (`w:startOverride`).
            let counter = abstract_id.unwrap_or(-num_id);
            let key = (counter, ilvl);
            let restart =
                self.numbering.restarts(num_id, ilvl) && self.restarted.insert((num_id, ilvl));
            let value = match self.list_counters.get(&key) {
                Some(previous) if !restart => previous + 1,
                _ => level.start,
            };
            self.list_counters.insert(key, value);
            self.list_counters
                .retain(|(other, other_level), _| *other != counter || *other_level <= ilvl);

            while stack.last().is_some_and(|open| open.level > ilvl) {
                close(&mut stack, &mut out);
            }
            if stack.last().is_some_and(|open| {
                open.level == ilvl
                    && (open.ordered != level.ordered()
                        || open.abstract_id != abstract_id
                        || (restart && open.num_id != num_id))
            }) {
                close(&mut stack, &mut out);
            }
            if stack.last().is_none_or(|open| open.level < ilvl) {
                let depth = stack.iter().filter(|open| open.ordered).count();
                let node = if level.ordered() {
                    let mut attrs = Map::new();
                    if value != 1 {
                        attrs.insert("start".into(), json!(value));
                    }
                    if let Some(label) = enumitem_label(&level, ilvl, depth) {
                        attrs.insert("listOptions".into(), json!(label));
                    }
                    let mut node = json!({ "type": "orderedList", "content": [] });
                    if !attrs.is_empty() {
                        node["attrs"] = Value::Object(attrs);
                    }
                    node
                } else {
                    json!({ "type": "bulletList", "content": [] })
                };
                stack.push(Open {
                    level: ilvl,
                    ordered: level.ordered(),
                    abstract_id,
                    num_id,
                    node,
                });
            }
            if let Some(top) = stack.last_mut() {
                if let Some(content) = top.node["content"].as_array_mut() {
                    content.push(json!({ "type": "listItem", "content": [paragraph] }));
                }
            }
        }
        while !stack.is_empty() {
            close(&mut stack, &mut out);
        }
        out
    }

    /// Querverweise auf Lesezeichen auflösen; ohne Ziel bleibt der Text aus Word stehen.
    fn resolve_references(&mut self, content: &mut Vec<Value>) {
        let mut unresolved = 0usize;
        resolve_in(content, &self.bookmark_labels, &mut unresolved);
        if unresolved > 0 {
            for _ in 0..unresolved {
                self.warnings
                    .add("Querverweis ohne erkennbares Ziel als Text übernommen");
            }
        }
    }

    // -------------------------------------------------------------- Einstellungen

    fn author_id(&mut self, name: &str) -> String {
        self.authors.id(name)
    }

    fn settings_patch(&self, first: Option<&Section>) -> Map<String, Value> {
        let mut settings = Map::new();
        if let Some(first) = first {
            Self::page_settings(first, &mut settings);
        }
        // Word setzt Absätze mit Abstand statt Einzug
        settings.insert("paragraphStyle".into(), json!("skip"));
        self.text_settings(&mut settings);
        settings
    }

    fn page_settings(first: &Section, settings: &mut Map<String, Value>) {
        let (width, height) = if first.landscape {
            (first.height_twips, first.width_twips)
        } else {
            (first.width_twips, first.height_twips)
        };
        let near = |a: f64, b: f64| (a - b).abs() < 60.0;
        let format = if near(width, 11906.0) && near(height, 16838.0) {
            "a4"
        } else if near(width, 8391.0) && near(height, 11906.0) {
            "a5"
        } else if near(width, 12240.0) && near(height, 15840.0) {
            "letter"
        } else if near(width, 12240.0) && near(height, 20160.0) {
            "legal"
        } else {
            "custom"
        };
        let millimetres = |twips: f64| (twips / 1440.0 * 25.4 * 10.0).round() / 10.0;
        settings.insert("paperFormat".into(), json!(format));
        if format == "custom" {
            settings.insert("customWidth".into(), json!(millimetres(width)));
            settings.insert("customHeight".into(), json!(millimetres(height)));
        }
        settings.insert(
            "orientation".into(),
            json!(if first.landscape {
                "landscape"
            } else {
                "portrait"
            }),
        );
        settings.insert(
            "margins".into(),
            json!({
                "top": millimetres(first.margins[0]),
                "right": millimetres(first.margins[1]),
                "bottom": millimetres(first.margins[2]),
                "left": millimetres(first.margins[3]),
            }),
        );
        settings.insert("columns".into(), json!(first.columns));
    }

    fn text_settings(&self, settings: &mut Map<String, Value>) {
        if let Some(size) = self.styles.default_size_half {
            let points = (size as f64 / 2.0).round() as i64;
            settings.insert("defaultFontSize".into(), json!(points));
        }
        if let Some(font) = self
            .styles
            .default_font
            .as_deref()
            .filter(|font| AVAILABLE_FONTS.contains(font))
        {
            settings.insert("defaultFontFamily".into(), json!(font));
        }
        if let Some(language) = self
            .styles
            .default_lang
            .as_deref()
            .and_then(language_for_bcp47)
        {
            settings.insert("language".into(), json!(language));
        }
        let mut metadata = Map::new();
        if let Some(title) = &self.title {
            metadata.insert("title".into(), json!(title));
        }
        if !metadata.is_empty() {
            settings.insert("metadata".into(), Value::Object(metadata));
        }
        if !self.authors.is_empty() {
            let authors: Vec<Value> = self
                .authors
                .iter()
                .map(|(name, id)| json!({ "id": id, "name": name, "color": "" }))
                .collect();
            settings.insert("review".into(), json!({ "authors": authors }));
        }
    }

    fn core_properties(&mut self, text: Option<&str>, settings: &mut Map<String, Value>) {
        let mut metadata = settings
            .get("metadata")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let document = text.and_then(|text| xml::parse(text).ok());
        if let Some(document) = &document {
            for node in xml::elements(document.root_element()) {
                let value = node.text().unwrap_or("").trim();
                if value.is_empty() {
                    continue;
                }
                let key = match node.tag_name().name() {
                    "title" => "title",
                    "creator" => "author",
                    "subject" => "subject",
                    "keywords" => "keywords",
                    _ => continue,
                };
                if key == "title" && metadata.contains_key("title") {
                    continue;
                }
                let value: String = value.chars().take(300).collect();
                metadata.insert(key.into(), json!(value));
            }
        }
        // Autorzeile unter dem Titel ohne Autor in den Kerneigenschaften
        if !metadata.contains_key("author") {
            if let Some(author) = self.author_line.take() {
                let value: String = author.chars().take(300).collect();
                metadata.insert("author".into(), json!(value));
            }
        }
        if !metadata.is_empty() {
            settings.insert("metadata".into(), Value::Object(metadata));
        }
    }
}

/// `dc:creator` aus `docProps/core.xml`.
fn core_creator(text: &str) -> Option<String> {
    let document = xml::parse(text).ok()?;
    let creator = xml::elements(document.root_element())
        .find(|node| node.tag_name().name() == "creator")?
        .text()?
        .trim()
        .to_string();
    (!creator.is_empty()).then_some(creator)
}

/// Text zum Vergleich (Leerraum zusammengefasst, ohne Groß-/Kleinschreibung).
fn same_text(left: &str, right: &str) -> bool {
    let normalize = |text: &str| {
        text.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    normalize(left) == normalize(right)
}

// ------------------------------------------------------------------ Hilfen

/// Tabellenzeilen, auch in Inhaltssteuerelementen (`w:sdt`) und `w:customXml` (begrenzt tief).
fn table_rows<'a, 'i>(tbl: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    fn collect<'a, 'i>(parent: Node<'a, 'i>, depth: usize, out: &mut Vec<Node<'a, 'i>>) {
        for child in xml::elements(parent) {
            if xml::is(child, Ns::W, "tr") {
                out.push(child);
            } else if depth < MAX_DEPTH {
                if xml::is(child, Ns::W, "sdt") {
                    if let Some(content) = xml::child(child, Ns::W, "sdtContent") {
                        collect(content, depth + 1, out);
                    }
                } else if xml::is(child, Ns::W, "customXml") {
                    collect(child, depth + 1, out);
                }
            }
        }
    }
    let mut rows = Vec::new();
    collect(tbl, 0, &mut rows);
    rows
}

fn safe_link(target: &str) -> bool {
    let lower = target.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

fn toc_kind(instruction: &str) -> &'static str {
    let lower = instruction.to_lowercase();
    if lower.contains("\\c") {
        if lower.contains("tab") {
            return "tables";
        }
        return "figures";
    }
    "contents"
}

fn caption_kind(sequence: &str) -> Option<&'static str> {
    let lower = sequence.to_lowercase();
    if [
        "figure",
        "abbildung",
        "abb",
        "bild",
        "grafik",
        "fig",
        "figura",
        "figuur",
        "rysunek",
    ]
    .iter()
    .any(|name| lower.starts_with(name))
    {
        Some("figure")
    } else if [
        "table", "tabelle", "tab", "tableau", "tabla", "tabella", "tabel", "tabela",
    ]
    .iter()
    .any(|name| lower.starts_with(name))
    {
        Some("table")
    } else {
        None
    }
}

fn caption_fits(node: &Value, sequence: Option<&str>) -> bool {
    let kind = node["type"].as_str().unwrap_or("");
    match sequence.and_then(caption_kind) {
        Some("figure") => kind == "image",
        Some("table") => kind == "table",
        _ => kind == "image" || kind == "table",
    }
}

/// Beschriftungsinhalt ohne „Abbildung 1:“ (alles bis zur Nummer, dann Trennzeichen).
fn caption_inline(content: Vec<Value>, strip_number: bool) -> Vec<Value> {
    let position = content.iter().position(|node| node["type"] == SEQ_MARK);
    let mut nodes: Vec<Value> = match (position, strip_number) {
        (Some(index), true) => content.into_iter().skip(index + 1).collect(),
        _ => content
            .into_iter()
            .filter(|node| node["type"] != SEQ_MARK)
            .collect(),
    };
    if strip_number && position.is_some() {
        if let Some(first) = nodes.first_mut() {
            if first["type"] == "text" {
                let text = first["text"].as_str().unwrap_or("");
                let trimmed = text
                    .trim_start_matches(|c: char| {
                        c.is_whitespace() || matches!(c, ':' | '.' | '–' | '—' | '-' | '|')
                    })
                    .to_string();
                first["text"] = json!(trimmed);
            }
        }
        nodes.retain(|node| node["type"] != "text" || node["text"] != "");
    }
    nodes
}

fn strip_marks(nodes: Vec<Value>) -> Vec<Value> {
    nodes
        .into_iter()
        .filter(|node| node["type"] != SEQ_MARK)
        .collect()
}

fn paragraph_node(content: Vec<Value>, attrs: Map<String, Value>) -> Value {
    let mut node = json!({ "type": "paragraph" });
    if !attrs.is_empty() {
        node["attrs"] = Value::Object(attrs);
    }
    if !content.is_empty() {
        node["content"] = Value::Array(content);
    }
    node
}

fn centered(mut attrs: Map<String, Value>) -> Map<String, Value> {
    attrs.insert("textAlign".into(), json!("center"));
    attrs
}

fn placeholder(name: &str) -> Value {
    let name = name.trim();
    let text = if name.is_empty() {
        "[Grafik nicht übernommen]".to_string()
    } else {
        format!("[Grafik nicht übernommen: {name}]")
    };
    json!({ "type": "paragraph", "content": [{ "type": "text", "text": text, "marks": [{ "type": "italic" }] }] })
}

fn inline_plain(nodes: &[Value]) -> String {
    let mut text = String::new();
    for node in nodes {
        match node["type"].as_str() {
            Some("text") => text.push_str(node["text"].as_str().unwrap_or("")),
            Some("hardBreak") => text.push(' '),
            Some("inlineMath") => {
                text.push('$');
                text.push_str(
                    node.pointer("/attrs/latex")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                );
                text.push('$');
            }
            _ => {}
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text eines Code-Absatzes: Leerzeichen und Einrückung bleiben erhalten.
fn inline_code(nodes: &[Value]) -> String {
    let mut text = String::new();
    for node in nodes {
        match node["type"].as_str() {
            Some("text") => text.push_str(node["text"].as_str().unwrap_or("")),
            Some("hardBreak") => text.push('\n'),
            Some("inlineMath") => {
                text.push('$');
                text.push_str(
                    node.pointer("/attrs/latex")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                );
                text.push('$');
            }
            _ => {}
        }
    }
    text.trim_end().to_string()
}

/// `[Formel, Text „(n)“]` → LaTeX der Formel (nummerierte Gleichung).
fn numbered_equation(nodes: &[Value]) -> Option<String> {
    let mut latex = None;
    let mut after = String::new();
    for node in nodes {
        match node["type"].as_str() {
            Some("inlineMath") if latex.is_none() => {
                latex = node.pointer("/attrs/latex").and_then(Value::as_str);
            }
            Some("text") if latex.is_some() => after.push_str(node["text"].as_str().unwrap_or("")),
            Some("text")
                if node["text"]
                    .as_str()
                    .is_some_and(|text| text.trim().is_empty()) => {}
            _ => return None,
        }
    }
    let number = after.trim();
    let inner = number.strip_prefix('(')?.strip_suffix(')')?;
    let valid = !inner.is_empty()
        && inner.chars().next().is_some_and(|c| c.is_ascii_digit())
        && inner
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    valid
        .then(|| latex.unwrap_or("").to_string())
        .filter(|latex| !latex.is_empty())
}

fn inline_plain_value(node: &Value) -> String {
    node.get("content")
        .and_then(Value::as_array)
        .map(|nodes| inline_plain(nodes))
        .unwrap_or_default()
}

fn format_ratio(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    format!("{rounded}")
}

/// Dokumentsprache zu einem BCP-47-Code (`de-DE` → `ngerman`).
pub fn language_for_bcp47(code: &str) -> Option<String> {
    let code = code.trim();
    let all = languages::all();
    all.iter()
        .find(|language| language.bcp47.eq_ignore_ascii_case(code))
        .or_else(|| {
            let primary = code.split('-').next().unwrap_or("").to_ascii_lowercase();
            all.iter().find(|language| {
                language
                    .bcp47
                    .split('-')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    == primary
            })
        })
        .map(|language| language.id.clone())
}

fn comment_block(comment: &Comment) -> Value {
    let date = comment
        .date
        .get(..10)
        .filter(|date| date.chars().filter(|c| *c == '-').count() == 2)
        .map(|date| {
            let parts: Vec<&str> = date.split('-').collect();
            format!("{}.{}.{}", parts[2], parts[1], parts[0])
        })
        .unwrap_or_default();
    let head: Vec<String> = [one_line(&comment.author), date]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    let lines: Vec<String> = comment
        .text
        .lines()
        .map(one_line)
        .filter(|line| !line.is_empty())
        .collect();
    let first = lines.first().cloned().unwrap_or_default();
    let mut latex = if head.is_empty() {
        format!("% Kommentar: {first}")
    } else {
        format!("% Kommentar ({}): {first}", head.join(", "))
    };
    for line in lines.iter().skip(1) {
        latex.push_str("\n%   ");
        latex.push_str(line);
    }
    json!({ "type": "rawLatexBlock", "attrs": { "rawLatex": latex } })
}

fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Änderungen: Löschung direkt gefolgt von Einfügung desselben Autors → Ersetzung (`\replaced`).
fn pair_replacements(nodes: Vec<Value>, groups: &mut usize) -> Vec<Value> {
    fn change(node: &Value) -> Option<(String, String)> {
        let mark = node
            .get("marks")?
            .as_array()?
            .iter()
            .find(|mark| mark["type"] == "trackedChange")?;
        Some((
            mark["attrs"]["kind"].as_str()?.to_string(),
            mark["attrs"]["author"].as_str()?.to_string(),
        ))
    }
    fn set_kind(node: &mut Value, kind: &str, group: &str) {
        if let Some(marks) = node.get_mut("marks").and_then(Value::as_array_mut) {
            for mark in marks.iter_mut() {
                if mark["type"] == "trackedChange" {
                    mark["attrs"]["kind"] = json!(kind);
                    mark["attrs"]["group"] = json!(group);
                }
            }
        }
    }
    let mut result = Vec::with_capacity(nodes.len());
    let mut index = 0;
    while index < nodes.len() {
        let Some((kind, author)) = change(&nodes[index]) else {
            result.push(nodes[index].clone());
            index += 1;
            continue;
        };
        if kind != "deleted" {
            result.push(nodes[index].clone());
            index += 1;
            continue;
        }
        let deleted_end = (index..nodes.len())
            .find(|i| change(&nodes[*i]) != Some(("deleted".into(), author.clone())))
            .unwrap_or(nodes.len());
        let added_end = (deleted_end..nodes.len())
            .find(|i| change(&nodes[*i]) != Some(("added".into(), author.clone())))
            .unwrap_or(nodes.len());
        if added_end > deleted_end {
            *groups += 1;
            let group = format!("w{groups}");
            for node in &nodes[deleted_end..added_end] {
                let mut node = node.clone();
                set_kind(&mut node, "replacedNew", &group);
                result.push(node);
            }
            for node in &nodes[index..deleted_end] {
                let mut node = node.clone();
                set_kind(&mut node, "replacedOld", &group);
                result.push(node);
            }
            index = added_end;
        } else {
            result.extend(nodes[index..deleted_end].iter().cloned());
            index = deleted_end;
        }
    }
    result
}

fn resolve_in(nodes: &mut Vec<Value>, labels: &HashMap<String, String>, unresolved: &mut usize) {
    let mut index = 0;
    while index < nodes.len() {
        if nodes[index]["type"] == "crossReference" {
            if let Some(bookmark) = nodes[index]
                .pointer("/attrs/_bookmark")
                .and_then(Value::as_str)
                .map(str::to_string)
            {
                let fallback = nodes[index]
                    .pointer("/attrs/_fallback")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if let Some(attrs) = nodes[index]["attrs"].as_object_mut() {
                    attrs.remove("_bookmark");
                    attrs.remove("_fallback");
                }
                match labels.get(&bookmark) {
                    Some(label) => nodes[index]["attrs"]["label"] = json!(label),
                    None => {
                        *unresolved += 1;
                        let marks = nodes[index].get("marks").cloned();
                        if fallback.is_empty() {
                            nodes.remove(index);
                            continue;
                        }
                        let mut text = json!({ "type": "text", "text": fallback });
                        if let Some(marks) = marks {
                            text["marks"] = marks;
                        }
                        nodes[index] = text;
                    }
                }
            }
        }
        if let Some(children) = nodes[index]
            .get_mut("content")
            .and_then(Value::as_array_mut)
        {
            resolve_in(children, labels, unresolved);
            merge_texts(children);
        }
        index += 1;
    }
}

/// Benachbarte Textknoten mit gleichen Marken zusammenfassen.
fn merge_texts(nodes: &mut Vec<Value>) {
    let mut index = 1;
    while index < nodes.len() {
        let same = nodes[index]["type"] == "text"
            && nodes[index - 1]["type"] == "text"
            && nodes[index].get("marks") == nodes[index - 1].get("marks");
        if same {
            let text = nodes[index]["text"].as_str().unwrap_or("").to_string();
            let previous = nodes[index - 1]["text"].as_str().unwrap_or("").to_string();
            nodes[index - 1]["text"] = json!(format!("{previous}{text}"));
            nodes.remove(index);
        } else {
            index += 1;
        }
    }
}

#[cfg(test)]
mod tests;
