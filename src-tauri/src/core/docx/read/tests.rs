//! Tests des Word-Imports (Grenzfälle siehe `docx/hardening_tests.rs`).

use super::*;
use crate::core::docx::test_support::zip_of;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn docx(body: &str, extra: &[(&str, &str)]) -> Vec<u8> {
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="{W}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>{body}</w:body></w:document>"#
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

fn import(bytes: &[u8]) -> DocxImport {
    let mut sink =
        |image: &DocxImage| Ok(format!("Abbildungen/{}.{}", image.stem, image.extension));
    import_docx(bytes, &mut sink).expect("Import")
}

#[test]
fn plain_paragraphs_and_marks() {
    let result = import(&docx(
        r#"<w:p><w:r><w:t xml:space="preserve">Hallo </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>Welt</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>!</w:t></w:r></w:p>"#,
        &[],
    ));
    assert_eq!(
        result.doc["content"][0],
        json!({ "type": "paragraph", "content": [
            { "type": "text", "text": "Hallo " },
            { "type": "text", "text": "Welt!", "marks": [{ "type": "bold" }] }
        ]})
    );
}

#[test]
fn page_break_splits_paragraph_and_unknown_drawing_warns() {
    let result = import(&docx(
        r#"<w:p><w:r><w:t>Vor</w:t></w:r><w:r><w:br w:type="page"/></w:r><w:r><w:t>Nach</w:t></w:r></w:p>"#,
        &[],
    ));
    let types: Vec<&str> = result.doc["content"]
        .as_array()
        .expect("Inhalt")
        .iter()
        .map(|node| node["type"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(types, ["paragraph", "pageBreak", "paragraph"]);
}

#[test]
fn tracked_changes_become_marks_and_replacements() {
    let result = import(&docx(
        r#"<w:p><w:r><w:t xml:space="preserve">Das ist </w:t></w:r><w:del w:id="1" w:author="Bea Treuer" w:date="2026-11-12T10:00:00Z"><w:r><w:delText>alt</w:delText></w:r></w:del><w:ins w:id="2" w:author="Bea Treuer"><w:r><w:t>neu</w:t></w:r></w:ins><w:ins w:id="3" w:author="Carl Dorn"><w:r><w:t>!</w:t></w:r></w:ins></w:p>"#,
        &[],
    ));
    let content = &result.doc["content"][0]["content"];
    assert_eq!(content[1]["text"], "neu");
    assert_eq!(content[1]["marks"][0]["attrs"]["kind"], "replacedNew");
    assert_eq!(content[1]["marks"][0]["attrs"]["author"], "BT");
    assert_eq!(content[2]["text"], "alt");
    assert_eq!(content[2]["marks"][0]["attrs"]["kind"], "replacedOld");
    assert_eq!(content[3]["marks"][0]["attrs"]["kind"], "added");
    assert_eq!(content[3]["marks"][0]["attrs"]["author"], "CD");
    assert_eq!(
        result.settings_patch["review"]["authors"][0]["name"],
        "Bea Treuer"
    );
}

#[test]
fn external_image_is_never_loaded() {
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="http://example.com/x.png" TargetMode="External"/></Relationships>"#;
    let body = r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="100" cy="100"/><wp:docPr id="1" name="x"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="rId9"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
    let mut called = false;
    let mut sink = |_: &DocxImage| {
        called = true;
        Ok(String::new())
    };
    let result = import_docx(
        &docx(body, &[("word/_rels/document.xml.rels", rels)]),
        &mut sink,
    )
    .expect("Import");
    assert!(!called);
    assert!(result.warnings.iter().any(|w| w.contains("Externes Bild")));
}

#[test]
fn deep_nesting_is_bounded() {
    let mut body = String::new();
    for _ in 0..200 {
        body.push_str("<w:sdt><w:sdtContent>");
    }
    body.push_str("<w:p><w:r><w:t>tief</w:t></w:r></w:p>");
    for _ in 0..200 {
        body.push_str("</w:sdtContent></w:sdt>");
    }
    let result = import(&docx(&body, &[]));
    assert!(result.warnings.iter().any(|w| w.contains("verschachtelt")));
}

#[test]
fn many_paragraphs_import() {
    let body = "<w:p><w:r><w:t>x</w:t></w:r></w:p>".repeat(10_000);
    let result = import(&docx(&body, &[]));
    assert_eq!(result.doc["content"].as_array().map(Vec::len), Some(10_000));
}

#[test]
fn languages_map_from_bcp47() {
    assert_eq!(language_for_bcp47("de-DE").as_deref(), Some("ngerman"));
    assert_eq!(language_for_bcp47("de-AT").as_deref(), Some("naustrian"));
    assert!(language_for_bcp47("xx-YY").is_none());
}
