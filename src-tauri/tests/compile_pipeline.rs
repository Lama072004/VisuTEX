//! Ende-zu-Ende: Volltest-Dokument → LaTeX → Tectonic → PDF → PNG (hayro).
//!
//! Braucht ein TeX-Bundle: entweder `resources/tex-bundle.zip` oder das
//! Tectonic-Standard-Bundle (Internet bzw. lokaler Cache). Deshalb `#[ignore]`:
//! `cargo test --test compile_pipeline -- --ignored --nocapture`

use std::path::PathBuf;
use std::time::Instant;
use visutex_lib::compile::{compile, CompileRequest};
use visutex_lib::core::export::{export_document, ExportOptions};
use visutex_lib::core::settings::DocumentSettings;
use visutex_lib::texbundle::BundleConfig;

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn bundle() -> BundleConfig {
    let embedded = manifest().join("resources").join("tex-bundle.zip");
    BundleConfig {
        embedded_zip: embedded.is_file().then_some(embedded),
        allow_online: false,
        cache_dir: manifest().join("target").join("visutex-cache"),
        online_cache: None,
    }
}

/// Ausgabeordner ohne Leeren (mehrere Dateien eines Tests).
fn project_dir_keep(name: &str) -> PathBuf {
    let root = manifest().join("target").join(name);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn project_dir(name: &str) -> PathBuf {
    let root = manifest().join("target").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::copy(
        manifest().join("../tests/fixtures/literatur.bib"),
        root.join("literatur.bib"),
    )
    .unwrap();
    root
}

#[test]
#[ignore]
fn full_document_compiles_and_renders() {
    let fixture: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(manifest().join("../tests/fixtures/full-document.json")).unwrap(),
    )
    .unwrap();
    let settings = DocumentSettings::from_value(&serde_json::json!({
        "bibliography": { "file": "literatur.bib", "style": "ieee" },
        "headerFooter": { "enabled": true, "footerCenter": "Seite {seite} von {seiten}" }
    }));
    let exported = export_document(
        &fixture,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &["\\usepackage{siunitx}".to_string()],
        },
    );
    let root = project_dir("visutex-pipeline");
    visutex_lib::files::write_assets(&root, &exported.assets).unwrap();
    let latex = format!(
        "{}{}",
        visutex_lib::fonts::hint_prefix(&exported.latex),
        exported.latex
    );
    let started = Instant::now();
    let output = compile(
        CompileRequest {
            latex,
            project_root: Some(root),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |note| eprintln!("  {note}"),
    )
    .unwrap_or_else(|failure| {
        panic!(
            "{}\n{:?}\n{}",
            failure.message,
            failure.messages,
            failure
                .log
                .lines()
                .rev()
                .take(40)
                .collect::<Vec<_>>()
                .join("\n")
        )
    });
    eprintln!("Kompiliert in {:.1} s", started.elapsed().as_secs_f32());
    for message in &output.messages {
        eprintln!(
            "  {:?} {:?}: {}",
            message.severity, message.line, message.message
        );
    }
    assert!(output
        .messages
        .iter()
        .all(|message| message.severity != "error"));
    let stored = visutex_lib::pdf::load(output.pdf).unwrap();
    assert!(stored.pages.len() >= 8, "Seiten: {}", stored.pages.len());
    let started = Instant::now();
    let png = visutex_lib::pdf::render_page_png(&stored, 0, 1.5).unwrap();
    eprintln!(
        "Seite 1 gerendert in {:.2} s ({} KB)",
        started.elapsed().as_secs_f32(),
        png.len() / 1024
    );
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
}

#[test]
#[ignore]
fn all_templates_compile() {
    for template in visutex_lib::templates::list() {
        let project = visutex_lib::templates::build(&template.id).unwrap();
        let exported = export_document(
            &project.document,
            &ExportOptions {
                settings: &project.settings,
                custom_preamble: None,
                addon_preamble: &[],
            },
        );
        let root = project_dir(&format!("visutex-template-{}", template.id));
        std::fs::write(root.join("literatur.bib"), "% leer\n").unwrap();
        let latex = format!(
            "{}{}",
            visutex_lib::fonts::hint_prefix(&exported.latex),
            exported.latex
        );
        let started = Instant::now();
        match compile(
            CompileRequest {
                latex,
                project_root: Some(root),
                extra_search_paths: Vec::new(),
            },
            &bundle(),
            &mut |_| {},
        ) {
            Ok(output) => eprintln!(
                "{}: ok in {:.1} s, {} Meldungen",
                template.id,
                started.elapsed().as_secs_f32(),
                output.messages.len()
            ),
            Err(failure) => panic!(
                "{}: {}\n{:?}",
                template.id, failure.message, failure.messages
            ),
        }
    }
}

/// Wie `render_tikz` in der App: Standalone-Dokument ohne fontspec (Computer Modern
/// in mehreren Größen, z. B. Indizes in Schaltplan-Beschriftungen).
#[test]
#[ignore]
fn tikz_preview_compiles_and_renders() {
    let latex = "\\documentclass[border=4pt]{standalone}\n\\usepackage{amsmath,amssymb}\n\\usepackage{tikz}\n\\usetikzlibrary{arrows.meta,positioning,calc,shapes.geometric}\n\\usepackage[european]{circuitikz}\n\\begin{document}\n\\begin{circuitikz}\n\\draw (0,0) to[V, v=$U_0$] (0,3) to[R, l=$R_1$] (3,3) to[C, l=$C_{2}$, v=$u_a$] (3,0) -- (0,0);\n\\end{circuitikz}\n\\end{document}\n";
    let output = compile(
        CompileRequest {
            latex: latex.into(),
            project_root: None,
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
    )
    .unwrap_or_else(|failure| panic!("{}\n{}", failure.message, failure.log));
    let stored = visutex_lib::pdf::load(output.pdf).unwrap();
    let png = visutex_lib::pdf::render_page_png(&stored, 0, 2.5).unwrap();
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
    // Vorschau als Vektorgrafik (wie in der App) – und zurück nach PDF (Beamer-Export)
    let view = visutex_lib::pdf::page_view(&stored, 0).unwrap();
    let svg = visutex_lib::pdf::render_page_svg(&stored, 0).unwrap();
    let svg = visutex_lib::pdf::stack_svg(&[(svg, view)], 2.5);
    assert!(
        svg.starts_with("<svg") && svg.contains("<path"),
        "keine Vektorpfade"
    );
    let pdf = visutex_lib::images::svg_to_pdf(svg.as_bytes()).expect("SVG → PDF");
    assert!(pdf.starts_with(b"%PDF"));
}

/// Block-Vorschauen (Roh-LaTeX) als zugeschnittene SVG, auch über mehrere Seiten.
#[test]
#[ignore]
fn block_previews_are_cropped_svg() {
    let preamble = "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\n";
    let long: String = (1..=80).map(|n| format!("Zeile {n}\\par\n")).collect();
    let blocks = vec![
        "\\begin{tabular}{|c|c|}\\hline a & b\\\\\\hline\\end{tabular}".to_string(),
        long,
    ];
    let previews = visutex_lib::preview::render_blocks(preamble, &blocks, None, &[], &bundle());
    assert_eq!(previews.len(), 2);
    for preview in &previews {
        assert!(preview.error.is_none(), "{:?}", preview.error);
        let image = preview.image.as_deref().unwrap();
        assert!(
            image.starts_with("data:image/svg+xml;base64,"),
            "{}",
            &image[..40]
        );
    }
    use base64::Engine;
    let decode = |url: &str| {
        String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(url.trim_start_matches("data:image/svg+xml;base64,"))
                .unwrap(),
        )
        .unwrap()
    };
    // Tabelle: zugeschnitten (deutlich kleiner als eine A4-Seite mit 2 px je pt)
    let table = decode(previews[0].image.as_deref().unwrap());
    let width: f32 = table
        .split("width=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .and_then(|value| value.parse().ok())
        .unwrap();
    assert!(width > 20.0 && width < 400.0, "Breite {width}");
    // Langer Block: zwei Seiten untereinander mit eindeutigen IDs
    let long = decode(previews[1].image.as_deref().unwrap());
    assert!(long.matches("<svg").count() >= 3, "mehrere Seiten erwartet");
    assert!(long.contains("id=\"v1-"));
}

#[test]
#[ignore]
fn reports_errors_with_line_numbers() {
    // Wie TeXstudio/Overleaf: PDF trotz Fehler, Fehler mit Zeilennummer gemeldet.
    let latex =
        "\\documentclass{article}\n\\begin{document}\nText\n\\undefinedmacro\n\\end{document}\n";
    let output = compile(
        CompileRequest {
            latex: latex.into(),
            project_root: None,
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
    )
    .unwrap_or_else(|failure| panic!("PDF erwartet: {}", failure.message));
    assert!(output
        .messages
        .iter()
        .any(|message| message.severity == "error" && message.line == Some(4)));
    // Fehlende Pakete werden gemeldet (die App bietet das Nachladen an).
    let missing = match compile(
        CompileRequest {
            latex: "\\documentclass{article}\n\\usepackage{gibtesnichtvisutex}\n\\begin{document}x\\end{document}\n".into(),
            project_root: None,
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
    ) {
        Ok(output) => output.missing_files,
        Err(failure) => failure.missing_files,
    };
    assert_eq!(missing, vec!["gibtesnichtvisutex.sty".to_string()]);
}

#[test]
#[ignore]
fn slides_compile_and_render() {
    // Folien-Editor: Beamer-Export mit Text, Listen, Formen, Pfeil, Formel, PNG und SVG.
    let source = std::fs::read_to_string(manifest().join("../tests/fixtures/slides.json")).unwrap();
    let mut deck = visutex_lib::core::slides::parse_deck(&source).unwrap();
    // Folienmaster: festes Element und Fußzeile als Makro je Layout
    deck.layouts = serde_json::from_value(serde_json::json!([{
        "id": "master", "name": "Mit Fußzeile",
        "fixed": [
            { "id": "bar", "kind": "shape", "x": 0, "y": 0, "w": 160, "h": 3, "fill": "#2563eb" },
            { "id": "logo", "kind": "text", "x": 120, "y": 4, "w": 36, "h": 8, "fontSize": 9,
              "content": { "type": "doc", "content": [{ "type": "paragraph",
                "content": [{ "type": "text", "text": "Institut für Testfälle" }] }] } }
        ],
        "footer": { "number": true, "date": true, "text": "VisuTeX & Co." }
    }]))
    .unwrap();
    for slide in &mut deck.slides {
        slide.layout = "master".into();
    }
    // Diagramm (pgfplots), Schaltung und Tabelle auf der zweiten Folie
    let chart = visutex_lib::core::chart::to_latex(&visutex_lib::core::chart::Chart {
        kind: "bar".into(),
        data: vec![
            vec!["x".into(), "Werte".into()],
            vec!["A".into(), "3".into()],
            vec!["B".into(), "5".into()],
        ],
        ..Default::default()
    })
    .unwrap();
    let extra: Vec<visutex_lib::core::slides::SlideElement> = serde_json::from_value(serde_json::json!([
        { "id": "diagramm", "kind": "tikz", "x": 6, "y": 56, "w": 45, "h": 28, "code": chart },
        { "id": "schaltung", "kind": "tikz", "x": 56, "y": 70, "w": 30, "h": 12, "environment": "circuitikz",
          "code": "\\draw (0,0) to[R, l=$R_1$] (3,0);" },
        { "id": "tabelle", "kind": "table", "x": 92, "y": 48, "w": 62, "h": 20, "fontSize": 11, "header": true,
          "cells": [["Größe", "Wert"], ["U & I", "5 %"], ["R_1", "100 Ω"]] }
    ]))
    .unwrap();
    deck.slides[1].elements.extend(extra);
    let exported = visutex_lib::core::slides::deck_to_latex(&deck);
    assert!(exported.latex.contains("\\newcommand{\\vtxlayouta}"));
    assert!(exported.warnings.is_empty(), "{:?}", exported.warnings);
    assert_eq!(exported.assets.len(), 2);
    let root = project_dir("visutex-slides");
    visutex_lib::files::write_assets(&root, &exported.assets).unwrap();
    std::fs::write(root.join("folien.tex"), &exported.latex).unwrap();
    let started = Instant::now();
    let output = compile(
        CompileRequest {
            latex: exported.latex.clone(),
            project_root: Some(root.clone()),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
    )
    .unwrap_or_else(|failure| {
        panic!(
            "{}\n{:?}\n{}",
            failure.message, failure.missing_files, failure.log
        )
    });
    eprintln!(
        "Folien kompiliert in {:.1} s",
        started.elapsed().as_secs_f32()
    );
    let errors: Vec<_> = output
        .messages
        .iter()
        .filter(|message| message.severity == "error")
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(
        output.missing_files.is_empty(),
        "{:?}",
        output.missing_files
    );
    let stored = visutex_lib::pdf::load(output.pdf).unwrap();
    assert_eq!(stored.pages.len(), 3);
    for page in 0..3 {
        let png = visutex_lib::pdf::render_page_png(&stored, page, 2.0).unwrap();
        std::fs::write(root.join(format!("folie-{}.png", page + 1)), png).unwrap();
    }
    eprintln!("Vorschau: {}", root.display());

    // Handzettel: 4 Folien je Seite auf einem A4-Blatt, mit Notizen je eine Notizseite mehr
    let build = |per_page: u8, notes: bool| {
        let work = root.join(format!("handzettel-{per_page}-{notes}"));
        let pdf = visutex_lib::handout::build(&deck, per_page, notes, &work, Vec::new(), &bundle())
            .unwrap_or_else(|error| panic!("{error}"));
        visutex_lib::pdf::load(pdf).unwrap()
    };
    let sheet = build(4, false);
    assert_eq!(sheet.pages.len(), 1);
    let png = visutex_lib::pdf::render_page_png(&sheet, 0, 1.5).unwrap();
    std::fs::write(root.join("handzettel.png"), png).unwrap();
    assert!(build(1, true).pages.len() > 3);
}

#[test]
#[ignore]
fn all_document_languages_compile() {
    // Jede Dokumentsprache (babel, Silbentrennung, csquotes, siunitx) mit dem Bundle.
    let fixture: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(manifest().join("../tests/fixtures/full-document.json")).unwrap(),
    )
    .unwrap();
    let root = project_dir("visutex-sprachen");
    let mut failures = Vec::new();
    for language in visutex_lib::core::languages::all() {
        let settings = DocumentSettings::from_value(&serde_json::json!({
            "documentClass": "article",
            "language": language.id,
            "bibliography": { "file": "literatur.bib", "style": "ieee" }
        }));
        let exported = export_document(
            &fixture,
            &ExportOptions {
                settings: &settings,
                custom_preamble: None,
                addon_preamble: &["\\usepackage{siunitx}".to_string()],
            },
        );
        visutex_lib::files::write_assets(&root, &exported.assets).unwrap();
        let result = compile(
            CompileRequest {
                latex: exported.latex,
                project_root: Some(root.clone()),
                extra_search_paths: Vec::new(),
            },
            &bundle(),
            &mut |_| {},
        );
        let problem = match result {
            Ok(output) => output
                .messages
                .iter()
                .find(|message| message.severity == "error")
                .map(|message| message.message.clone())
                .or_else(|| {
                    (!output.missing_files.is_empty())
                        .then(|| format!("fehlt: {:?}", output.missing_files))
                }),
            Err(failure) => Some(failure.message),
        };
        eprintln!("{}: {}", language.id, problem.as_deref().unwrap_or("ok"));
        if let Some(problem) = problem {
            failures.push(format!("{}: {problem}", language.id));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// PDF/A-Dokumente (`\DocumentMetadata`, LaTeX ab 2022) kompilieren auch mit der
/// eingebauten Engine: die Zeile wird zeilengenau ausgeblendet (mit Hinweis).
#[test]
#[ignore]
fn pdfa_document_metadata_compiles() {
    let latex = std::fs::read_to_string(manifest().join("../tests/fixtures/pdfa.tex")).unwrap();
    let output = compile(
        CompileRequest {
            latex,
            project_root: Some(project_dir("visutex-pdfa")),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |note| eprintln!("  {note}"),
    )
    .unwrap_or_else(|failure| panic!("{}\n{:?}", failure.message, failure.messages));
    let errors: Vec<_> = output
        .messages
        .iter()
        .filter(|message| message.severity == "error")
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(output.pdf.starts_with(b"%PDF"));
}

#[test]
#[ignore]
fn german_ieee_bibliography_style_compiles() {
    let root = project_dir("visutex-ieee-de");
    std::fs::write(
        root.join("literatur.bib"),
        r#"@article{mueller2020,
  author = {Anna Müller and Bernd Schmidt and Carla Weber},
  title = {Strömungsmessung in Rohrleitungen},
  journal = {Technische Mechanik},
  volume = {40},
  number = {3},
  pages = {120--135},
  month = mar,
  year = {2020}
}
@book{knuth1984,
  author = {Donald E. Knuth},
  title = {The {\TeX}book},
  publisher = {Addison-Wesley},
  edition = {2},
  year = {1984}
}
@inproceedings{lee2019,
  author = {Lee, Kim and Park, Jin},
  title = {Valve sizing revisited},
  booktitle = {Proceedings of the Fluid Conference},
  editor = {Tom Brown},
  pages = {7--9},
  year = {2019}
}
@phdthesis{huber2018,
  author = {Huber, Max},
  title = {Regelventile},
  school = {TU Wien},
  year = {2018}
}
"#,
    )
    .unwrap();
    let latex = r"\documentclass{scrartcl}
\usepackage[ngerman]{babel}
\usepackage[numbers,sort&compress]{natbib}
\begin{document}
Siehe \cite{mueller2020,knuth1984,lee2019,huber2018}.
\bibliographystyle{visutex-ieee-de}
\bibliography{literatur}
\end{document}
";
    let output = compile(
        CompileRequest {
            latex: latex.into(),
            project_root: Some(root.clone()),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |note| eprintln!("  {note}"),
    )
    .unwrap_or_else(|failure| panic!("{}\n{:?}", failure.message, failure.messages));
    for message in &output.messages {
        eprintln!("  {:?}: {}", message.severity, message.message);
    }
    assert!(output
        .messages
        .iter()
        .all(|message| message.severity != "error" && !message.message.contains("couldn't open")));
    // Zitate aufgelöst (BibTeX lief mit dem eingebetteten Stil)
    assert!(
        output.aux.contains(r"\bibcite{mueller2020}"),
        "{}",
        output.aux
    );
    let stored = visutex_lib::pdf::load(output.pdf).unwrap();
    let png = visutex_lib::pdf::render_page_png(&stored, 0, 1.5).unwrap();
    std::fs::write(root.join("seite1.png"), png).unwrap();
}

/// Das Beispiel-Add-on aus `docs/ADDONS.md`: Vorlage mit Add-on-Präambel und eigenem Paket
/// (über den zusätzlichen Suchpfad) kompiliert fehlerfrei.
#[test]
#[ignore]
fn example_addon_template_compiles() {
    let addon = manifest().join("../docs/addon-beispiel/hinweisboxen");
    let manifest_text = std::fs::read_to_string(addon.join("addon.json")).unwrap();
    let addon_manifest = visutex_lib::core::addon::parse_manifest(&manifest_text).unwrap();
    let template = std::fs::read_to_string(addon.join(&addon_manifest.templates[0].file)).unwrap();
    let loaded = visutex_lib::core::project::parse_project(&template).unwrap();
    let exported = export_document(
        &loaded.project.document,
        &ExportOptions {
            settings: &loaded.project.settings,
            custom_preamble: None,
            addon_preamble: &addon_manifest.preamble,
        },
    );
    assert!(exported.latex.contains(r"\usepackage{hinweisboxen}"));
    assert!(exported.latex.contains(r"\warnung{"));
    let output = compile(
        CompileRequest {
            latex: exported.latex,
            project_root: Some(project_dir("visutex-addon-beispiel")),
            extra_search_paths: vec![addon.join("tex")],
        },
        &bundle(),
        &mut |note| eprintln!("  {note}"),
    )
    .unwrap_or_else(|failure| panic!("{}\n{:?}", failure.message, failure.messages));
    assert!(output
        .messages
        .iter()
        .all(|message| message.severity != "error"));
    let stored = visutex_lib::pdf::load(output.pdf).unwrap();
    assert_eq!(stored.pages.len(), 1);
}

/// SyncTeX: Hin- und Rückweg zwischen Blockzeilen des Exports und PDF-Positionen.
#[test]
#[ignore]
fn synctex_maps_blocks_to_pdf_and_back() {
    let settings = DocumentSettings::from_value(&serde_json::json!({ "documentClass": "article" }));
    let paragraph = |text: &str| serde_json::json!({ "type": "paragraph", "content": [{ "type": "text", "text": text }] });
    let long = "Dies ist ein Absatz mit genug Text, damit er über mehrere Zeilen läuft. ".repeat(6);
    let doc = serde_json::json!({ "type": "doc", "content": [
        paragraph("Erster Absatz oben auf der Seite."),
        paragraph(&long),
        { "type": "pageBreak", "attrs": { "breakType": "page" } },
        paragraph("Absatz auf Seite zwei."),
    ]});
    let exported = export_document(
        &doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &[],
        },
    );
    let output = compile(
        CompileRequest {
            latex: exported.latex.clone(),
            project_root: Some(project_dir("visutex-synctex")),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
    )
    .unwrap_or_else(|failure| panic!("{}\n{:?}", failure.message, failure.messages));
    let text = output.synctex.as_deref().expect("SyncTeX-Datei fehlt");
    let sync = visutex_lib::core::synctex::parse(text);
    assert_eq!(sync.page_count(), 2);
    let stored = visutex_lib::pdf::load(output.pdf).unwrap();
    let page = &stored.pages[0];
    let left_margin = 25.0 * 72.0 / 25.4;

    // Editor → PDF: erster Absatz oben auf Seite 1, am linken Rand (Einzug höchstens ~1 cm)
    let first = exported.block_lines[0];
    let point = sync.pdf_for_line(first[0]).expect("Zeile im PDF");
    eprintln!("Absatz 1: {point:?}, Seite {}×{}", page.width, page.height);
    assert_eq!(point.page, 0);
    assert!(
        point.x > left_margin - 3.0 && point.x < left_margin + 30.0,
        "x = {}",
        point.x
    );
    assert!(point.y > 50.0 && point.y < 200.0, "y = {}", point.y);
    // Absatz nach dem Seitenumbruch auf Seite 2
    assert_eq!(
        sync.pdf_for_line(exported.block_lines[3][0]).unwrap().page,
        1
    );

    // PDF → Editor: Klick in die Mitte des langen Absatzes trifft dessen Zeilen (TeX verbucht
    // Absätze auf der beendenden Zeile – höchstens eine Zeile hinter dem Block)
    let second = exported.block_lines[1];
    let start = sync.pdf_for_line(second[0]).unwrap();
    let line = sync
        .line_at(0, page.width / 2.0, start.y + start.height + 14.0)
        .expect("Quelltextzeile");
    eprintln!("Klick → Zeile {line}, Absatz 2 = {second:?}");
    assert!(
        line >= second[0] && line <= second[1] + 1,
        "{line} nicht in {second:?}"
    );
    // zwischen den Zeilen geklickt – trotzdem dieser Absatz, nicht die Seiten-Box
    let between = sync
        .line_at(0, page.width / 2.0, start.y + start.height + 3.0)
        .unwrap();
    assert!(
        between >= second[0] && between <= second[1] + 1,
        "{between}"
    );
}

/// Diagramme aus Daten: alle Arten kompilieren mit der eingebauten Engine (pgfplots aus dem Bundle).
#[test]
#[ignore]
fn charts_compile_in_document() {
    use visutex_lib::core::chart::{parse_table, to_latex, Chart};
    let data = parse_table("Monat\tUmsatz\tKosten\nJan\t10,5\t7\nFeb\t12\t8,25\nMär\t9\t6,5");
    let numeric = parse_table("t in s;U in V\n0;0\n0,5;2,5\n1;4\n1,5;4,6");
    let mut content = Vec::new();
    for (kind, table) in [
        ("line", &numeric),
        ("bar", &data),
        ("barh", &data),
        ("scatter", &numeric),
        ("area", &data),
        ("pie", &data),
    ] {
        let chart = Chart {
            kind: kind.into(),
            title: format!("Diagramm {kind} & Test"),
            data: table.clone(),
            stacked: kind == "bar",
            ..Chart::default()
        };
        let code = to_latex(&chart).unwrap_or_else(|error| panic!("{kind}: {error}"));
        content.push(serde_json::json!({ "type": "tikzBlock", "attrs": { "code": code, "environment": "tikzpicture", "caption": format!("Art {kind}") } }));
    }
    let doc = serde_json::json!({ "type": "doc", "content": content });
    let settings = DocumentSettings::from_value(&serde_json::json!({ "documentClass": "article" }));
    let exported = export_document(
        &doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &[],
        },
    );
    assert!(exported.latex.contains(r"\usepackage{pgfplots}"));
    let output = compile(
        CompileRequest {
            latex: exported.latex,
            project_root: Some(project_dir("visutex-charts")),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
    )
    .unwrap_or_else(|failure| panic!("{}\n{:?}", failure.message, failure.messages));
    let errors: Vec<_> = output
        .messages
        .iter()
        .filter(|message| message.severity == "error")
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let stored = visutex_lib::pdf::load(output.pdf).unwrap();
    for page in 0..stored.pages.len() {
        std::fs::write(
            project_dir_keep("visutex-charts-pdf").join(format!("diagramme-{page}.png")),
            visutex_lib::pdf::render_page_png(&stored, page, 1.0).unwrap(),
        )
        .unwrap();
    }
    eprintln!("{} Seiten", stored.pages.len());
}

/// Misst die SVG-Größe einer Seite mit viel Fließtext (Glyphen-Wiederverwendung).
#[test]
#[ignore]
fn svg_size_of_text_page() {
    let body = "Dies ist ein Beispieltext mit vielen verschiedenen Zeichen, Zahlen 0123456789 und Umlauten äöü. ".repeat(45);
    let latex =
        format!("\\documentclass{{article}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n");
    let output = compile(
        CompileRequest {
            latex,
            project_root: None,
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
    )
    .unwrap_or_else(|failure| panic!("{}\n{}", failure.message, failure.log));
    let stored = visutex_lib::pdf::load(output.pdf).unwrap();
    let svg = visutex_lib::pdf::render_page_svg_white(&stored, 0).unwrap();
    eprintln!(
        "SVG: {} Bytes, <path: {}, <use: {}",
        svg.len(),
        svg.matches("<path").count(),
        svg.matches("<use").count()
    );
}

/// K4: jede Datei in `tests/fixtures/fehler/` erzeugt die in der ersten Zeile erwartete Art
/// (`% erwartet: <kind> <zeile> <spalte>`); Zeile stimmt, wenn der Log sie nennt, Datei = Hauptdokument.
#[test]
#[ignore]
fn error_fixtures_are_classified() {
    let dir = manifest().join("../tests/fixtures/fehler");
    let mut checked = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("tex") {
            continue;
        }
        let latex = std::fs::read_to_string(&path).unwrap();
        let expected: Vec<&str> = latex
            .lines()
            .next()
            .unwrap()
            .trim_start_matches("% erwartet:")
            .split_whitespace()
            .collect();
        let (kind, line) = (expected[0], expected[1].parse::<u32>().unwrap());
        let column = expected[2];
        let mut messages = match compile(
            CompileRequest {
                latex: latex.clone(),
                project_root: None,
                extra_search_paths: Vec::new(),
            },
            &bundle(),
            &mut |_| {},
        ) {
            Ok(output) => {
                if std::env::var("K4_LOG").is_ok() {
                    eprintln!("{}", output.log);
                }
                output.messages
            }
            Err(failure) => failure.messages,
        };
        visutex_lib::core::texlog::locate_columns(&mut messages, &latex, &latex);
        let found = messages
            .iter()
            .find(|m| m.kind.as_deref() == Some(kind))
            .unwrap_or_else(|| panic!("{}: Art {kind} fehlt in {messages:?}", path.display()));
        assert!(
            found.file.is_none(),
            "{}: Datei {:?}",
            path.display(),
            found.file
        );
        if let (Some(actual), true) = (found.line, line > 0) {
            assert_eq!(actual, line, "{}: Zeile", path.display());
        }
        eprintln!(
            "{}: {kind} Zeile {:?} Spalte {:?} (erwartet {column})",
            path.display(),
            found.line,
            found.column
        );
        if let Ok(expected) = column.parse::<u32>() {
            if expected > 0 {
                let actual = found.column.expect("Spalte erwartet");
                assert!(
                    actual.abs_diff(expected) <= 1,
                    "{}: Spalte {actual}",
                    path.display()
                );
            }
        }
        checked += 1;
    }
    assert!(checked >= 12, "nur {checked} Fixtures");
}

/// R3-1: Zweiter Lauf mit den Hilfsdateien des ersten = genau ein TeX-Lauf, PDF gleich,
/// Projektordner unverändert.
#[test]
#[ignore]
fn second_compile_uses_one_tex_pass_with_same_pdf() {
    let fixture: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(manifest().join("../tests/fixtures/full-document.json")).unwrap(),
    )
    .unwrap();
    let settings = DocumentSettings::from_value(&serde_json::json!({
        "bibliography": { "file": "literatur.bib", "style": "ieee" },
        "headerFooter": { "enabled": true, "footerCenter": "Seite {seite} von {seiten}" }
    }));
    let exported = export_document(
        &fixture,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &["\\usepackage{siunitx}".to_string()],
        },
    );
    let root = project_dir("visutex-aux-reuse");
    visutex_lib::files::write_assets(&root, &exported.assets).unwrap();
    let latex = format!(
        "{}{}",
        visutex_lib::fonts::hint_prefix(&exported.latex),
        exported.latex
    );
    let run = |label: &str| {
        let mut tex_runs = 0usize;
        let started = Instant::now();
        let output = compile(
            CompileRequest {
                latex: latex.clone(),
                project_root: Some(root.clone()),
                extra_search_paths: Vec::new(),
            },
            &bundle(),
            &mut |note| {
                if note.to_lowercase().contains("running tex") {
                    tex_runs += 1;
                }
            },
        )
        .unwrap_or_else(|failure| panic!("{}", failure.message));
        eprintln!(
            "{label}: {:.1} s, {tex_runs} TeX-Läufe",
            started.elapsed().as_secs_f32()
        );
        (output, tex_runs)
    };
    let listing = || {
        let mut entries: Vec<(String, u64)> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| {
                (
                    e.file_name().to_string_lossy().into_owned(),
                    e.metadata().unwrap().len(),
                )
            })
            .collect();
        entries.sort();
        entries
    };
    let (first, first_runs) = run("erster Lauf (ohne Hilfsdateien)");
    assert!(first_runs >= 2, "erster Lauf: {first_runs} TeX-Läufe");
    let before = listing();
    let (second, second_runs) = run("zweiter Lauf (mit Hilfsdateien)");
    assert_eq!(second_runs, 1, "zweiter Lauf: {second_runs} TeX-Läufe");
    assert_eq!(before, listing(), "Projektordner wurde verändert");
    let a = visutex_lib::pdf::load(first.pdf).unwrap();
    let b = visutex_lib::pdf::load(second.pdf).unwrap();
    assert_eq!(a.pages.len(), b.pages.len());
    for page in 0..a.pages.len() {
        assert_eq!(
            visutex_lib::pdf::render_page_png(&a, page, 1.0).unwrap(),
            visutex_lib::pdf::render_page_png(&b, page, 1.0).unwrap(),
            "Seite {} weicht ab",
            page + 1
        );
    }
}

/// R3-1 Messung (am besten mit `--release`): ca. 100 Seiten, erster Lauf (wie bisher) gegen
/// zweiten Lauf mit Hilfsdateien. `R3_REPEAT` = Wiederholungen des Volltest-Dokuments (Standard 12).
#[test]
#[ignore]
fn measure_aux_reuse_large_document() {
    let fixture: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(manifest().join("../tests/fixtures/full-document.json")).unwrap(),
    )
    .unwrap();
    let repeat: usize = std::env::var("R3_REPEAT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(12);
    let blocks = fixture["content"].as_array().cloned().unwrap_or_default();
    let mut content = Vec::new();
    for copy in 0..repeat {
        // Verzeichnisse nur einmal (sonst gehen TeX die \write-Kanäle aus)
        content.extend(
            blocks
                .iter()
                .filter(|block| copy == 0 || block["type"] != "directoryBlock")
                .cloned(),
        );
    }
    let doc = serde_json::json!({ "type": "doc", "content": content });
    let settings = DocumentSettings::from_value(&serde_json::json!({
        "bibliography": { "file": "literatur.bib", "style": "ieee" },
        "headerFooter": { "enabled": true, "footerCenter": "Seite {seite} von {seiten}" }
    }));
    let exported = export_document(
        &doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &["\\usepackage{siunitx}".to_string()],
        },
    );
    let root = project_dir("visutex-aux-large");
    visutex_lib::files::write_assets(&root, &exported.assets).unwrap();
    let latex = format!(
        "{}{}",
        visutex_lib::fonts::hint_prefix(&exported.latex),
        exported.latex
    );
    let mut results = Vec::new();
    for label in [
        "ohne Hilfsdateien (heute)",
        "mit Hilfsdateien",
        "mit Hilfsdateien",
    ] {
        let mut tex_runs = 0usize;
        let started = Instant::now();
        let output = compile(
            CompileRequest {
                latex: latex.clone(),
                project_root: Some(root.clone()),
                extra_search_paths: Vec::new(),
            },
            &bundle(),
            &mut |note| {
                if note.to_lowercase().contains("running tex") {
                    tex_runs += 1;
                }
            },
        )
        .unwrap_or_else(|failure| panic!("{}", failure.message));
        let secs = started.elapsed().as_secs_f32();
        for message in output
            .messages
            .iter()
            .filter(|m| m.severity == "error")
            .take(3)
        {
            eprintln!("  Fehler: {:?} {}", message.line, message.message);
        }
        let pages = visutex_lib::pdf::load(output.pdf).unwrap().pages.len();
        eprintln!("MESSUNG {label}: {secs:.2} s, {tex_runs} TeX-Läufe, {pages} Seiten");
        results.push(secs);
    }
    eprintln!(
        "MESSUNG Faktor: {:.2}",
        results[0] / results[1].min(results[2])
    );
}

// ---------------------------------------------------------------- R3-3 / R3-4 / R3-5

fn large_latex(name: &str, repeat: usize) -> (String, PathBuf) {
    let fixture: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(manifest().join("../tests/fixtures/full-document.json")).unwrap(),
    )
    .unwrap();
    let blocks = fixture["content"].as_array().cloned().unwrap_or_default();
    let mut content = Vec::new();
    for copy in 0..repeat {
        content.extend(
            blocks
                .iter()
                .filter(|block| copy == 0 || block["type"] != "directoryBlock")
                .cloned(),
        );
    }
    let doc = serde_json::json!({ "type": "doc", "content": content });
    let settings = DocumentSettings::from_value(&serde_json::json!({
        "bibliography": { "file": "literatur.bib", "style": "ieee" },
        "headerFooter": { "enabled": true, "footerCenter": "Seite {seite} von {seiten}" }
    }));
    let exported = export_document(
        &doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &["\\usepackage{siunitx}".to_string()],
        },
    );
    let root = project_dir(name);
    visutex_lib::files::write_assets(&root, &exported.assets).unwrap();
    let latex = format!(
        "{}{}",
        visutex_lib::fonts::hint_prefix(&exported.latex),
        exported.latex
    );
    (latex, root)
}

fn timed_compile_doc(latex: &str, root: &PathBuf, label: &str) -> (Vec<u8>, f32) {
    let (pdf, secs, _) = timed_compile_phases(latex, root, label);
    (pdf, secs)
}

/// Wie [`timed_compile_doc`], liefert zusätzlich die Zeit ab „Running xdvipdfmx“ (letzter Lauf).
fn timed_compile_phases(latex: &str, root: &PathBuf, label: &str) -> (Vec<u8>, f32, f32) {
    let started = Instant::now();
    let mut pdf_phase: Option<Instant> = None;
    let output = visutex_lib::compile::compile_doc(
        CompileRequest {
            latex: latex.to_string(),
            project_root: Some(root.clone()),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |note| {
            if note.contains("xdvipdfmx") {
                pdf_phase = Some(Instant::now());
            }
        },
    )
    .unwrap_or_else(|failure| panic!("{}", failure.message));
    let secs = started.elapsed().as_secs_f32();
    let pdf_secs = pdf_phase.map_or(0.0, |at| at.elapsed().as_secs_f32());
    eprintln!("MESSUNG {label}: {secs:.2} s (xdvipdfmx {pdf_secs:.2} s)");
    (output.pdf, secs, pdf_secs)
}

fn wait_for_format_jobs() {
    let started = Instant::now();
    while visutex_lib::compile::format_jobs_running() {
        assert!(
            started.elapsed().as_secs() < 300,
            "Formatvorbereitung hängt"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Formatordner des Test-Caches leeren (Sperren früherer Läufe würden das Ergebnis verfälschen).
fn clear_formats() {
    let _ = std::fs::remove_dir_all(bundle().cache_dir.join("tex-formats").join("vtx"));
}

fn format_states() -> Vec<String> {
    let dir = bundle().cache_dir.join("tex-formats").join("vtx");
    let mut states = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().ends_with(".json") {
                let meta: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(entry.path()).unwrap()).unwrap();
                states.push(format!(
                    "{}:{}:{}",
                    &meta["key"].as_str().unwrap_or("")[..8],
                    meta["state"].as_str().unwrap_or(""),
                    meta["reason"].as_str().unwrap_or("")
                ));
            }
        }
    }
    states
}

/// R3-3 + R3-5: Format wird im Hintergrund gebaut und geprüft. Pflicht: das PDF ist in jedem Fall
/// pixelgleich – entweder mit geprüftem Format oder (Format gesperrt) ohne. `R3_FORMAT_STRICT=1`
/// verlangt zusätzlich ein geprüftes Format (Stand 2026-11-23: VisuTeX-Export wird gesperrt,
/// Seite 11 weicht ab – Plan 5.1). R3_REPEAT = Wiederholungen, Standard 12 ≈ 130 Seiten.
#[test]
#[ignore]
fn precompiled_preamble_format_is_pixel_identical() {
    let repeat: usize = std::env::var("R3_REPEAT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(12);
    visutex_lib::texformat::set_hull_override(None);
    clear_formats();
    let (latex, root) = large_latex("visutex-format-large", repeat);
    let (first, t1) = timed_compile_doc(&latex, &root, "1. Lauf (ohne alles)");
    let (second, t2) = timed_compile_doc(&latex, &root, "2. Lauf (Hilfsdateien, startet Format)");
    wait_for_format_jobs();
    eprintln!("Formate: {:?}", format_states());
    let (third, t3) = timed_compile_doc(&latex, &root, "3. Lauf (mit geprüftem Format)");
    let (_, t4) = timed_compile_doc(&latex, &root, "4. Lauf (mit geprüftem Format)");
    eprintln!(
        "MESSUNG Faktor 1->3: {:.2}, 2->3: {:.2}, 2->4: {:.2}",
        t1 / t3,
        t2 / t3,
        t2 / t4
    );
    let states = format_states();
    let verified = states.iter().any(|s| s.contains(":verified"));
    assert!(
        verified || states.iter().any(|s| s.contains(":blocked")),
        "Format weder geprüft noch gesperrt: {states:?}"
    );
    if std::env::var("R3_FORMAT_STRICT").is_ok_and(|v| v == "1") {
        assert!(verified, "kein geprüftes Format: {states:?}");
    }
    let a = visutex_lib::pdf::load(first).unwrap();
    let b = visutex_lib::pdf::load(second).unwrap();
    let c = visutex_lib::pdf::load(third).unwrap();
    assert_eq!(a.pages.len(), c.pages.len());
    eprintln!("{} Seiten", a.pages.len());
    for page in 0..a.pages.len() {
        let reference = visutex_lib::pdf::render_page_png(&a, page, 1.0).unwrap();
        assert_eq!(
            reference,
            visutex_lib::pdf::render_page_png(&b, page, 1.0).unwrap(),
            "Seite {} (2. Lauf)",
            page + 1
        );
        assert_eq!(
            reference,
            visutex_lib::pdf::render_page_png(&c, page, 1.0).unwrap(),
            "Seite {} (mit Format)",
            page + 1
        );
    }
}

/// R3-5: Eine absichtlich verfälschte Hülle ergibt ein anderes PDF – das Format muss gesperrt
/// werden und darf nie benutzt werden.
#[test]
#[ignore]
fn falsified_format_hull_is_blocked() {
    let hull = visutex_lib::texformat::FORMAT_HULL;
    // Geviert der Ersatzschrift verdoppeln → andere em-Maße
    let falsified = hull.replace(
        "\\fontdimen6\\font@name=\\f@size\\p@",
        "\\fontdimen6\\font@name=2\\f@size\\p@",
    );
    assert_ne!(falsified, hull, "Ersetzung hat nichts verändert");
    visutex_lib::texformat::set_hull_override(Some(falsified));
    clear_formats();
    let (latex, root) = large_latex("visutex-format-falsified", 2);
    let (first, _) = timed_compile_doc(&latex, &root, "1. Lauf");
    timed_compile_doc(&latex, &root, "2. Lauf");
    wait_for_format_jobs();
    let states = format_states();
    eprintln!("Formate: {states:?}");
    let (third, _) = timed_compile_doc(&latex, &root, "3. Lauf");
    visutex_lib::texformat::set_hull_override(None);
    assert!(
        states.iter().any(|s| s.contains(":blocked")),
        "verfälschtes Format nicht gesperrt: {states:?}"
    );
    // und das PDF bleibt das richtige
    visutex_lib::compile::pdf_difference(first, third).expect("PDF weicht ab");
}

/// Entwicklung (R3-3): Seite `R3_PAGE` (1-basiert) zweier PDFs (`R3_A`, `R3_B`, z. B. aus
/// `VISUTEX_FORMAT_DEBUG`) als PNG nach `R3_OUT` schreiben und abweichende Zeilen melden.
#[test]
#[ignore]
fn debug_render_pdf_pages() {
    let (Ok(a), Ok(b), Ok(out)) = (
        std::env::var("R3_A"),
        std::env::var("R3_B"),
        std::env::var("R3_OUT"),
    ) else {
        eprintln!("R3_A, R3_B, R3_OUT setzen");
        return;
    };
    let page: usize = std::env::var("R3_PAGE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    let a = visutex_lib::pdf::load(std::fs::read(a).unwrap()).unwrap();
    let b = visutex_lib::pdf::load(std::fs::read(b).unwrap()).unwrap();
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    for (name, pdf) in [("a", &a), ("b", &b)] {
        let scale: f32 = std::env::var("R3_SCALE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.5);
        let png = visutex_lib::pdf::render_page_png(pdf, page - 1, scale).unwrap();
        std::fs::write(out.join(format!("{name}-{page}.png")), png).unwrap();
    }
    let (fa, fb) = (
        visutex_lib::pdf::page_fingerprints(&a),
        visutex_lib::pdf::page_fingerprints(&b),
    );
    let differing: Vec<usize> = (0..fa.len().min(fb.len()))
        .filter(|&i| fa[i] != fb[i])
        .map(|i| i + 1)
        .collect();
    eprintln!("Seiten mit anderem Fingerabdruck: {differing:?}");
}

/// R3-6: Setz-Dienst (Kindprozess `visutex --tex-dienst`): gleiches PDF wie im App-Prozess,
/// Startzeit bis „bereit“, Abbruch eines laufenden Laufs < 200 ms, keine Reste im Temp-Ordner.
#[test]
#[ignore]
fn tex_worker_compiles_and_cancels() {
    use visutex_lib::tex_worker;
    tex_worker::enable(PathBuf::from(env!("CARGO_BIN_EXE_visutex")));
    let (latex, root) = large_latex("visutex-worker", 1);
    let request = || CompileRequest {
        latex: latex.clone(),
        project_root: Some(root.clone()),
        extra_search_paths: Vec::new(),
    };
    let started = Instant::now();
    let in_process = compile(request(), &bundle(), &mut |_| {})
        .unwrap_or_else(|failure| panic!("{}", failure.message));
    eprintln!(
        "MESSUNG App-Prozess: {:.2} s",
        started.elapsed().as_secs_f32()
    );
    // Bezug: vollständiger Lauf in einem frischen Dienst (eigener Projektordner → ohne alte
    // Hilfsdateien). Im App-Prozess kann der Engine-Zustand früherer Läufe nachwirken (beobachtet
    // in der vollen Testreihe: anderer Wortabstand nach Kursivtext) – daher nur Hinweis.
    let (_, fresh_root) = large_latex("visutex-worker-bezug", 1);
    let reference = visutex_lib::compile::compile_document(
        CompileRequest {
            latex: latex.clone(),
            project_root: Some(fresh_root),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
        None,
    )
    .unwrap_or_else(|failure| panic!("{}", failure.message));
    if let Err(reason) =
        visutex_lib::compile::pdf_difference(in_process.pdf.clone(), reference.pdf.clone())
    {
        eprintln!("HINWEIS App-Prozess weicht vom frischen Setz-Dienst ab: {reason}");
        std::fs::write(root.join("app-prozess.pdf"), &in_process.pdf).unwrap();
        std::fs::write(root.join("setz-dienst-bezug.pdf"), &reference.pdf).unwrap();
    }
    let mut ready_times = Vec::new();
    for round in 0..3 {
        let started = Instant::now();
        let mut notes = 0usize;
        let output = visutex_lib::compile::compile_document(
            request(),
            &bundle(),
            &mut |_: &str| notes += 1,
            None,
        )
        .unwrap_or_else(|failure| panic!("{}", failure.message));
        assert!(
            tex_worker::enabled(),
            "Setz-Dienst abgeschaltet: {:?}",
            tex_worker::disabled_reason()
        );
        assert!(notes > 0, "kein Fortschritt aus dem Dienst");
        ready_times.push(tex_worker::last_ready_ms());
        eprintln!(
            "MESSUNG Setz-Dienst Lauf {}: {:.2} s, bereit nach {} ms",
            round + 1,
            started.elapsed().as_secs_f32(),
            tex_worker::last_ready_ms()
        );
        if let Err(reason) =
            visutex_lib::compile::pdf_difference(reference.pdf.clone(), output.pdf.clone())
        {
            // zur Untersuchung ablegen
            std::fs::write(root.join("setz-dienst-bezug.pdf"), &reference.pdf).unwrap();
            std::fs::write(root.join("setz-dienst.pdf"), &output.pdf).unwrap();
            panic!(
                "PDF des Setz-Dienstes weicht ab (Lauf {}): {reason} – Dateien in {}",
                round + 1,
                root.display()
            );
        }
        assert!(output.synctex.is_some(), "SyncTeX fehlt");
    }
    eprintln!("MESSUNG Start bis bereit (ms): {ready_times:?}");
    assert!(
        ready_times.iter().min().copied().unwrap_or(u64::MAX) < 2000,
        "Start des Dienstes zu langsam: {ready_times:?}"
    );

    // Abbruch: großes Dokument ohne alte Hilfsdateien, nach 1,5 s abbrechen
    let (big, big_root) = large_latex("visutex-worker-cancel", 6);
    let token = tex_worker::CancelToken::default();
    let cancelled_at = std::sync::Arc::new(std::sync::Mutex::new(None::<Instant>));
    {
        let token = token.clone();
        let cancelled_at = cancelled_at.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            *cancelled_at.lock().unwrap() = Some(Instant::now());
            token.cancel();
        });
    }
    let result = visutex_lib::compile::compile_document(
        CompileRequest {
            latex: big,
            project_root: Some(big_root),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
        Some(&token),
    );
    let returned = Instant::now();
    let failure = result.err().expect("Lauf hätte abgebrochen werden müssen");
    assert!(failure.cancelled, "{}", failure.message);
    let delay = returned.duration_since(cancelled_at.lock().unwrap().expect("nicht abgebrochen"));
    eprintln!("MESSUNG Abbruch nach {} ms", delay.as_millis());
    assert!(
        delay.as_millis() < 200,
        "Abbruch dauerte {} ms",
        delay.as_millis()
    );
    // Arbeitsordner dieses Prozesses sind entfernt (nach Abbruch im Hintergrund, höchstens 5 s)
    let own = format!("{}-", std::process::id());
    let leftovers = || -> Vec<String> {
        std::fs::read_dir(tex_worker::temp_root())
            .map(|entries| {
                entries
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|name| name.starts_with(&own))
                    .collect()
            })
            .unwrap_or_default()
    };
    let waited = Instant::now();
    while !leftovers().is_empty() && waited.elapsed().as_secs() < 5 {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(leftovers().is_empty(), "Reste: {:?}", leftovers());
    tex_worker::set_disabled(Some("Test beendet"));
}

/// Review H1: Lehnt der Dienst den Auftrag vor `ready` ab (andere Protokollversion, z. B. EXE
/// während des Laufs ersetzt), wird er abgeschaltet und im App-Prozess gesetzt – F5 bleibt heil.
#[test]
#[ignore]
fn tex_worker_mismatch_falls_back_to_app_process() {
    use visutex_lib::tex_worker;
    tex_worker::enable(PathBuf::from(env!("CARGO_BIN_EXE_visutex")));
    tex_worker::set_protocol_override(Some(999));
    let latex = "\\documentclass{article}\n\\begin{document}\nRückfall\n\\end{document}\n";
    let root = project_dir("visutex-worker-rueckfall");
    let result = visutex_lib::compile::compile_document(
        CompileRequest {
            latex: latex.into(),
            project_root: Some(root),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
        None,
    );
    tex_worker::set_protocol_override(None);
    let reason = tex_worker::disabled_reason();
    tex_worker::set_disabled(Some("Test beendet"));
    let output = result.unwrap_or_else(|failure| panic!("kein Rückfall: {}", failure.message));
    assert!(!output.pdf.is_empty());
    let reason = reason.expect("Dienst nicht abgeschaltet");
    assert!(reason.contains("Protokollversion"), "{reason}");
}

/// R3-4: gekürzte `pdftex.map` ergibt dasselbe PDF; Zeitgewinn bei einer Seite.
#[test]
#[ignore]
fn reduced_pdftex_map_gives_same_pdf() {
    let (latex, root) = large_latex("visutex-map", 1);
    visutex_lib::compile::set_full_map(true);
    let (full, t_full) = timed_compile_doc(&latex, &root, "volle Karte");
    visutex_lib::compile::set_full_map(false);
    let (reduced, t_reduced) = timed_compile_doc(&latex, &root, "gekürzte Karte");
    let (reduced2, t_reduced2) = timed_compile_doc(&latex, &root, "gekürzte Karte (2.)");
    eprintln!("MESSUNG voll {t_full:.2} s, gekürzt {t_reduced:.2} / {t_reduced2:.2} s");
    visutex_lib::compile::pdf_difference(full.clone(), reduced).expect("PDF weicht ab");
    visutex_lib::compile::pdf_difference(full, reduced2).expect("PDF weicht ab");
    // Minimaldokument, 1 Seite
    let minimal = "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\n$x^2$\n\\end{document}\n";
    let mut best = [f32::MAX; 2];
    let mut pdfs: Vec<Vec<u8>> = Vec::new();
    for (slot, (label, full)) in [("1 Seite volle Karte", true), ("1 Seite gekürzt", false)]
        .into_iter()
        .enumerate()
    {
        visutex_lib::compile::set_full_map(full);
        for _ in 0..3 {
            let (pdf, _, pdf_secs) = timed_compile_phases(minimal, &root, label);
            best[slot] = best[slot].min(pdf_secs);
            pdfs.push(pdf);
        }
    }
    visutex_lib::compile::set_full_map(false);
    eprintln!(
        "MESSUNG xdvipdfmx 1 Seite (Minimum): voll {:.2} s, gekürzt {:.2} s",
        best[0], best[1]
    );
    visutex_lib::compile::pdf_difference(pdfs[0].clone(), pdfs[5].clone()).expect("PDF weicht ab");
    assert!(best[1] < best[0], "gekürzte Karte nicht schneller");
    // Virtuelle Schriften (Times über psnfss: ptmr7t → ptmr8r) müssen erhalten bleiben
    let times = "\\documentclass{article}\n\\usepackage[T1]{fontenc}\n\\usepackage{mathptmx}\n\\begin{document}\nTimes $x^2$ \\textbf{fett}\n\\end{document}\n";
    visutex_lib::compile::set_full_map(true);
    let (full, _) = timed_compile_doc(times, &root, "Times volle Karte");
    visutex_lib::compile::set_full_map(false);
    let (reduced, _) = timed_compile_doc(times, &root, "Times gekürzt");
    visutex_lib::compile::pdf_difference(full, reduced).expect("Times-PDF weicht ab");
}

/// R2.1: Änderungen (Paket changes, im Bundle ergänzt) kompilieren – Entwurf und Endfassung, erzeugte und
/// fremde Präambel (Fixture mit Autoren, Kommentar, Zitat in einer Löschung).
#[test]
#[ignore]
fn tracked_changes_compile() {
    let doc = serde_json::json!({ "type": "doc", "content": [{ "type": "paragraph", "content": [
        { "type": "text", "text": "Text " },
        { "type": "text", "text": "neu", "marks": [{ "type": "trackedChange", "attrs": { "kind": "added", "author": "AB", "comment": "Bitte, prüfen", "group": "", "options": "" } }] },
        { "type": "text", "text": " und " },
        { "type": "text", "text": "alt ", "marks": [{ "type": "trackedChange", "attrs": { "kind": "deleted", "author": "CD", "comment": "", "group": "", "options": "" } }] },
        { "type": "citation", "attrs": { "keys": "knuth1984", "command": "cite" }, "marks": [{ "type": "trackedChange", "attrs": { "kind": "deleted", "author": "CD", "comment": "", "group": "", "options": "" } }] },
        { "type": "text", "text": " sowie " },
        { "type": "text", "text": "fett", "marks": [{ "type": "trackedChange", "attrs": { "kind": "replacedNew", "author": "AB", "comment": "", "group": "g", "options": "" } }, { "type": "bold" }] },
        { "type": "text", "text": "vorher", "marks": [{ "type": "trackedChange", "attrs": { "kind": "replacedOld", "author": "AB", "comment": "", "group": "g", "options": "" } }] },
        { "type": "text", "text": "." }
    ]}]});
    let mut latex_documents = Vec::new();
    for markup in ["draft", "final"] {
        let settings = DocumentSettings::from_value(&serde_json::json!({
            "bibliography": { "file": "literatur.bib", "style": "ieee" },
            "review": { "markup": markup, "authors": [{ "id": "AB", "name": "Anna Betreuerin", "color": "orange" }] }
        }));
        let exported = export_document(
            &doc,
            &ExportOptions {
                settings: &settings,
                custom_preamble: None,
                addon_preamble: &[],
            },
        );
        assert!(exported.latex.contains("changes}"), "{}", exported.preamble);
        latex_documents.push((format!("erzeugt-{markup}"), exported.latex));
    }
    let fixture =
        std::fs::read_to_string(manifest().join("../tests/fixtures/fremd/aenderungen.tex"))
            .unwrap();
    latex_documents.push(("fremd".into(), fixture));
    // Review H1/M4: fremde Präambeln, an die VisuTeX `changes` anhängt – eigene \added/\deleted (→ Präfix
    // `ch`), eigenes \todo/\missingfigure (→ kein todonotes), indirekt geladenes changes (→ kein
    // „Option clash“).
    let own_macros = std::fs::read_to_string(
        manifest().join("../tests/fixtures/fremd/aenderungen-eigene-makros.tex"),
    )
    .unwrap()
    .replace("\r\n", "\n");
    // Review M6 H-1: eigene Makros bzw. das Paket selbst in `\input{makros}` (für VisuTeX unsichtbar).
    let input_files: &[(&str, &str)] = &[
        (
            "input-makros",
            "\\newcommand{\\added}[1]{\\textit{#1}}\n\\newcommand{\\deleted}[1]{}\n",
        ),
        (
            "input-changes",
            "\\usepackage[markup=underlined]{changes}\n\\definechangesauthor[name={Chris}]{CD}\n",
        ),
        // Review-Nachprüfung M-1: derselbe Autor (AB) schon unsichtbar definiert → keine zweite Definition
        (
            "input-autor",
            "\\usepackage[markup=underlined]{changes}\n\\definechangesauthor[name={Anna}]{AB}\n",
        ),
        // Review-Nachprüfung N-1: eigenes \added in makros.tex, danach sichtbar `ifneeded`
        ("input-ifneeded", "\\newcommand{\\added}[1]{\\textit{#1}}\n"),
    ];
    let foreign_preambles = [
        (
            "input-makros",
            "\\documentclass{article}\n\\input{makros}\n".to_string(),
            "Ein Satz mit \\added{eigenem Makro} und \\deleted{verstecktem Text}.",
        ),
        (
            "input-changes",
            "\\documentclass{article}\n\\input{makros}\n".to_string(),
            "Ein Satz mit \\added[id=CD]{echter Änderung}.",
        ),
        (
            "input-autor",
            "\\documentclass{article}\n\\input{makros}\n".to_string(),
            "Ein Satz mit \\added[id=AB]{echter Änderung}.",
        ),
        (
            "input-ifneeded",
            "\\documentclass{article}\n\\input{makros}\n\\usepackage[commandnameprefix=ifneeded]{changes}\n".to_string(),
            "Ein Satz mit \\added{eigenem Makro}.",
        ),
        (
            "eigene-makros",
            own_macros.split("\\begin{document}").next().unwrap().to_string(),
            "Ein Satz mit \\added{eigenem Makro} und \\deleted{verstecktem Text}.",
        ),
        (
            "eigenes-todo",
            "\\documentclass{article}\n\\newcommand{\\todo}[1]{(Zu tun: #1)}\n\\newcommand{\\missingfigure}[1]{(Bild: #1)}\n".to_string(),
            "Text \\todo{prüfen} und \\missingfigure{Skizze}.",
        ),
        (
            "indirekt-geladen",
            "\\documentclass{article}\n\\def\\vtxpaket{changes}\n\\usepackage[markup=underlined]{\\vtxpaket}\n".to_string(),
            "Text.",
        ),
    ];
    for (name, preamble, body) in foreign_preambles {
        let source = format!("{preamble}\\begin{{document}}\n\n{body}\n\n\\end{{document}}\n");
        let settings = DocumentSettings::default();
        let imported = visutex_lib::core::import::import_latex(&source, &settings);
        let mut changed = imported.doc.clone();
        let paragraph = changed["content"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|node| node["type"] == "paragraph")
            .expect("Absatz");
        paragraph["content"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({ "type": "text", "text": " neu", "marks": [{ "type": "trackedChange", "attrs": { "kind": "added", "author": "AB", "comment": "Bitte, prüfen", "group": "", "options": "" } }] }));
        let patched = settings.with_patch(&imported.settings_patch);
        let exported = export_document(
            &changed,
            &ExportOptions {
                settings: &patched,
                custom_preamble: imported.preamble.as_deref(),
                addon_preamble: &[],
            },
        );
        assert!(
            exported.preamble.contains("\\usepackage{changes}")
                || exported.preamble.contains("ifneeded]{changes}"),
            "{name}: {}",
            exported.preamble
        );
        if name == "input-autor" {
            assert!(
                exported
                    .preamble
                    .contains("\\ifcsname c@Changes@addedCountAB\\endcsname\\else"),
                "{name}: {}",
                exported.preamble
            );
        }
        if name == "input-ifneeded" {
            assert!(
                exported
                    .preamble
                    .contains("\\providecommand{\\chadded}{\\added}"),
                "{name}: {}",
                exported.preamble
            );
            assert!(exported.body.contains("\\added{eigenem Makro}"));
        }
        // Lädt die eigene Präambel `changes` nicht sichtbar → immer `\chadded` (H-1); lädt es ein
        // anderer Weg schon ohne Präfix (`input-changes`, `indirekt-geladen`), greift
        // `\providecommand{\chadded}{\added}`.
        assert!(
            exported.body.contains("\\chadded[id=AB"),
            "{name}: {}",
            exported.body
        );
        latex_documents.push((format!("fremd-{name}"), exported.latex));
    }
    // Review-Nachprüfung M-2: Teildatei ohne Präambel – Vorschau mit erzeugter Präambel, Änderungen als
    // `\chadded` (Rückfallzeile in der erzeugten Präambel).
    {
        let settings = DocumentSettings::default();
        let imported = visutex_lib::core::import::import_latex(
            "Kapitel mit \\chadded[id=CD]{alter Änderung} und \\chdeleted{weg}.\n",
            &settings,
        );
        let mut changed = imported.doc.clone();
        changed["content"][0]["content"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({ "type": "text", "text": " neu", "marks": [{ "type": "trackedChange", "attrs": { "kind": "added", "author": "AB", "comment": "", "group": "", "options": "" } }] }));
        let exported = visutex_lib::core::partial_file::export_partial(
            &changed,
            &ExportOptions {
                settings: &settings,
                custom_preamble: None,
                addon_preamble: &[],
            },
        );
        assert!(
            exported
                .generated_preamble
                .contains("\\providecommand{\\chadded}{\\added}"),
            "{}",
            exported.generated_preamble
        );
        assert!(
            exported.body.contains("\\chadded[id=AB]{ neu}"),
            "{}",
            exported.body
        );
        latex_documents.push(("teildatei".into(), exported.latex));
    }
    for (name, latex) in latex_documents {
        let root = project_dir(&format!("visutex-aenderungen-{name}"));
        if let Some((_, makros)) = input_files
            .iter()
            .find(|(file, _)| name == format!("fremd-{file}"))
        {
            std::fs::write(root.join("makros.tex"), makros).unwrap();
        }
        let output = compile(
            CompileRequest {
                latex,
                project_root: Some(root),
                extra_search_paths: Vec::new(),
            },
            &bundle(),
            &mut |note| eprintln!("  {note}"),
        )
        .unwrap_or_else(|failure| panic!("{name}: {}\n{:?}", failure.message, failure.messages));
        let errors: Vec<_> = output
            .messages
            .iter()
            .filter(|message| message.severity == "error")
            .collect();
        assert!(errors.is_empty(), "{name}: {errors:?}");
        assert!(output.pdf.starts_with(b"%PDF"), "{name}");
    }
}

/// Word-Export (R2.2): LaTeX-Blöcke ohne Word-Entsprechung werden in einem Lauf als PNG gesetzt.
#[test]
#[ignore]
fn word_export_renders_latex_blocks_as_png() {
    let settings = DocumentSettings::default();
    let doc = serde_json::json!({ "type": "doc", "content": [{ "type": "paragraph" }] });
    let exported = export_document(
        &doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &[],
        },
    );
    let preamble = format!("{}\n\\usepackage{{tikz}}\n", exported.preamble);
    let blocks = vec![
        r"\begin{tikzpicture}\draw (0,0) rectangle (2,1);\end{tikzpicture}".to_string(),
        r"\begin{equation}\undefinedmacro\end{equation}".to_string(),
    ];
    let root = project_dir("docx-render");
    let mut steps = Vec::new();
    let images = visutex_lib::preview::render_blocks_png(
        &preamble,
        &blocks,
        Some(&root),
        &[],
        &bundle(),
        &mut |done, total| steps.push((done, total)),
        &|| false,
    );
    assert_eq!(images.len(), 2);
    assert_eq!(steps.first(), Some(&(0, 2)));
    assert_eq!(steps.last(), Some(&(2, 2)));
    let first = images[0].as_ref().expect("TikZ als Bild");
    assert!(first.png.starts_with(&[0x89, b'P', b'N', b'G']));
    assert!(
        first.width_pt > 40.0 && first.width_pt < 100.0,
        "{}",
        first.width_pt
    );
}

#[test]
#[ignore]
fn chemical_formulas_compile() {
    let document = serde_json::json!({ "type": "doc", "content": [
        { "type": "paragraph", "content": [
            { "type": "text", "text": "Wasser: " },
            { "type": "inlineMath", "attrs": { "latex": "\\ce{H2O}" } } ] },
        { "type": "mathBlock", "attrs": { "latex": "\\ce{2 H2 + O2 ->[Pt] 2 H2O} \\qquad \\ce{SO4^2-}" } }
    ] });
    let settings = visutex_lib::core::settings::DocumentSettings::default();
    let exported = visutex_lib::core::export::export_document(
        &document,
        &visutex_lib::core::export::ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &[],
        },
    );
    assert!(
        exported.latex.contains("\\usepackage[version=4]{mhchem}"),
        "{}",
        exported.latex
    );
    let root = project_dir("visutex-chemie");
    let output = compile(
        CompileRequest {
            latex: exported.latex,
            project_root: Some(root.clone()),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
    )
    .unwrap_or_else(|failure| panic!("{}\n{}", failure.message, failure.log));
    let errors: Vec<_> = output
        .messages
        .iter()
        .filter(|m| m.severity == "error")
        .collect();
    assert!(
        errors.is_empty() && output.missing_files.is_empty(),
        "{errors:?} {:?}",
        output.missing_files
    );
    let stored = visutex_lib::pdf::load(output.pdf).unwrap();
    let png = visutex_lib::pdf::render_page_png(&stored, 0, 1.5).unwrap();
    std::fs::write(root.join("seite.png"), png).unwrap();
}

#[test]
#[ignore]
fn serial_letters_compile_one_pdf_per_row() {
    let root = project_dir("visutex-serie");
    let data = root.join("liste.csv");
    std::fs::write(
        &data,
        "Name;Kurs\nErika Muster;Schutztechnik\nMax & Co;100 % Praxis\n",
    )
    .unwrap();
    let document = serde_json::json!({ "type": "doc", "content": [
        { "type": "paragraph", "content": [{ "type": "text",
            "text": "Teilnahmebestätigung für {{Name}} im Kurs {{Kurs}}." }] }
    ] });
    let settings = serde_json::json!({ "language": "ngerman" });
    let folder = root.join("ausgabe");
    let mut steps = Vec::new();
    let result = visutex_lib::serial::run(
        &visutex_lib::serial::SerialInput {
            document: &document,
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &[],
            project_root: Some(&root),
            data: &data,
            folder: &folder,
        },
        &bundle(),
        &[],
        &mut |done, total| {
            steps.push((done, total));
            true
        },
    )
    .unwrap();
    assert_eq!(
        (result.written, result.failed.len()),
        (2, 0),
        "{:?}",
        result.failed
    );
    assert_eq!(steps.last(), Some(&(2, 2)));
    for name in ["001-Erika-Muster.pdf", "002-Max-Co.pdf"] {
        let pdf = std::fs::read(folder.join(name)).unwrap();
        assert!(visutex_lib::pdf::load(pdf).unwrap().pages.len() >= 1);
    }
}

/// Regression (Fensterprüfung): Zeichnung, Schaltung und ein eingebettetes Bild (1×1 Pixel) in einem
/// Dokument brachten die TeX-Engine zum Absturz.
#[test]
#[ignore]
fn drawings_and_tiny_embedded_image_compile() {
    use base64::Engine;
    // wie in der App: im Setz-Dienst (eigener Prozess), nicht im Testprozess
    visutex_lib::tex_worker::enable(PathBuf::from(env!("CARGO_BIN_EXE_visutex")));
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let doc = serde_json::json!({ "type": "doc", "content": [
        { "type": "tikzBlock", "attrs": { "code": "\\draw[thick] (0,0) -- (3,1);", "environment": "tikzpicture" } },
        { "type": "tikzBlock", "attrs": { "code": "\\draw (0,0) to[R=1k] (2,0);", "environment": "circuitikz" } },
        { "type": "image", "attrs": { "src": format!("data:image/png;base64,{png}"), "alt": "Pixel", "caption": "Ein Pixel", "label": "fig:pixel", "width": 40 } },
        { "type": "paragraph" }
    ] });
    let settings = DocumentSettings::from_value(&serde_json::json!({ "language": "ngerman" }));
    let exported = export_document(
        &doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &[],
        },
    );
    let root = project_dir("visutex-grafiken");
    for asset in &exported.assets {
        let target = root.join(&asset.path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(
            target,
            base64::engine::general_purpose::STANDARD
                .decode(&asset.base64)
                .unwrap(),
        )
        .unwrap();
    }
    std::fs::write(root.join("dokument.tex"), &exported.latex).unwrap();
    let run = |project_root: Option<PathBuf>| {
        visutex_lib::compile::compile_document(
            CompileRequest {
                latex: exported.latex.clone(),
                project_root,
                extra_search_paths: Vec::new(),
            },
            &bundle(),
            &mut |_: &str| {},
            None,
        )
    };
    let output = run(Some(root))
        .unwrap_or_else(|failure| panic!("{}\n{:?}", failure.message, failure.messages));
    assert!(
        output.messages.iter().all(|m| m.severity != "error"),
        "{:#?}",
        output.messages
    );
    // Ungespeichertes Dokument (kein Projektordner): die eingebetteten Bilder fehlen, das Setzen darf
    // trotzdem nicht abstürzen (Fensterprüfung: „Die TeX-Engine wurde unerwartet beendet“)
    let unsaved = run(None).unwrap_or_else(|failure| panic!("ohne Ordner: {}", failure.message));
    assert!(unsaved.pdf.len() > 1000);
}

/// Ein fremdes Beamer-Dokument (Abschnitte, Überlagerungen, Verbatim; das Bundle enthält nur das Thema default) wird als Präsentation geöffnet, nach
/// einer Änderung zurückgeschrieben und mit der eingebauten Engine gesetzt.
#[test]
#[ignore]
fn foreign_beamer_deck_round_trips_and_compiles() {
    use visutex_lib::core::{beamer, slides};
    let source = "\\documentclass[aspectratio=169]{beamer}\n\\usetheme{default}\n\\usepackage[ngerman]{babel}\n\\title{Fremder Vortrag}\n\\author{Ada}\n\\date{2026}\n\\begin{document}\n\\begin{frame}\n  \\titlepage\n\\end{frame}\n\\section{Teil eins}\n\\begin{frame}{Liste}\n  \\begin{itemize}\n    \\item<1-> Eins\n    \\item<2-> Zwei\n  \\end{itemize}\n\\end{frame}\n\\begin{frame}[fragile]{Code}\n  \\begin{verbatim}\nprint(1)\n  \\end{verbatim}\n\\end{frame}\n\\end{document}\n";
    let mut deck = beamer::import(source, "").unwrap();
    assert_eq!(deck.slides.len(), 3);
    assert_eq!(slides::deck_to_latex(&deck).latex, source);
    deck.slides[1].frame = deck.slides[1].frame.replace("Zwei", "Zwei geändert");
    let latex = slides::deck_to_latex(&deck).latex;
    assert!(latex.contains("Zwei geändert") && latex.contains("\\usetheme{default}"));
    let output = compile(
        CompileRequest {
            latex,
            project_root: Some(project_dir("visutex-fremd-beamer")),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
    )
    .unwrap_or_else(|failure| panic!("{}\n{:?}", failure.message, failure.messages));
    assert!(
        output.messages.iter().all(|m| m.severity != "error"),
        "{:#?}",
        output.messages
    );
    let stored = visutex_lib::pdf::load(output.pdf).unwrap();
    // Titel + zwei Überlagerungsseiten der Liste + Code
    assert!(stored.pages.len() >= 4, "{} Seiten", stored.pages.len());
}

/// Alle mitgelieferten Beamer-Themen setzen mit der eingebauten Engine (fremde Präsentationen). Nicht im Bundle:
/// Warsaw, shadow, plain (brauchen neuere Beamer-Basisdateien als das Bundle: `beamer@safeblack`).
#[test]
#[ignore]
fn all_bundled_beamer_themes_compile() {
    let themes = [
        "AnnArbor",
        "Antibes",
        "Bergen",
        "Berkeley",
        "Berlin",
        "Boadilla",
        "CambridgeUS",
        "Copenhagen",
        "Darmstadt",
        "Dresden",
        "EastLansing",
        "Frankfurt",
        "Goettingen",
        "Hannover",
        "Ilmenau",
        "JuanLesPins",
        "Luebeck",
        "Madrid",
        "Malmoe",
        "Marburg",
        "Montpellier",
        "PaloAlto",
        "Pittsburgh",
        "Rochester",
        "Singapore",
        "Szeged",
        "boxes",
        "default",
        "classic",
        "lined",
        "sidebar",
        "split",
        "tree",
        "bars",
        "metropolis",
    ];
    let colors = [
        "albatross",
        "beaver",
        "beetle",
        "crane",
        "dolphin",
        "dove",
        "fly",
        "lily",
        "monarca",
        "orchid",
        "rose",
        "seagull",
        "seahorse",
        "sidebartab",
        "spruce",
        "whale",
        "wolverine",
    ];
    let fonts = [
        "professionalfonts",
        "serif",
        "structurebold",
        "structureitalicserif",
        "structuresmallcapsserif",
    ];
    let inner = ["circles", "inmargin", "rectangles", "rounded"];
    let outer = [
        "infolines",
        "miniframes",
        "sidebar",
        "smoothbars",
        "smoothtree",
        "split",
        "tree",
    ];
    // (Befehl, Name): Teilthemen einzeln auf dem Standardthema
    let mut parts: Vec<(String, String)> = Vec::new();
    parts.extend(
        colors
            .iter()
            .map(|n| ("usecolortheme".to_string(), n.to_string())),
    );
    parts.extend(
        fonts
            .iter()
            .map(|n| ("usefonttheme".to_string(), n.to_string())),
    );
    parts.extend(
        inner
            .iter()
            .map(|n| ("useinnertheme".to_string(), n.to_string())),
    );
    parts.extend(
        outer
            .iter()
            .map(|n| ("useoutertheme".to_string(), n.to_string())),
    );
    parts.extend(
        themes
            .iter()
            .map(|n| ("usetheme".to_string(), n.to_string())),
    );
    let mut failed = Vec::new();
    for (command, theme) in parts.iter().map(|(c, n)| (c.as_str(), n.as_str())) {
        let latex = format!(
            "\\documentclass{{beamer}}\n\\{command}{{{theme}}}\n\\title{{Thema {theme}}}\n\\author{{Ada}}\n\\begin{{document}}\n\\begin{{frame}}\\titlepage\\end{{frame}}\n\\section{{Teil}}\n\\begin{{frame}}{{Liste}}\n\\begin{{itemize}}\\item Eins \\item Zwei\\end{{itemize}}\n\\end{{frame}}\n\\end{{document}}\n"
        );
        let result = compile(
            CompileRequest {
                latex,
                project_root: Some(project_dir(&format!("visutex-beamer-{command}-{theme}"))),
                extra_search_paths: Vec::new(),
            },
            &bundle(),
            &mut |_| {},
        );
        match result {
            Ok(output) => {
                let errors: Vec<_> = output
                    .messages
                    .iter()
                    .filter(|m| m.severity == "error")
                    .map(|m| m.message.clone())
                    .collect();
                if !errors.is_empty() {
                    failed.push(format!("{command} {theme}: {}", errors.join("; ")));
                }
            }
            Err(failure) => failed.push(format!("{command} {theme}: {}", failure.message)),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Eine SVG-Grafik als TikZ-Zeichnung (F26) setzt mit der eingebauten Engine – Formen, Kurven, Strichelung, Deckkraft.
#[test]
#[ignore]
fn svg_converted_to_tikz_compiles() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 200 100">
      <rect x="10" y="10" width="60" height="40" fill="#ff8800" stroke="#223344" stroke-width="3"/>
      <circle cx="120" cy="40" r="25" fill="none" stroke="#0000ff" stroke-width="2" stroke-dasharray="6 3"/>
      <path d="M20 90 Q60 50 100 90 T180 90" fill="none" stroke="#118833" stroke-width="2" stroke-linecap="round"/>
      <path d="M150 70 L190 70 L170 95 Z" fill="#cc0000" fill-opacity="0.5" fill-rule="evenodd"/>
      <text x="12" y="75" font-size="14" fill="#000000">Text</text>
    </svg>"##;
    let drawing = visutex_lib::core::svg_tikz::convert(svg.as_bytes()).unwrap();
    let doc = serde_json::json!({ "type": "doc", "content": [
        { "type": "tikzBlock", "attrs": { "code": drawing.code, "options": drawing.options, "environment": "tikzpicture", "caption": "Aus SVG" } },
        { "type": "paragraph" }
    ] });
    let settings = DocumentSettings::from_value(&serde_json::json!({ "language": "ngerman" }));
    let exported = export_document(
        &doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &[],
        },
    );
    let output = compile(
        CompileRequest {
            latex: exported.latex,
            project_root: Some(project_dir("visutex-svg-tikz")),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
    )
    .unwrap_or_else(|failure| panic!("{}\n{:?}", failure.message, failure.messages));
    assert!(
        output.messages.iter().all(|m| m.severity != "error"),
        "{:#?}",
        output.messages
    );
}

/// Schrittweises Aufdecken: ein Element ab dem 3. Klick ergibt drei Überlagerungsseiten.
#[test]
#[ignore]
fn slide_elements_appear_step_by_step() {
    let text = |id: &str, y: f64, words: &str, reveal: u32| {
        serde_json::json!({ "id": id, "kind": "text", "x": 20, "y": y, "w": 120, "h": 20, "fontSize": 24, "reveal": reveal,
            "content": { "type": "doc", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": words }] }] } })
    };
    let deck = serde_json::json!({
        "format": "visutex-slides", "version": 2, "title": "Aufdecken", "aspect": "16:9",
        "slides": [{ "id": "s1", "elements": [text("a", 20.0, "Immer sichtbar", 0), text("b", 50.0, "Ab Klick zwei", 2), text("c", 80.0, "Ab Klick drei", 3)] }]
    });
    let deck = visutex_lib::core::slides::parse_deck(&deck.to_string()).unwrap();
    let latex = visutex_lib::core::slides::deck_to_latex(&deck).latex;
    assert!(latex.contains("\\only<2->{") && latex.contains("\\only<3->{"));
    let output = compile(
        CompileRequest {
            latex,
            project_root: Some(project_dir("visutex-aufdecken")),
            extra_search_paths: Vec::new(),
        },
        &bundle(),
        &mut |_| {},
    )
    .unwrap_or_else(|failure| panic!("{}\n{:?}", failure.message, failure.messages));
    assert!(
        output.messages.iter().all(|m| m.severity != "error"),
        "{:#?}",
        output.messages
    );
    let stored = visutex_lib::pdf::load(output.pdf).unwrap();
    assert_eq!(stored.pages.len(), 3, "eine Seite je Überlagerung");
}
