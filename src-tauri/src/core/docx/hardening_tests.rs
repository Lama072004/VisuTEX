//! Grenzfall- und Zufallstests zum Review R2.2 (präparierte Word-Dateien, Formel-Export).

use super::math_write::latex_to_omml;
use super::read::{import_docx, import_docx_limited, ImportLimits};
use super::test_support::zip_of;
use super::{xml, DocxImage, DocxImport};
use serde_json::Value;
use std::time::Instant;

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006""#;
const RELS: &str = "word/_rels/document.xml.rels";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn docx(body: &str, extra: &[(&str, String)]) -> Vec<u8> {
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document {NS}><w:body>{body}</w:body></w:document>"#
    );
    let mut entries: Vec<(&str, Vec<u8>)> = vec![("word/document.xml", document.into_bytes())];
    for (name, content) in extra {
        entries.push((name, content.as_bytes().to_vec()));
    }
    let borrowed: Vec<(&str, &[u8])> = entries
        .iter()
        .map(|(name, data)| (*name, data.as_slice()))
        .collect();
    zip_of(&borrowed)
}

fn rels(entries: &[(&str, &str, &str)]) -> String {
    let mut out = String::from(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    for (id, kind, target) in entries {
        out.push_str(&format!(
            r#"<Relationship Id="{id}" Type="{REL}/{kind}" Target="{target}"/>"#
        ));
    }
    out.push_str("</Relationships>");
    out
}

fn import(bytes: &[u8]) -> DocxImport {
    let mut sink =
        |image: &DocxImage| Ok(format!("Abbildungen/{}.{}", image.stem, image.extension));
    import_docx(bytes, &mut sink).expect("Import")
}

fn para(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

/// Gesamter Klartext des Dokument-JSON (alle `text`-Knoten).
fn all_text(value: &Value) -> String {
    let mut out = String::new();
    fn walk(value: &Value, out: &mut String) {
        match value {
            Value::Object(map) => {
                if let Some(Value::String(text)) = map.get("text") {
                    out.push_str(text);
                    out.push('|');
                }
                for child in map.values() {
                    walk(child, out);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| walk(item, out)),
            _ => {}
        }
    }
    walk(value, &mut out);
    out
}

fn has_warning(result: &DocxImport, part: &str) -> bool {
    result.warnings.iter().any(|warning| warning.contains(part))
}

// ------------------------------------------------------------------ H1: Formel-Export

/// Bausteine für Zufallsformeln: Befehle, die Argumente/Indizes überspringen, Umgebungen,
/// Klammern, Grenzen – gezielt in kaputter Reihenfolge.
const PIECES: &[&str] = &[
    "\\sum",
    "\\int",
    "\\prod",
    "_",
    "^",
    "\\label",
    "\\tag",
    "\\begin",
    "\\end",
    "{",
    "}",
    "{matrix}",
    "{array}",
    "{cases}",
    "{aligned}",
    "{pmatrix}",
    "\\left",
    "\\right",
    "\\middle",
    "(",
    ")",
    "|",
    ".",
    "&",
    "\\\\",
    "\\sqrt",
    "[",
    "]",
    "\\frac",
    "\\hat",
    "\\text",
    "\\mathbb",
    "x",
    "1",
    "=",
    "\\limits",
    "\\nolimits",
    "\\foo",
    "%",
    "\n",
    " ",
    "\\",
    "'",
    "\\overset",
    "\\lim",
    "\\operatorname",
    "\\,",
    "\\quad",
    "\\binom",
    "\\overbrace",
    "\\le",
    "\\{",
];

fn check_formula(latex: &str) {
    if let Ok(inner) = latex_to_omml(latex) {
        let document = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{inner}</m:oMath>"#
        );
        assert!(
            xml::parse(&document).is_ok(),
            "ungültiges XML für {latex:?}"
        );
    }
}

#[test]
fn reported_formulas_do_not_panic() {
    for latex in [
        "\\sum_\\label",
        "\\int^\\tag",
        "\\sum_\\begin{matrix}a\\end",
        "\\sum^\\begin{cases}x\\end",
        "\\prod_\\left(",
        "\\int_\\left(x\\right",
        "\\sum_x\\label",
        "\\label",
        "\\tag",
        "\\begin{matrix}\\end",
        "\\begin{array}",
        "\\sqrt[",
        "\\left(\\middle",
        "\\left(\\left\\right)\\right",
        "\\sum_{\\sum_\\label}",
    ] {
        check_formula(latex);
    }
}

/// Einfacher, reproduzierbarer Zufallsgenerator (xorshift64*).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

#[test]
fn latex_to_omml_never_panics_on_short_combinations() {
    // alle Folgen aus bis zu drei Bausteinen
    for a in PIECES {
        check_formula(a);
        for b in PIECES {
            check_formula(&format!("{a}{b}"));
            for c in PIECES {
                check_formula(&format!("{a}{b}{c}"));
            }
        }
    }
}

#[test]
fn latex_to_omml_never_panics_on_random_input() {
    let mut random = Random(0x5EED_CAFE_F00D_1234);
    for _ in 0..30_000 {
        let length = 1 + random.below(30);
        let latex: String = (0..length)
            .map(|_| PIECES[random.below(PIECES.len())])
            .collect();
        check_formula(&latex);
    }
    // auch beliebige Zeichen (Unicode, Steuerzeichen)
    for _ in 0..5_000 {
        let length = 1 + random.below(40);
        let latex: String = (0..length)
            .filter_map(|_| char::from_u32(random.below(0x3000) as u32))
            .collect();
        check_formula(&latex);
    }
}

#[test]
fn deep_formula_recursion_is_bounded_on_a_small_stack() {
    // 2 MiB wie die Hintergrund-Threads (`spawn_blocking`), in denen der Export läuft
    let worker = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            for latex in [
                "\\hat".repeat(5_000) + "x",
                "\\sqrt".repeat(5_000) + "x",
                "\\frac".repeat(3_000) + "ab",
                "x^".repeat(5_000) + "y",
                "\\sum_".repeat(3_000) + "x",
                "\\left(".repeat(3_000) + "x",
                format!("{}x{}", "{".repeat(59), "}".repeat(59)),
            ] {
                // Ergebnis egal (meist Fehler „Verschachtelung“) – nur keine Panik, kein Stapelüberlauf
                let _ = latex_to_omml(&latex);
            }
        })
        .expect("Thread");
    assert!(worker.join().is_ok());
    assert!(latex_to_omml(&("\\hat".repeat(5_000) + "x")).is_err());
}

// ------------------------------------------------------------------ M1: Aufwand

fn nested_footnote_document(depth: usize, notes: usize) -> Vec<u8> {
    let mut note = String::new();
    for _ in 0..depth {
        note.push_str("<w:p><w:r><w:t>x</w:t></w:r>");
    }
    for _ in 0..depth {
        note.push_str("</w:p>");
    }
    let all: String = (1..=notes)
        .map(|id| format!(r#"<w:footnote w:id="{id}">{note}</w:footnote>"#))
        .collect();
    let footnotes = format!(r#"<w:footnotes {NS}>{all}</w:footnotes>"#);
    let body = r#"<w:p><w:r><w:t>Text</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#;
    docx(
        body,
        &[
            (RELS, rels(&[("rId1", "footnotes", "footnotes.xml")])),
            ("word/footnotes.xml", footnotes),
        ],
    )
}

#[test]
fn nested_paragraphs_in_footnotes_count_once_and_stay_fast() {
    let depth = 400;
    let started = Instant::now();
    let result = import(&nested_footnote_document(depth, 200));
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    let footnote = &result.doc["content"][0]["content"][1];
    assert_eq!(footnote["type"], "footnote");
    // jeder Absatz zählt einmal (früher steckte der innere Text auch in jedem äußeren)
    let text = footnote["attrs"]["text"].as_str().unwrap_or("");
    assert_eq!(text.matches('x').count(), depth);
}

#[test]
fn too_deeply_nested_xml_is_rejected_before_parsing() {
    // `roxmltree` liest rekursiv: 30 000 Ebenen ließen früher den Stapel überlaufen (Abbruch der App)
    let result = import(&nested_footnote_document(30_000, 1));
    assert!(
        has_warning(&result, "zu tief verschachtelt"),
        "{:?}",
        result.warnings
    );
    assert!(all_text(&result.doc).contains("Text"));
    let deep_body = format!("{}{}", "<w:sdt>".repeat(30_000), "</w:sdt>".repeat(30_000));
    let mut sink = |_: &DocxImage| Ok(String::new());
    let error = import_docx(&docx(&deep_body, &[]), &mut sink).expect_err("abgelehnt");
    assert!(error.contains("zu tief verschachtelt"), "{error}");
}

#[test]
fn nesting_check_skips_comments_cdata_and_quoted_brackets() {
    use super::xml::nesting_exceeds;
    assert!(!nesting_exceeds("<a><b/><c x='>'><d>t</d></c></a>", 3));
    assert!(nesting_exceeds("<a><b><c><d/></c></b></a>", 2));
    assert!(!nesting_exceeds(
        "<?xml version='1.0'?><!-- <x><x><x> --><a><![CDATA[<x><x><x>]]><!DOCTYPE x></a>",
        1
    ));
    assert!(!nesting_exceeds(r#"<a b="<<<<"></a>"#, 1));
}

#[test]
fn many_runs_in_one_paragraph_are_joined_in_linear_time() {
    let runs = 150_000;
    let body = format!("<w:p>{}</w:p>", "<w:r><w:t>ab</w:t></w:r>".repeat(runs));
    let started = Instant::now();
    let result = import(&docx(&body, &[]));
    assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
    let content = &result.doc["content"][0]["content"];
    assert_eq!(content.as_array().map(Vec::len), Some(1));
    assert_eq!(content[0]["text"].as_str().map(str::len), Some(2 * runs));
}

#[test]
fn many_change_authors_with_same_initials_import_quickly() {
    let body: String = (0..5_000)
        .map(|index| {
            format!(
                r#"<w:p><w:ins w:id="{index}" w:author="Bea Treuer{index}"><w:r><w:t>x</w:t></w:r></w:ins></w:p>"#
            )
        })
        .collect();
    let started = Instant::now();
    let result = import(&docx(&body, &[]));
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    let authors = result.settings_patch["review"]["authors"]
        .as_array()
        .map(Vec::len);
    assert_eq!(authors, Some(5_000));
}

#[test]
fn work_budget_and_block_count_are_limited_with_a_warning() {
    let body = para("x").repeat(500);
    let mut sink = |_: &DocxImage| Ok(String::new());
    let limited = import_docx_limited(
        &docx(&body, &[]),
        &mut sink,
        ImportLimits {
            work: 300,
            blocks: 50_000,
        },
    )
    .expect("Import");
    let count = limited.doc["content"].as_array().map(Vec::len).unwrap_or(0);
    assert!(count < 300, "{count}");
    assert!(has_warning(&limited, "zu umfangreich"));
    let blocks = import_docx_limited(
        &docx(&body, &[]),
        &mut sink,
        ImportLimits {
            work: 1_000_000,
            blocks: 100,
        },
    )
    .expect("Import");
    assert_eq!(blocks.doc["content"].as_array().map(Vec::len), Some(100));
    assert!(has_warning(&blocks, "nur die ersten 100"));
}

// ------------------------------------------------------------------ M2: stille Verluste

fn styles() -> String {
    format!(
        r#"<w:styles {NS}><w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/></w:style><w:style w:type="paragraph" w:styleId="Author"><w:name w:val="Author"/></w:style></w:styles>"#
    )
}

fn core(creator: &str) -> String {
    format!(
        r#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:creator>{creator}</dc:creator></cp:coreProperties>"#
    )
}

fn title_document(author_line: &str, creator: Option<&str>) -> DocxImport {
    let body = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Titel</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Author"/></w:pPr><w:r><w:t>{author_line}</w:t></w:r></w:p>{}"#,
        para("Text")
    );
    let mut extra = vec![
        (RELS, rels(&[("rId1", "styles", "styles.xml")])),
        ("word/styles.xml", styles()),
    ];
    if let Some(creator) = creator {
        extra.push(("docProps/core.xml", core(creator)));
    }
    import(&docx(&body, &extra))
}

#[test]
fn author_line_is_dropped_only_when_it_matches_the_metadata() {
    let same = title_document("Max  Muster", Some("Max Muster"));
    assert!(!all_text(&same.doc).contains("Muster"));
    assert_eq!(same.settings_patch["metadata"]["author"], "Max Muster");

    let without = title_document("Max Muster", None);
    assert!(!all_text(&without.doc).contains("Muster"));
    assert_eq!(without.settings_patch["metadata"]["author"], "Max Muster");

    let different = title_document("Erika Beispiel", Some("Sachbearbeitung"));
    assert!(all_text(&different.doc).contains("Erika Beispiel"));
    assert_eq!(
        different.settings_patch["metadata"]["author"],
        "Sachbearbeitung"
    );
}

#[test]
fn unclosed_field_does_not_swallow_following_text() {
    let body = format!(
        r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r><w:t>weg</w:t></w:r></w:p>{}"#,
        para("Danach")
    );
    let result = import(&docx(&body, &[]));
    assert!(all_text(&result.doc).contains("Danach"));
    assert!(has_warning(
        &result,
        "Felder im Word-Dokument unvollständig"
    ));
}

#[test]
fn too_deeply_nested_fields_keep_text_and_balance() {
    let depth = 40;
    let mut body = String::from("<w:p>");
    for _ in 0..depth {
        body.push_str(r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>QUOTE</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>"#);
    }
    body.push_str("<w:r><w:t>innen</w:t></w:r>");
    for _ in 0..depth {
        body.push_str(r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#);
    }
    body.push_str("</w:p>");
    body.push_str(&para("Danach"));
    let result = import(&docx(&body, &[]));
    let text = all_text(&result.doc);
    assert!(text.contains("innen"), "{text}");
    assert!(text.contains("Danach"), "{text}");
    assert!(has_warning(&result, "Zu tief verschachtelte Felder"));
}

#[test]
fn rows_in_content_controls_and_wrapped_cell_content_are_kept() {
    let cell = |inner: &str| format!("<w:tc>{inner}</w:tc>");
    let body = format!(
        r#"<w:tbl><w:tr>{}</w:tr><w:sdt><w:sdtContent><w:tr>{}</w:tr></w:sdtContent></w:sdt><w:customXml><w:tr>{}</w:tr></w:customXml><w:tr>{}</w:tr></w:tbl>"#,
        cell(&para("A")),
        cell(&para("B")),
        cell(&para("C")),
        cell(&format!(
            r#"<w:ins w:id="1" w:author="X">{}</w:ins><mc:AlternateContent><mc:Choice Requires="w14">{}</mc:Choice></mc:AlternateContent>"#,
            para("D"),
            para("E")
        )),
    );
    let result = import(&docx(&body, &[]));
    let table = &result.doc["content"][0];
    assert_eq!(table["type"], "table");
    assert_eq!(table["content"].as_array().map(Vec::len), Some(4));
    let text = all_text(table);
    for expected in ["A", "B", "C", "D", "E"] {
        assert!(text.contains(expected), "{expected} fehlt: {text}");
    }
}

#[test]
fn alt_chunk_hidden_text_and_ruby_are_reported() {
    let body = format!(
        r#"<w:altChunk r:id="rId5"/><w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>versteckt</w:t></w:r><w:r><w:ruby><w:rubyPr/><w:rt><w:r><w:t>kan</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>漢</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>{}"#,
        para("sichtbar")
    );
    let result = import(&docx(&body, &[]));
    let text = all_text(&result.doc);
    assert!(text.contains('漢'), "{text}");
    assert!(!text.contains("kan"));
    assert!(!text.contains("versteckt"));
    assert!(has_warning(&result, "altChunk"));
    assert!(has_warning(&result, "Ausgeblendeter Text"));
    assert!(has_warning(&result, "Ruby"));
}

fn addin(instruction: &str, shown: &str) -> String {
    format!(
        r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve">{instruction}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>{shown}</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#
    )
}

#[test]
fn only_exact_visutex_fields_hide_their_result() {
    let foreign = import(&docx(&addin(" ADDIN XVISUTEX_FOO ", "fremd"), &[]));
    assert!(all_text(&foreign.doc).contains("fremd"));

    let no_keys = import(&docx(&addin(" ADDIN VISUTEX_CITE cite ", "[1]"), &[]));
    assert!(all_text(&no_keys.doc).contains("[1]"));
    assert!(has_warning(&no_keys, "ohne gültigen Literaturschlüssel"));

    let valid = import(&docx(
        &addin(" ADDIN VISUTEX_CITE citep mueller2020 ", "[2]"),
        &[],
    ));
    let paragraph = &valid.doc["content"][0]["content"];
    assert_eq!(paragraph[0]["type"], "citation");
    assert_eq!(paragraph[0]["attrs"]["keys"], "mueller2020");
    assert!(!all_text(&valid.doc).contains("[2]"));

    let mendeley = import(&docx(
        &addin(" ADDIN Mendeley Citation{x} ", "(Autor 2020)"),
        &[],
    ));
    assert!(all_text(&mendeley.doc).contains("(Autor 2020)"));
    assert!(has_warning(&mendeley, "Literaturprogramm"));
    assert!(mendeley
        .warnings
        .iter()
        .all(|warning| !warning.contains("Mendeley")));
}

// ------------------------------------------------------------------ H2: SVG-Bilder

#[test]
fn png_fallback_is_preferred_over_svg_blip() {
    let body = r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="100" cy="100"/><wp:docPr id="1" name="x"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="rIdPng"><a:extLst><a:ext uri="{96DAC541-7B7A-43D3-8B79-37D633B846F1}"><asvg:svgBlip xmlns:asvg="http://schemas.microsoft.com/office/drawing/2016/SVG/main" r:embed="rIdSvg"/></a:ext></a:extLst></a:blip></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
    let bytes = docx(
        body,
        &[
            (
                RELS,
                rels(&[
                    ("rIdPng", "image", "media/bild.png"),
                    ("rIdSvg", "image", "media/bild.svg"),
                ]),
            ),
            ("word/media/bild.png", "png".into()),
            (
                "word/media/bild.svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg"><image href="\\host\x.png"/></svg>"#
                    .into(),
            ),
        ],
    );
    let mut stored = Vec::new();
    let mut sink = |image: &DocxImage| {
        stored.push(image.extension.clone());
        Ok(format!("Abbildungen/{}.{}", image.stem, image.extension))
    };
    import_docx(&bytes, &mut sink).expect("Import");
    assert_eq!(stored, ["png"]);
}
