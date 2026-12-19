//! Cursor-Sync (K2): Blockzeilen im angezeigten Code, Code ↔ Block-Umrechnung und Zeitmessung.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Instant;
use visutex_lib::core::cursor::{locate_for_document, to_block, to_code};
use visutex_lib::core::export::{export_document, ExportOptions};
use visutex_lib::core::import::import_latex;
use visutex_lib::core::settings::DocumentSettings;

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn options(settings: &DocumentSettings) -> ExportOptions<'_> {
    ExportOptions {
        settings,
        custom_preamble: None,
        addon_preamble: &[],
    }
}

#[test]
fn full_document_block_start_maps_back_to_block() {
    let path = manifest().join("../tests/fixtures/full-document.json");
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(path).expect("Fixture lesbar"))
        .expect("gültiges JSON");
    let settings = DocumentSettings::default();
    let exported = export_document(&doc, &options(&settings));
    let mut with_code = 0;
    for (index, range) in exported.block_lines.iter().enumerate() {
        if range[0] == 0 {
            continue;
        }
        with_code += 1;
        let cursor = to_block(&exported.latex, &exported.block_lines, range[0], 1)
            .unwrap_or_else(|| panic!("Block {index} ohne Ergebnis"));
        assert_eq!(
            cursor.block, index,
            "Zeile {} gehört zu Block {index}",
            range[0]
        );
        assert!(cursor.inside);
    }
    assert!(with_code > 10, "zu wenige Blöcke mit Code: {with_code}");
}

fn foreign_files() -> Vec<PathBuf> {
    let dir = manifest().join("../tests/fixtures/fremd");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|e| e == "tex"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

#[test]
fn foreign_documents_blocks_are_located_in_original_code() {
    let settings = DocumentSettings::default();
    let mut total = 0usize;
    let mut found = 0usize;
    for path in foreign_files() {
        let source = String::from_utf8_lossy(&std::fs::read(&path).expect("lesbar")).to_string();
        if !source.contains("\\documentclass") {
            continue;
        }
        let imported = import_latex(&source, &settings);
        let custom = imported.preamble.clone();
        let export_options = ExportOptions {
            settings: &settings,
            custom_preamble: custom.as_deref(),
            addon_preamble: &[],
        };
        let lines = locate_for_document(&imported.doc, &export_options, &source);
        let exported = export_document(&imported.doc, &export_options);
        let mut last = 0u32;
        let mut file_found = 0usize;
        for range in lines.iter().filter(|range| range[0] > 0) {
            assert!(
                range[0] >= last,
                "{}: Bereiche nicht monoton",
                path.display()
            );
            assert!(range[1] >= range[0]);
            last = range[1];
            file_found += 1;
        }
        let file_total = exported.block_lines.iter().filter(|r| r[0] > 0).count();
        eprintln!(
            "K2: {}: {file_found} von {file_total} Blöcken geortet",
            path.display()
        );
        found += file_found;
        total += file_total;
    }
    assert!(total > 0);
    let share = found as f64 / total as f64;
    eprintln!(
        "K2: {found} von {total} Blöcken im Originalcode geortet ({:.0} %)",
        share * 100.0
    );
    assert!(
        share >= 0.95,
        "nur {:.0} % der Blöcke geortet",
        share * 100.0
    );
}

#[test]
fn round_trip_inside_paragraph() {
    let doc = json!({"type":"doc","content":[
        {"type":"paragraph","content":[
            {"type":"text","text":"Der schnelle braune Fuchs springt "},
            {"type":"text","text":"über","marks":[{"type":"bold"}]},
            {"type":"text","text":" den faulen Hund und läuft weiter."}]},
        {"type":"paragraph","content":[{"type":"text","text":"Zweiter Absatz mit anderem Inhalt."}]}
    ]});
    let settings = DocumentSettings::default();
    let exported = export_document(&doc, &options(&settings));
    let lines = locate_for_document(&doc, &options(&settings), &exported.latex);
    assert_eq!(lines, exported.block_lines);
    let line_no = lines[0][0];
    let text = exported
        .latex
        .lines()
        .nth(line_no as usize - 1)
        .expect("Zeile");
    let column = text.find("faulen").expect("Text") as u32 + 1;
    let block = to_block(&exported.latex, &lines, line_no, column).expect("Block");
    assert_eq!(block.block, 0);
    let back = to_code(&exported.latex, &lines, block.block, &block.hint);
    assert_eq!(back.line, line_no);
    assert!(
        back.column.abs_diff(column) <= 2,
        "{} vs {column}",
        back.column
    );
}

/// Synthetisches Dokument von etwa 100 Seiten (Überschriften und lange Absätze).
fn big_document(paragraphs: usize) -> Value {
    let words = "Lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua";
    let mut content = Vec::new();
    for index in 0..paragraphs {
        if index % 25 == 0 {
            content.push(json!({"type":"heading","attrs":{"level":1},"content":[
                {"type":"text","text":format!("Kapitel {}", index / 25 + 1)}]}));
        }
        let text = format!("{words} {words} Absatz Nummer {index}. {words}");
        content.push(json!({"type":"paragraph","content":[{"type":"text","text":text}]}));
    }
    json!({"type":"doc","content":content})
}

#[test]
fn timing_for_100_pages() {
    let doc = big_document(1000);
    let settings = DocumentSettings::default();
    let exported = export_document(&doc, &options(&settings));
    let lines = exported.latex.lines().count();
    let hint_block = exported
        .block_lines
        .iter()
        .position(|range| {
            range[0] > 0
                && exported
                    .latex
                    .lines()
                    .nth(range[0] as usize - 1)
                    .is_some_and(|line| line.contains("Nummer 700."))
        })
        .expect("Block 700");
    let range = exported.block_lines[hint_block];
    let text = exported
        .latex
        .lines()
        .nth(range[0] as usize - 1)
        .expect("Zeile")
        .to_string();
    let column = text.find("Nummer").expect("Text") as u32 + 1;

    let start = Instant::now();
    let located = locate_for_document(&doc, &options(&settings), &exported.latex);
    let locate_ms = start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(located, exported.block_lines);

    let start = Instant::now();
    let block = to_block(&exported.latex, &located, range[0], column).expect("Block");
    let to_block_ms = start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(block.block, hint_block);

    let start = Instant::now();
    let back = to_code(&exported.latex, &located, block.block, &block.hint);
    let to_code_ms = start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(back.line, range[0]);

    eprintln!(
        "K2-Zeit ({lines} Zeilen, {} Blöcke, {}): orten inkl. Export {locate_ms:.1} ms, to_block {to_block_ms:.2} ms, to_code {to_code_ms:.2} ms",
        located.len(),
        if cfg!(debug_assertions) { "Debug-Build" } else { "Release-Build" },
    );
    assert!(to_block_ms + to_code_ms < 500.0, "Umrechnung zu langsam");
}
