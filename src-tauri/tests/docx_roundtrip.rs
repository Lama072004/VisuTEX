//! Word-Dokumente (R2.2): Fixtures als **entpackte XML-Ordner** unter `tests/fixtures/docx/<fall>/`
//! (synthetisch, diff-bar, keine Binärdateien – Bilder als `*.base64`). Der Test packt sie zur
//! Laufzeit zu einer `.docx` und vergleicht den Import mit `erwartet.json` im Fall-Ordner.
//!
//! Erwartung neu schreiben (nach bewusster Änderung, dann Diff prüfen!):
//! `VISUTEX_DOCX_AKTUALISIEREN=1 cargo test --test docx_roundtrip`

use base64::Engine;
use serde_json::{json, Value};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use visutex_lib::core::docx::{
    export_docx, import_docx, DocxExportOptions, DocxImage, DocxSources, LoadedImage,
};
use visutex_lib::core::export::{export_document, ExportOptions};
use visutex_lib::core::import::import_latex;
use visutex_lib::core::settings::{merge_json, DocumentSettings};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/docx")
}

fn collect(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .expect("Ordner lesbar")
        .flatten()
        .collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect(base, &path, out);
            continue;
        }
        let relative = path
            .strip_prefix(base)
            .expect("relativ")
            .to_string_lossy()
            .replace('\\', "/");
        if relative == "erwartet.json" {
            continue;
        }
        let bytes = std::fs::read(&path).expect("Datei lesbar");
        let (name, bytes) = match relative.strip_suffix(".base64") {
            Some(name) => (
                name.to_string(),
                base64::engine::general_purpose::STANDARD
                    .decode(String::from_utf8_lossy(&bytes).trim())
                    .expect("base64"),
            ),
            None => (relative, bytes),
        };
        out.retain(|(existing, _)| *existing != name);
        out.push((name, bytes));
    }
}

fn zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut buffer = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buffer);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            writer.start_file(name.as_str(), options).expect("Eintrag");
            writer.write_all(data).expect("schreiben");
        }
        writer.finish().expect("abschließen");
    }
    buffer.into_inner()
}

fn pack(case: &str) -> Vec<u8> {
    let mut entries = Vec::new();
    let shared = fixtures().join("_gemeinsam");
    collect(&shared, &shared, &mut entries);
    let dir = fixtures().join(case);
    collect(&dir, &dir, &mut entries);
    zip(&entries)
}

struct Imported {
    doc: Value,
    settings: Value,
    warnings: Vec<String>,
    images: Vec<String>,
}

fn import_case(case: &str) -> Imported {
    let bytes = pack(case);
    let mut images = Vec::new();
    let mut sink = |image: &DocxImage| {
        let path = format!("Abbildungen/{}.{}", image.stem, image.extension);
        images.push(format!("{path} ({} Byte)", image.bytes.len()));
        Ok(path)
    };
    let result = import_docx(&bytes, &mut sink).expect("Import");
    Imported {
        doc: result.doc,
        settings: result.settings_patch,
        warnings: result.warnings,
        images,
    }
}

fn check_snapshot(case: &str) -> Imported {
    let imported = import_case(case);
    let actual = json!({
        "doc": imported.doc,
        "settingsPatch": imported.settings,
        "warnings": imported.warnings,
        "images": imported.images,
    });
    let path = fixtures().join(case).join("erwartet.json");
    let pretty = serde_json::to_string_pretty(&actual).expect("JSON") + "\n";
    if std::env::var("VISUTEX_DOCX_AKTUALISIEREN").is_ok() || !path.exists() {
        std::fs::write(&path, &pretty).expect("Erwartung schreiben");
    }
    let expected: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("Erwartung lesbar"))
            .expect("gültiges JSON");
    assert_eq!(
        actual, expected,
        "Import von „{case}“ weicht von erwartet.json ab"
    );
    imported
}

/// Das importierte Dokument muss als portables LaTeX exportierbar sein und zurück importieren.
fn exports_as_latex(imported: &Imported) -> String {
    let mut settings = serde_json::to_value(DocumentSettings::default()).expect("JSON");
    merge_json(&mut settings, &imported.settings);
    let settings = DocumentSettings::from_value(&settings);
    let exported = export_document(
        &imported.doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &[],
        },
    );
    assert!(exported.latex.contains("\\begin{document}"));
    let back = import_latex(&exported.latex, &settings);
    assert!(
        back.doc["content"]
            .as_array()
            .is_some_and(|items| !items.is_empty()),
        "Rückimport leer"
    );
    exported.latex
}

#[test]
fn headings_lists_marks_links() {
    let imported = check_snapshot("ueberschriften-listen");
    let latex = exports_as_latex(&imported);
    assert!(latex.contains("\\maketitle"));
    assert!(
        latex.contains("\\href{https://example.com/a?b=1&c=2}{ein Link}")
            || latex.contains("ein Link")
    );
    assert!(!latex.contains("javascript"));
}

#[test]
fn tables_with_merged_cells() {
    let imported = check_snapshot("tabellen");
    let latex = exports_as_latex(&imported);
    assert!(latex.contains("\\multicolumn") || latex.contains("\\multirow"));
}

#[test]
fn images_captions_and_external_images() {
    let imported = check_snapshot("bilder");
    assert_eq!(
        imported.images.len(),
        1,
        "gleiches Bild nur einmal abgelegt"
    );
    exports_as_latex(&imported);
}

#[test]
fn formulas() {
    let imported = check_snapshot("formeln");
    exports_as_latex(&imported);
}

#[test]
fn footnotes_and_endnotes() {
    let imported = check_snapshot("fussnoten");
    exports_as_latex(&imported);
}

#[test]
fn comments_and_tracked_changes() {
    let imported = check_snapshot("kommentare-aenderungen");
    let latex = exports_as_latex(&imported);
    assert!(latex.contains("\\replaced"));
    // Kommentar bleibt reiner LaTeX-Kommentar (kein ausführbarer Code)
    for line in latex.lines().filter(|line| line.contains("Zweite Zeile")) {
        assert!(line.trim_start().starts_with('%'), "{line}");
    }
}

#[test]
fn fields_references_sections() {
    let imported = check_snapshot("felder");
    let latex = exports_as_latex(&imported);
    assert!(latex.contains("\\tableofcontents"));
    assert!(latex.contains("\\ref{"));
}

#[test]
fn hostile_packages_are_rejected_or_bounded() {
    let document = |body: &str| {
        format!(
            r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
        )
    };
    let mut sink = |_: &DocxImage| Ok(String::new());
    // DTD/Entitäten
    let doctype = format!(
        "<?xml version=\"1.0\"?><!DOCTYPE w:document [<!ENTITY a \"aaaaaaaaaa\">]>{}",
        &document("<w:p><w:r><w:t>&a;</w:t></w:r></w:p>")[21..]
    );
    let bytes = zip(&[("word/document.xml".into(), doctype.into_bytes())]);
    assert!(import_docx(&bytes, &mut sink).is_err());
    // Pfad mit .. wird nie aufgelöst (Hauptteil fehlt dann)
    let bytes = zip(&[("../word/document.xml".into(), document("").into_bytes())]);
    assert!(import_docx(&bytes, &mut sink).is_err());
    // Riesiger, stark gepackter Eintrag
    let mut huge = document("<w:p><w:r><w:t>").into_bytes();
    huge.extend(std::iter::repeat_n(b'a', 70 * 1024 * 1024));
    huge.extend_from_slice(b"</w:t></w:r></w:p></w:body></w:document>");
    let bytes = zip(&[("word/document.xml".into(), huge)]);
    assert!(import_docx(&bytes, &mut sink).is_err());
    // Ungültiges UTF-8
    let bytes = zip(&[("word/document.xml".into(), vec![0xC3, 0x28, b'<'])]);
    assert!(import_docx(&bytes, &mut sink).is_err());
    // Kein ZIP
    assert!(import_docx(b"PK nicht wirklich", &mut sink).is_err());
}

// ------------------------------------------------------------------ Export (R2.2-h/i)

const PNG_1X1: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

fn png() -> LoadedImage {
    LoadedImage {
        bytes: base64::engine::general_purpose::STANDARD
            .decode(PNG_1X1)
            .expect("base64"),
        extension: "png".into(),
        width_emu: 1_800_000,
        height_emu: 900_000,
    }
}

fn to_docx(doc: &Value, settings: &DocumentSettings, bib: Option<&str>) -> (Vec<u8>, Vec<String>) {
    let mut load = |_: &str, _: &str| Some(png());
    // „Setzen“ ohne TeX-Engine: jeder Block wird zu einem Bild
    let mut render = |blocks: &[String]| blocks.iter().map(|_| Some(png())).collect::<Vec<_>>();
    let result = export_docx(
        doc,
        &DocxSources {
            settings,
            custom_preamble: None,
            bibliography: bib,
            options: DocxExportOptions::default(),
        },
        &mut load,
        &mut render,
    )
    .expect("Export");
    (result.bytes, result.warnings)
}

fn reimport(bytes: &[u8]) -> Imported {
    let mut images = Vec::new();
    let mut sink = |image: &DocxImage| {
        let path = format!("Abbildungen/{}.{}", image.stem, image.extension);
        images.push(path.clone());
        Ok(path)
    };
    let result = import_docx(bytes, &mut sink).expect("Rückimport");
    Imported {
        doc: result.doc,
        settings: result.settings_patch,
        warnings: result.warnings,
        images,
    }
}

fn count(value: &Value, kind: &str) -> usize {
    let own = usize::from(value.get("type").and_then(Value::as_str) == Some(kind));
    own + value
        .get("content")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| count(item, kind)).sum())
        .unwrap_or(0)
}

fn xml_parts_are_well_formed(bytes: &[u8]) {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("ZIP");
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).expect("Eintrag");
        let name = file.name().to_string();
        if !(name.ends_with(".xml") || name.ends_with(".rels")) {
            continue;
        }
        let mut text = String::new();
        std::io::Read::read_to_string(&mut file, &mut text).expect("UTF-8");
        roxmltree::Document::parse(&text).unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}

/// Vollständiges Testdokument → .docx → zurück: Struktur bleibt, bekannte Verluste dokumentiert
/// (Titelseite, TikZ, Unterabbildungen, eigene Umgebungen werden Bilder).
#[test]
fn full_document_exports_to_word_and_back() {
    let doc: Value = serde_json::from_str(
        &std::fs::read_to_string(fixtures().join("../full-document.json")).expect("Fixture"),
    )
    .expect("JSON");
    let settings = DocumentSettings::default();
    let (bytes, warnings) = to_docx(&doc, &settings, None);
    xml_parts_are_well_formed(&bytes);
    let back = reimport(&bytes);
    for kind in [
        "heading",
        "table",
        "mathBlock",
        "footnote",
        "orderedList",
        "bulletList",
        "codeBlock",
    ] {
        assert_eq!(
            count(&back.doc, kind) > 0,
            count(&doc, kind) > 0,
            "{kind}: {} vorher, {} nachher (Hinweise: {warnings:?})",
            count(&doc, kind),
            count(&back.doc, kind)
        );
    }
    assert_eq!(count(&back.doc, "heading"), count(&doc, "heading"));
    assert_eq!(count(&back.doc, "table"), count(&doc, "table"));
    assert_eq!(count(&back.doc, "footnote"), count(&doc, "footnote"));
    assert!(count(&back.doc, "citation") >= count(&doc, "citation"));
    assert!(count(&back.doc, "directoryBlock") > 0);
    exports_as_latex(&back);
}

/// Word → VisuTeX → Word → VisuTeX: der zweite Import gleicht dem ersten.
#[test]
fn word_fixtures_survive_export_and_reimport() {
    for case in [
        "ueberschriften-listen",
        "tabellen",
        "formeln",
        "fussnoten",
        "kommentare-aenderungen",
        "felder",
        "bilder",
    ] {
        let first = import_case(case);
        let mut settings = serde_json::to_value(DocumentSettings::default()).expect("JSON");
        merge_json(&mut settings, &first.settings);
        let settings = DocumentSettings::from_value(&settings);
        let (bytes, _) = to_docx(&first.doc, &settings, None);
        xml_parts_are_well_formed(&bytes);
        let second = reimport(&bytes);
        let (a, b) = (
            serde_json::to_string_pretty(&first.doc).expect("JSON"),
            serde_json::to_string_pretty(&second.doc).expect("JSON"),
        );
        if a != b {
            let diff: Vec<String> = a
                .lines()
                .zip(b.lines())
                .enumerate()
                .filter(|(_, (x, y))| x != y)
                .take(8)
                .map(|(line, (x, y))| format!("{line}: {x}  ⇒  {y}"))
                .collect();
            panic!(
                "{case}: Rückimport weicht ab:
{}",
                diff.join(
                    "
"
                )
            );
        }
    }
}
