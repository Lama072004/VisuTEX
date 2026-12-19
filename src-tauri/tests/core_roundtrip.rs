//! Round-Trip-Test: Tiptap-JSON → LaTeX → Tiptap-JSON mit dem vollständigen
//! Test-Dokument (alle Knotentypen). Schreibt das erzeugte LaTeX zusätzlich nach
//! `target/visutex-roundtrip/doc.tex`, damit es mit pdfLaTeX/XeLaTeX/LuaLaTeX
//! geprüft werden kann (`scripts/check-latex-engines.sh`).

use serde_json::{Map, Value};
use std::path::PathBuf;
use visutex_lib::core::export::{export_document, ExportOptions};
use visutex_lib::core::import::import_latex;
use visutex_lib::core::settings::DocumentSettings;

fn fixture() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/full-document.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture lesbar"))
        .expect("gültiges JSON")
}

/// Entfernt Attribute, die Standardwerte tragen oder bewusst nicht übertragen werden.
fn normalize(value: &Value, parent_type: &str) -> Value {
    match value {
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| normalize(item, parent_type))
                .collect(),
        ),
        Value::Object(object) => {
            let node_type = object
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or(parent_type)
                .to_string();
            let mut result = Map::new();
            for (key, item) in object {
                if key == "attrs" {
                    let mut attrs = Map::new();
                    for (name, attr) in item.as_object().cloned().unwrap_or_default() {
                        let ignored = matches!(
                            (node_type.as_str(), name.as_str()),
                            ("image", "src" | "alt" | "title" | "latexPath")
                                | ("citation", "label")
                                // Änderungen: Paarkennung wird beim Import neu vergeben, die
                                // Originaloptionen (`id=…`) merkt sich erst der Import.
                                | ("trackedChange", "group" | "options")
                                | (
                                    _,
                                    "missingResources"
                                        | "userSetColor"
                                        | "preview"
                                        | "previewCode"
                                        | "logoSrc"
                                )
                        );
                        let default = matches!(attr, Value::Null)
                            || attr == Value::String(String::new())
                            || attr == Value::Bool(false)
                            || (name == "indent" && attr == Value::from(0))
                            || (name == "numbered"
                                && node_type == "heading"
                                && attr == Value::Bool(true))
                            || ((name == "colspan" || name == "rowspan" || name == "start")
                                && attr == Value::from(1))
                            || (name == "placement" && attr == "htbp")
                            || (name == "environment"
                                && (attr == "equation" || attr == "tikzpicture"))
                            || (name == "orientation" && attr == "keep")
                            || (name == "breakType" && attr == "page")
                            || (name == "columns"
                                && attr == Value::from(1)
                                && node_type == "pageBreak")
                            || (name == "command" && (attr == "cite" || attr == "ac"))
                            || (name == "kind" && node_type == "crossReference" && attr == "ref");
                        if ignored || default {
                            continue;
                        }
                        let attr = match (name.as_str(), &attr) {
                            ("color" | "backgroundColor", Value::String(color)) => {
                                Value::String(color.to_uppercase())
                            }
                            // Unterabbildungen: Bildquelle wird beim Export zur Datei
                            ("items", Value::Array(items)) => Value::Array(
                                items
                                    .iter()
                                    .map(|item| {
                                        let mut item =
                                            item.as_object().cloned().unwrap_or_default();
                                        item.retain(|key, value| {
                                            !matches!(
                                                key.as_str(),
                                                "src" | "alt" | "title" | "latexPath"
                                            ) && !value.is_null()
                                                && *value != Value::String(String::new())
                                        });
                                        Value::Object(item)
                                    })
                                    .collect(),
                            ),
                            ("lineHeight", Value::String(text)) => Value::String(text.clone()),
                            _ => attr.clone(),
                        };
                        attrs.insert(name, attr);
                    }
                    if !attrs.is_empty() {
                        result.insert(key.clone(), Value::Object(attrs));
                    }
                } else {
                    result.insert(key.clone(), normalize(item, &node_type));
                }
            }
            Value::Object(result)
        }
        other => other.clone(),
    }
}

#[test]
fn full_document_round_trips_through_latex() {
    let doc = fixture();
    let settings = DocumentSettings::from_value(&serde_json::json!({
        "bibliography": { "file": "literatur.bib", "style": "ieee" },
        "metadata": { "title": "Test & Titel", "author": "M. Muster" },
        "headerFooter": { "enabled": true, "headerLeft": "{titel}", "footerCenter": "Seite {seite} von {seiten}" }
    }));
    let addon = vec!["\\usepackage{siunitx}".to_string()];
    let exported = export_document(
        &doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &addon,
        },
    );
    assert!(
        exported.warnings.is_empty(),
        "Warnungen: {:?}",
        exported.warnings
    );
    assert_eq!(exported.assets.len(), 1, "eingebettetes Bild als Datei");

    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/visutex-roundtrip");
    std::fs::create_dir_all(out_dir.join("Abbildungen")).unwrap();
    std::fs::write(out_dir.join("doc.tex"), &exported.latex).unwrap();
    for asset in &exported.assets {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&asset.base64)
            .unwrap();
        std::fs::write(out_dir.join(&asset.path), bytes).unwrap();
    }
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/literatur.bib"),
        out_dir.join("literatur.bib"),
    )
    .unwrap();

    let imported = import_latex(&exported.latex, &settings);
    // Einzige erwartete Meldung: der absichtliche Roh-LaTeX-Block (minipage).
    assert!(
        imported
            .warnings
            .iter()
            .all(|warning| warning.starts_with("1 Abschnitt(e)")),
        "Import-Warnungen: {:?}",
        imported.warnings
    );
    assert_eq!(
        imported.settings_patch["bibliography"]["file"],
        "literatur.bib"
    );

    let original = normalize(&doc, "doc");
    let round_tripped = normalize(&imported.doc, "doc");
    let left = original["content"].as_array().unwrap();
    let right = round_tripped["content"].as_array().unwrap();
    let mut differences = Vec::new();
    for index in 0..left.len().max(right.len()) {
        if left.get(index) != right.get(index) {
            differences.push(format!(
                "Block {index}:\n  vorher:  {}\n  nachher: {}",
                left.get(index).map(Value::to_string).unwrap_or_default(),
                right.get(index).map(Value::to_string).unwrap_or_default()
            ));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));

    // Zweiter Durchlauf muss identisches LaTeX liefern (stabiler Export).
    let again = export_document(
        &imported.doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &addon,
        },
    );
    assert_eq!(
        again.body.replace("eingebettet-", ""),
        exported.body.replace("eingebettet-", "")
    );

    // Deutscher IEEE-Stil: eigene .bst wird mitgeschrieben (CI kompiliert doc-de.tex mit TeX Live)
    let mut german = settings.clone();
    german.bibliography.style = "ieee-de".into();
    let exported_de = export_document(
        &doc,
        &ExportOptions {
            settings: &german,
            custom_preamble: None,
            addon_preamble: &addon,
        },
    );
    assert!(exported_de
        .latex
        .contains(r"\bibliographystyle{visutex-ieee-de}"));
    std::fs::write(out_dir.join("doc-de.tex"), &exported_de.latex).unwrap();
    let written =
        visutex_lib::core::support::write_files(&exported_de.latex, &out_dir, true).unwrap();
    assert_eq!(written, vec!["visutex-ieee-de.bst".to_string()]);
    let imported_de = import_latex(&exported_de.latex, &german);
    assert_eq!(
        imported_de.settings_patch["bibliography"]["style"],
        "ieee-de"
    );
}

#[test]
fn foreign_thesis_template_imports_without_losing_content() {
    // Private Hochschulvorlage des Nutzers (nicht versioniert) – fehlt sie, wird übersprungen.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let Some(source) = [
        "Vorlagen_Test_TEX/Sonstiges/vorlage_fhv_v7.tex",
        "vorlage_fhv_v7.tex",
    ]
    .iter()
    .find_map(|path| std::fs::read_to_string(root.join(path)).ok()) else {
        return;
    };
    let settings = DocumentSettings::default();
    let imported = import_latex(&source, &settings);
    let types: Vec<&str> = imported.doc["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["type"].as_str())
        .collect();
    // Tabellen/Abbildungen mit Kurzbeschriftung (\\caption[kurz]{lang}) bleiben bewusst Roh-LaTeX.
    for expected in [
        "heading",
        "paragraph",
        "orderedList",
        "mathBlock",
        "directoryBlock",
        "blockquote",
        "rawLatexBlock",
    ] {
        assert!(types.contains(&expected), "{expected} fehlt: {types:?}");
    }
    assert!(imported
        .preamble
        .as_deref()
        .unwrap_or("")
        .contains("\\documentclass[a4paper,12pt,twoside]{scrreprt}"));
    // Mit eigener (Fremd-)Präambel exportiert ergibt sich wieder ein vollständiges Dokument.
    let exported = export_document(
        &imported.doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: imported.preamble.as_deref(),
            addon_preamble: &[],
        },
    );
    assert!(exported
        .latex
        .starts_with("\\documentclass[a4paper,12pt,twoside]{scrreprt}"));
    for fragment in [
        "\\EUR{12345,68}",
        "\\cite[vgl.][Kapitel 2]{bathe_finite-elemente-methoden_1990}",
        "\\begin{eqnarray*}",
        "\\printbibliography",
    ] {
        assert!(
            exported.latex.contains(fragment),
            "{fragment} fehlt im Export"
        );
    }
}

#[test]
fn long_table_breaks_across_pages_and_round_trips() {
    let cell = |kind: &str, text: &str| serde_json::json!({ "type": kind, "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": text }] }] });
    let mut rows = vec![
        serde_json::json!({ "type": "tableRow", "content": [cell("tableHeader", "Nr"), cell("tableHeader", "Wert")] }),
    ];
    for index in 1..=40 {
        rows.push(serde_json::json!({ "type": "tableRow", "content": [cell("tableCell", &index.to_string()), cell("tableCell", "Messung")] }));
    }
    let doc = serde_json::json!({ "type": "doc", "content": [{
        "type": "table",
        "attrs": { "breakAcrossPages": true, "caption": "Lange Messreihe", "label": "tab:lang", "tableStyle": "booktabs" },
        "content": rows
    }] });
    let settings = DocumentSettings::default();
    let options = ExportOptions {
        settings: &settings,
        custom_preamble: None,
        addon_preamble: &[],
    };
    let first = export_document(&doc, &options);
    for fragment in [
        r"\usepackage{longtable}",
        r"\begin{longtable}",
        r"\caption{Lange Messreihe}\label{tab:lang}\\",
        r"\endfirsthead",
        r"\endhead",
        r"\end{longtable}",
    ] {
        assert!(
            first.latex.contains(fragment),
            "{fragment} fehlt:\n{}",
            first.body
        );
    }
    // keine Gleitumgebung (longtable darf nicht in table stehen)
    assert!(!first.body.contains(r"\begin{table}"));
    let imported = import_latex(&first.latex, &settings);
    let table = &imported.doc["content"][0];
    assert_eq!(table["type"], "table", "{}", imported.doc);
    assert_eq!(table["attrs"]["breakAcrossPages"], true);
    assert_eq!(table["attrs"]["caption"], "Lange Messreihe");
    assert_eq!(table["content"].as_array().map(Vec::len), Some(41));
    let again = export_document(
        &imported.doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: imported.preamble.as_deref(),
            addon_preamble: &[],
        },
    );
    assert_eq!(again.body, first.body);
}

#[test]
fn subfigures_import_from_foreign_code_and_export_stably() {
    let source = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/subfigures.tex"),
    )
    .expect("Fixture lesbar");
    let settings = DocumentSettings::default();
    let imported = import_latex(&source, &settings);
    let node = imported.doc["content"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["type"] == "subfigures")
        .unwrap_or_else(|| panic!("keine Unterabbildungen: {}", imported.doc));
    let items = node["attrs"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["caption"], "Vorher");
    assert_eq!(items[0]["label"], "fig:vorher");
    assert_eq!(items[0]["position"], "b");
    assert_eq!(items[0]["boxPercent"], 45);
    assert_eq!(items[1]["latexPath"], "bilder/nachher.png");
    assert_eq!(node["attrs"]["caption"], "Vergleich");
    assert_eq!(node["attrs"]["label"], "fig:vergleich");

    // Unverändert: Originalcode bleibt erhalten
    let options = ExportOptions {
        settings: &settings,
        custom_preamble: imported.preamble.as_deref(),
        addon_preamble: &[],
    };
    let unchanged = export_document(&imported.doc, &options);
    assert!(unchanged
        .body
        .contains(r"\begin{subfigure}[b]{0.45\textwidth}"));

    // Bearbeitet: neu erzeugt, und der erzeugte Code ist selbst stabil
    let mut doc = imported.doc.clone();
    for block in doc["content"].as_array_mut().unwrap() {
        if block["type"] == "subfigures" {
            block["attrs"]["items"][0]["caption"] = Value::from("Vorher (neu)");
            if let Some(attrs) = block["attrs"].as_object_mut() {
                attrs.remove("sourceLatex");
            }
        }
    }
    let plain = DocumentSettings::default();
    let generated = export_document(
        &doc,
        &ExportOptions {
            settings: &plain,
            custom_preamble: None,
            addon_preamble: &[],
        },
    );
    for fragment in [
        r"\usepackage{subcaption}",
        r"\begin{subfigure}[b]{0.45\linewidth}",
        r"\caption{Vorher (neu)}",
        r"\label{fig:nachher}",
        r"\hfill",
        r"\caption{Vergleich}",
    ] {
        assert!(
            generated.latex.contains(fragment),
            "{fragment} fehlt:\n{}",
            generated.body
        );
    }
    let again = import_latex(&generated.latex, &plain);
    let reexported = export_document(
        &again.doc,
        &ExportOptions {
            settings: &plain,
            custom_preamble: again.preamble.as_deref(),
            addon_preamble: &[],
        },
    );
    assert_eq!(reexported.body, generated.body);
    let analysis = visutex_lib::core::analysis::analyze(&again.doc);
    let labels: Vec<&str> = analysis.labels.iter().map(|l| l.label.as_str()).collect();
    for label in ["fig:vorher", "fig:nachher", "fig:vergleich"] {
        assert!(labels.contains(&label), "{label} fehlt in {labels:?}");
    }
}

#[test]
fn pdfa_setting_writes_document_metadata_and_imports_back() {
    let doc = serde_json::json!({ "type": "doc", "content": [
        { "type": "paragraph", "content": [{ "type": "text", "text": "Archiv" }] }
    ] });
    let settings = DocumentSettings::from_value(&serde_json::json!({
        "language": "english",
        "metadata": { "title": "Arbeit", "pdfStandard": "a-2b" }
    }));
    let exported = export_document(
        &doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: None,
            addon_preamble: &[],
        },
    );
    let metadata_line = exported
        .latex
        .lines()
        .position(|line| line == r"\DocumentMetadata{pdfstandard=A-2b, lang=en-GB}")
        .unwrap_or_else(|| panic!("keine DocumentMetadata-Zeile:\n{}", exported.latex));
    let class_line = exported
        .latex
        .lines()
        .position(|line| line.starts_with(r"\documentclass"))
        .unwrap();
    assert!(metadata_line < class_line);
    let imported = import_latex(&exported.latex, &DocumentSettings::default());
    assert_eq!(imported.settings_patch["metadata"]["pdfStandard"], "a-2b");
    // ungültige Angaben werden verworfen
    let invalid =
        DocumentSettings::from_value(&serde_json::json!({ "metadata": { "pdfStandard": "x-9" } }));
    assert_eq!(invalid.metadata.pdf_standard, "");
}

/// R4: Ein per `replace_args` + `patch_block_source` geändertes Argument ändert im `.tex`
/// genau diese Zeichen (der Rest des Fremddokuments bleibt zeichengleich); zweiter
/// Import/Export ist stabil.
#[test]
fn argument_edit_changes_only_that_span() {
    use visutex_lib::core::export::patch_block_source;
    use visutex_lib::core::signatures::{all_signatures, parse_with, replace_args, ArgChange};

    fn find_inline<'a>(node: &'a mut Value, prefix: &str) -> Option<&'a mut Value> {
        if node["type"] == "rawLatexInline"
            && node["attrs"]["latex"]
                .as_str()
                .is_some_and(|latex| latex.starts_with(prefix))
        {
            return Some(node);
        }
        node.get_mut("content")?
            .as_array_mut()?
            .iter_mut()
            .find_map(|child| find_inline(child, prefix))
    }

    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/fremd/eigene-befehle.tex");
    let original = std::fs::read_to_string(path).expect("Fixture lesbar");
    // Auch mit Kapitelstruktur (report): `has_chapters` kommt aus der Präambel, nicht fest
    for class in ["article", "report"] {
        let source = original.replacen("{article}", &format!("{{{class}}}"), 1);
        edit_and_check(&source, class);
    }

    fn edit_and_check(source: &str, class: &str) {
        let settings = DocumentSettings::default();
        let export = |doc: &Value, preamble: &Option<String>| {
            export_document(
                doc,
                &ExportOptions {
                    settings: &settings,
                    custom_preamble: preamble.as_deref(),
                    addon_preamble: &[],
                },
            )
            .latex
        };
        let imported = import_latex(source, &settings);
        assert_eq!(
            export(&imported.doc, &imported.preamble),
            source,
            "unverändert zeichengleich ({class})"
        );
        let preamble = imported.preamble.clone().unwrap_or_default();
        let mut checked = 0;
        for prefix in [
            r"\bewertung",
            r"\hinweis{Befehl in der Liste}",
            r"\hinweis[Tipp]",
            r"\paketbefehl",
        ] {
            let mut doc = imported.doc.clone();
            let blocks = doc["content"].as_array().cloned().unwrap_or_default();
            let mut done = false;
            for (index, block) in blocks.iter().enumerate() {
                let mut block = block.clone();
                let Some(node) = find_inline(&mut block, prefix) else {
                    continue;
                };
                let old = node["attrs"]["latex"].as_str().unwrap().to_string();
                let signatures = all_signatures(&preamble, &imported.doc, Vec::new());
                let (signature, invocation) =
                    parse_with(&old, &signatures).unwrap_or_else(|| panic!("zerlegbar: {old}"));
                let index_of_first_mandatory = signature
                    .args
                    .iter()
                    .position(|arg| arg.kind == visutex_lib::core::signatures::ArgKind::Mandatory)
                    .expect("Pflichtargument");
                let new = replace_args(
                    &old,
                    &invocation,
                    &signature,
                    &[ArgChange {
                        plain: false,
                        index: index_of_first_mandatory,
                        value: Some("NEUER WERT".into()),
                    }],
                )
                .expect("ersetzbar");
                assert_ne!(old, new);
                node["attrs"]["latex"] = Value::String(new.clone());
                let had_source = block["attrs"]["sourceLatex"].is_string();
                doc["content"][index] = block.clone();
                let (patched_block, patched) = patch_block_source(
                    &doc,
                    index,
                    &old,
                    &new,
                    &settings,
                    imported.preamble.as_deref(),
                );
                assert_eq!(
                    patched, had_source,
                    "geflickt, wenn Original vorhanden ({class})"
                );
                doc["content"][index] = patched_block;
                let exported = export(&doc, &imported.preamble);
                assert_eq!(
                    exported,
                    source.replacen(&old, &new, 1),
                    "nur die geänderte Stelle darf sich ändern ({prefix}, {class})"
                );
                // zweiter Import/Export stabil
                let again = import_latex(&exported, &settings);
                assert_eq!(export(&again.doc, &again.preamble), exported);
                done = true;
                checked += 1;
                break;
            }
            assert!(done, "Stelle nicht gefunden: {prefix}");
        }
        assert_eq!(checked, 4);
    }
}

/// R4: Zwei gleiche Aufrufe im selben Block (Liste): es wird nichts geflickt, damit nicht beide
/// Stellen im Original geändert werden, der Editor aber nur eine zeigt. Der Export bleibt
/// konsistent mit dem Editor (eine neue, eine alte Stelle).
#[test]
fn patch_aborts_for_duplicate_fragments_in_one_block() {
    use visutex_lib::core::export::patch_block_source;

    fn find_inline<'a>(node: &'a mut Value, latex: &str) -> Option<&'a mut Value> {
        if node["type"] == "rawLatexInline" && node["attrs"]["latex"] == latex {
            return Some(node);
        }
        node.get_mut("content")?
            .as_array_mut()?
            .iter_mut()
            .find_map(|child| find_inline(child, latex))
    }

    let source = "\\documentclass{article}\n\\newcommand{\\hinweis}[1]{\\textit{#1}}\n\\begin{document}\n\n\\begin{itemize}\n  \\item  Eins \\hinweis{x} % a\n  \\item  Zwei \\hinweis{x} % b\n\\end{itemize}\n\n\\end{document}\n";
    let settings = DocumentSettings::default();
    let export = |doc: &Value, preamble: &Option<String>| {
        export_document(
            doc,
            &ExportOptions {
                settings: &settings,
                custom_preamble: preamble.as_deref(),
                addon_preamble: &[],
            },
        )
        .latex
    };
    let imported = import_latex(source, &settings);
    let mut doc = imported.doc.clone();
    let (index, block) = doc["content"]
        .as_array()
        .unwrap()
        .iter()
        .cloned()
        .enumerate()
        .find(|(_, block)| block["type"] == "bulletList")
        .expect("Liste");
    let mut block = block;
    find_inline(&mut block, "\\hinweis{x}").expect("Aufruf")["attrs"]["latex"] =
        Value::String("\\hinweis{NEU}".into());
    doc["content"][index] = block;
    let (patched_block, patched) = patch_block_source(
        &doc,
        index,
        "\\hinweis{x}",
        "\\hinweis{NEU}",
        &settings,
        imported.preamble.as_deref(),
    );
    assert!(!patched, "zwei gleiche Stellen im Block: nicht flicken");
    doc["content"][index] = patched_block;
    let exported = export(&doc, &imported.preamble);
    assert_eq!(exported.matches("\\hinweis{NEU}").count(), 1, "{exported}");
    assert_eq!(exported.matches("\\hinweis{x}").count(), 1, "{exported}");
}

/// Hilfen für die Flick-Regressionstests (H1/M1 der R4-Prüfung).
mod patch_helpers {
    use serde_json::Value;

    pub fn find_inline<'a>(node: &'a mut Value, latex: &str) -> Option<&'a mut Value> {
        if node["type"] == "rawLatexInline" && node["attrs"]["latex"] == latex {
            return Some(node);
        }
        node.get_mut("content")?
            .as_array_mut()?
            .iter_mut()
            .find_map(|child| find_inline(child, latex))
    }

    /// Hängt `extra` an den Text, der `needle` enthält (wie Tippen im Editor).
    pub fn type_text(node: &mut Value, needle: &str, extra: &str) -> bool {
        if node["type"] == "text" && node["text"].as_str().is_some_and(|t| t.contains(needle)) {
            let text = format!("{}{extra}", node["text"].as_str().unwrap_or(""));
            node["text"] = Value::String(text);
            return true;
        }
        node.get_mut("content")
            .and_then(Value::as_array_mut)
            .is_some_and(|children| children.iter_mut().any(|c| type_text(c, needle, extra)))
    }
}

const PATCH_SOURCE: &str = "\\documentclass{article}\n\\newcommand{\\hinweis}[1]{\\textit{#1}}\n\\begin{document}\n\nEin  Satz mit \\hinweis{x} hier.\n\n\\end{document}\n";

fn export_with(doc: &Value, preamble: &Option<String>, settings: &DocumentSettings) -> String {
    export_document(
        doc,
        &ExportOptions {
            settings,
            custom_preamble: preamble.as_deref(),
            addon_preamble: &[],
        },
    )
    .latex
}

/// H1: Erst Text tippen, dann ein Argument im Dialog ändern: das Flicken darf den getippten Text
/// nicht verschlucken (Block wird neu aufgebaut, `patched == false`).
#[test]
fn patch_keeps_typed_text_before_dialog_edit() {
    use patch_helpers::*;
    use visutex_lib::core::export::patch_block_source;
    let settings = DocumentSettings::default();
    let imported = import_latex(PATCH_SOURCE, &settings);
    let mut doc = imported.doc.clone();
    let index = 0;
    let mut block = doc["content"][index].clone();
    assert!(
        block["attrs"]["sourceLatex"].is_string(),
        "Absatz mit Original"
    );
    assert!(type_text(&mut block, " hier.", " NEUER TEXT"));
    find_inline(&mut block, "\\hinweis{x}").expect("Aufruf")["attrs"]["latex"] =
        Value::String("\\hinweis{y}".into());
    doc["content"][index] = block;
    let (patched_block, patched) = patch_block_source(
        &doc,
        index,
        "\\hinweis{x}",
        "\\hinweis{y}",
        &settings,
        imported.preamble.as_deref(),
    );
    assert!(
        !patched,
        "Original passt nicht mehr zum Knoten: nicht flicken"
    );
    doc["content"][index] = patched_block;
    let exported = export_with(&doc, &imported.preamble, &settings);
    assert!(exported.contains("NEUER TEXT"), "{exported}");
    assert!(exported.contains("\\hinweis{y}"), "{exported}");
}

/// H1: Flicken, dann Text tippen, dann noch einmal flicken – nichts geht verloren.
#[test]
fn patch_then_type_then_patch_keeps_everything() {
    use patch_helpers::*;
    use visutex_lib::core::export::patch_block_source;
    let settings = DocumentSettings::default();
    let imported = import_latex(PATCH_SOURCE, &settings);
    let mut doc = imported.doc.clone();
    let index = 0;
    // 1. Flicken x -> y: Original bleibt erhalten (doppeltes Leerzeichen)
    let mut block = doc["content"][index].clone();
    find_inline(&mut block, "\\hinweis{x}").expect("Aufruf")["attrs"]["latex"] =
        Value::String("\\hinweis{y}".into());
    doc["content"][index] = block;
    let (block, patched) = patch_block_source(
        &doc,
        index,
        "\\hinweis{x}",
        "\\hinweis{y}",
        &settings,
        imported.preamble.as_deref(),
    );
    assert!(patched);
    doc["content"][index] = block;
    assert_eq!(
        export_with(&doc, &imported.preamble, &settings),
        PATCH_SOURCE.replacen("\\hinweis{x}", "\\hinweis{y}", 1)
    );
    // 2. Tippen
    let mut block = doc["content"][index].clone();
    assert!(type_text(&mut block, " hier.", " NEUER TEXT"));
    // 3. Flicken y -> z: darf den getippten Text nicht verlieren
    find_inline(&mut block, "\\hinweis{y}").expect("Aufruf")["attrs"]["latex"] =
        Value::String("\\hinweis{z}".into());
    doc["content"][index] = block;
    let (block, patched) = patch_block_source(
        &doc,
        index,
        "\\hinweis{y}",
        "\\hinweis{z}",
        &settings,
        imported.preamble.as_deref(),
    );
    assert!(!patched);
    doc["content"][index] = block;
    let exported = export_with(&doc, &imported.preamble, &settings);
    assert!(exported.contains("NEUER TEXT"), "{exported}");
    assert!(exported.contains("\\hinweis{z}"), "{exported}");
    assert!(!exported.contains("\\hinweis{y}"), "{exported}");
}

/// M1: Umgebungen (`aufgabe`, `kasten`) werden geflickt; der Rest (Einrückung) bleibt zeichengleich.
#[test]
fn patch_environment_arguments_keeps_indentation() {
    use visutex_lib::core::export::patch_block_source;
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/fremd/eigene-befehle.tex");
    let source = std::fs::read_to_string(path).expect("Fixture lesbar");
    let settings = DocumentSettings::default();
    let imported = import_latex(&source, &settings);
    for (name, old_args, new_args) in [
        ("aufgabe", "[Übung]{7}", "[Übung]{8}"),
        ("kasten", "{Merksatz}", "{Neu}"),
    ] {
        let mut doc = imported.doc.clone();
        let index = doc["content"]
            .as_array()
            .unwrap()
            .iter()
            .position(|b| b["type"] == "environmentBlock" && b["attrs"]["name"] == name)
            .unwrap_or_else(|| panic!("Umgebung {name}"));
        assert_eq!(doc["content"][index]["attrs"]["args"], old_args);
        doc["content"][index]["attrs"]["args"] = Value::String(new_args.into());
        let old = format!("\\begin{{{name}}}{old_args}");
        let new = format!("\\begin{{{name}}}{new_args}");
        let (block, patched) = patch_block_source(
            &doc,
            index,
            &old,
            &new,
            &settings,
            imported.preamble.as_deref(),
        );
        assert!(patched, "{name}: Umgebung geflickt");
        doc["content"][index] = block;
        assert_eq!(
            export_with(&doc, &imported.preamble, &settings),
            source.replacen(&old, &new, 1),
            "{name}: nur die Kopfzeile ändert sich"
        );
    }
}

// ------------------------------------------------------------------ Add-on-API (AD-6, Plan D.1)

use visutex_lib::core::addon_api::{
    blocks_view, inherit_leading_gap, latex_to_blocks, locate_latex_edit,
};

fn addon_settings() -> DocumentSettings {
    DocumentSettings::from_value(&serde_json::json!({
        "bibliography": { "file": "literatur.bib", "style": "ieee" },
        "metadata": { "title": "Test & Titel", "author": "M. Muster" },
        "headerFooter": { "enabled": true, "headerLeft": "{titel}", "footerCenter": "Seite {seite} von {seiten}" }
    }))
}

/// Block `index` durch `blocks` ersetzen (wie `document.replaceBlocks` im Fenster).
fn replace_block(doc: &Value, index: usize, mut blocks: Vec<Value>) -> Value {
    let mut changed = doc.clone();
    inherit_leading_gap(doc["content"].get(index), &mut blocks);
    if let Some(content) = changed["content"].as_array_mut() {
        content.splice(index..=index, blocks);
    }
    changed
}

/// Block *k* mit seinem eigenen LaTeX ersetzen → Export byte-gleich zum Original (Quelltreue).
#[test]
fn addon_replace_block_with_own_latex_keeps_export_byte_equal() {
    let doc = fixture();
    let settings = addon_settings();
    let options = ExportOptions {
        settings: &settings,
        custom_preamble: None,
        addon_preamble: &[],
    };
    let before = export_document(&doc, &options).latex;
    let list = blocks_view(&doc, &options, None);
    assert_eq!(list.blocks.len(), doc["content"].as_array().unwrap().len());
    let mut failures = Vec::new();
    let mut checked = 0;
    for block in &list.blocks {
        if !block.exact {
            continue;
        }
        if block.latex.contains("VisuTeX-begin: sectionbreak") {
            // Zustandsabhängig: wird bewusst abgelehnt (nur Code-Ansicht)
            let error = latex_to_blocks(&block.latex, &settings, None, Some(&before)).unwrap_err();
            assert_eq!(error.code, -32024, "{}", error.message);
            continue;
        }
        checked += 1;
        let parsed = match latex_to_blocks(&block.latex, &settings, None, Some(&before)) {
            Ok(parsed) => parsed,
            Err(error) => {
                failures.push(format!(
                    "Block {} ({}): {}",
                    block.index, block.kind, error.message
                ));
                continue;
            }
        };
        let changed = replace_block(&doc, block.index, parsed.blocks);
        let after = export_document(&changed, &options).latex;
        if after != before {
            let at = before
                .lines()
                .zip(after.lines())
                .position(|(a, b)| a != b)
                .map_or(0, |line| line + 1);
            failures.push(format!(
                "Block {} ({}): Export weicht ab (Zeile {at})\n  LaTeX: {:?}",
                block.index, block.kind, block.latex
            ));
        }
    }
    assert!(checked > 10, "zu wenige Blöcke geprüft: {checked}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `editLatex` an einem Wort in einem Absatz → Export unterscheidet sich nur in dieser Zeile.
#[test]
fn addon_edit_latex_changes_only_that_line() {
    let doc = fixture();
    let settings = addon_settings();
    let options = ExportOptions {
        settings: &settings,
        custom_preamble: None,
        addon_preamble: &[],
    };
    let before = export_document(&doc, &options).latex;
    let list = blocks_view(&doc, &options, None);
    let block_lines: Vec<[u32; 2]> = list
        .blocks
        .iter()
        .map(|block| block.lines.unwrap_or([0, 0]))
        .collect();
    let mut tested = 0;
    for block in list
        .blocks
        .iter()
        .filter(|b| b.kind == "paragraph" && b.exact)
    {
        // erstes alphabetisches Wort (≥ 6 Buchstaben), das im ganzen Dokument genau einmal vorkommt
        let word = block
            .latex
            .split(|c: char| !c.is_alphabetic())
            .find(|word| word.chars().count() >= 6 && before.matches(*word).count() == 1);
        let Some(word) = word else { continue };
        let edit = locate_latex_edit(&before, &block_lines, word).expect("eindeutig");
        assert_eq!(edit.block, block.index);
        let new_block = edit.edited_block(&before, "ERSETZT").expect("Block");
        let parsed =
            latex_to_blocks(&new_block, &settings, None, Some(&before)).expect("Fragment-Import");
        let changed = replace_block(&doc, block.index, parsed.blocks);
        let after = export_document(&changed, &options).latex;
        assert_eq!(before.lines().count(), after.lines().count(), "{word}");
        let different: Vec<(usize, &str, &str)> = before
            .lines()
            .zip(after.lines())
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(line, (a, b))| (line + 1, a, b))
            .collect();
        assert_eq!(different.len(), 1, "Wort „{word}“: {different:?}");
        assert!(different[0].2.contains("ERSETZT") && !different[0].2.contains(word));
        tested += 1;
    }
    assert!(
        tested > 0,
        "kein Absatz mit eindeutigem Wort in der Fixture"
    );
}

/// Alle Knoten eines Dokuments mit ihrer Änderungsmarke (Art, Kürzel, Kommentar) und ihrem Text.
fn tracked_nodes(node: &Value, out: &mut Vec<(String, String, String, String)>) {
    if let Some(mark) = node["marks"]
        .as_array()
        .and_then(|marks| marks.iter().find(|mark| mark["type"] == "trackedChange"))
    {
        let attrs = &mark["attrs"];
        let text = node["text"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("<{}>", node["type"].as_str().unwrap_or("")));
        out.push((
            attrs["kind"].as_str().unwrap_or("").to_string(),
            attrs["author"].as_str().unwrap_or("").to_string(),
            attrs["comment"].as_str().unwrap_or("").to_string(),
            text,
        ));
    }
    for child in node["content"].as_array().into_iter().flatten() {
        tracked_nodes(child, out);
    }
}

/// R2.1: `\added`/`\deleted`/`\replaced` (Paket changes) werden zu Änderungsmarken und zurück.
#[test]
fn tracked_changes_export_and_import() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/fremd/aenderungen.tex");
    let source = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let settings = DocumentSettings::default();
    let imported = import_latex(&source, &settings);
    let mut found = Vec::new();
    tracked_nodes(&imported.doc, &mut found);
    let has = |kind: &str, author: &str, text: &str| {
        found
            .iter()
            .any(|(k, a, _, t)| k == kind && a == author && t == text)
    };
    assert!(
        has("added", "AB", "wurde dreimal wiederholt und"),
        "{found:?}"
    );
    assert!(has("deleted", "SS", "sehr"), "{found:?}");
    assert!(has("replacedNew", "AB", "verwenden"), "{found:?}");
    assert!(has("replacedOld", "AB", "benutzen"), "{found:?}");
    assert!(has("deleted", "AB", "der Arbeit "), "{found:?}");
    assert!(
        has("deleted", "AB", "<citation>"),
        "Zitat in der Löschung: {found:?}"
    );
    assert!(has("added", "SS", "fetter"), "{found:?}");
    assert!(
        has("added", "AB", "hier"),
        "Leerraum vor den Argumenten: {found:?}"
    );
    assert!(has("added", "", "anonym eingefügt"), "{found:?}");
    assert!(found
        .iter()
        .any(|(kind, _, comment, _)| kind == "replacedNew" && comment == "Bitte, einheitlich"));
    // Autoren aus der Präambel
    let authors = &imported.settings_patch["review"]["authors"];
    assert_eq!(authors[0]["id"], "AB");
    assert_eq!(authors[0]["name"], "Anna Betreuerin");
    assert_eq!(authors[0]["color"], "orange");
    assert_eq!(authors[1]["id"], "SS");
    assert_eq!(imported.settings_patch["review"]["markup"], "draft");

    // Unverändert exportiert = Original (Quelltreue über sourceLatex)
    let patched = settings.with_patch(&imported.settings_patch);
    let options = ExportOptions {
        settings: &patched,
        custom_preamble: imported.preamble.as_deref(),
        addon_preamble: &[],
    };
    let exported = export_document(&imported.doc, &options);
    let collapse = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(collapse(&exported.latex), collapse(&source));

    // Ohne Originalcode erzeugt: dieselben Änderungen, zweiter Durchlauf stabil
    fn strip_source(node: &mut Value) {
        if let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut) {
            attrs.remove("sourceLatex");
            attrs.remove("sourceKey");
        }
        if let Some(children) = node.get_mut("content").and_then(Value::as_array_mut) {
            children.iter_mut().for_each(strip_source);
        }
    }
    let mut generated_doc = imported.doc.clone();
    strip_source(&mut generated_doc);
    let generated = export_document(&generated_doc, &options);
    assert!(
        generated
            .body
            .contains(r"\replaced[id=AB,comment={Bitte, einheitlich}]{verwenden}{benutzen}"),
        "Optionen wörtlich: {}",
        generated.body
    );
    assert!(
        generated
            .body
            .contains(r"\deleted[id=AB]{der Arbeit {\cite{knuth}}}"),
        "{}",
        generated.body
    );
    assert!(
        generated
            .body
            .contains(r"\added[id=SS]{ein \textbf{fetter} Zusatz}"),
        "{}",
        generated.body
    );
    // (einzige erwartete Meldung: Zitat ohne .bib-Datei im synthetischen Dokument)
    assert!(
        generated
            .warnings
            .iter()
            .all(|warning| warning.contains(".bib-Datei")),
        "{:?}",
        generated.warnings
    );
    let again = import_latex(&generated.latex, &settings);
    let mut found_again = Vec::new();
    tracked_nodes(&again.doc, &mut found_again);
    assert_eq!(found, found_again);

    // Ohne Paket changes: eigene Makros bleiben Roh-LaTeX
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/fremd/aenderungen-eigene-makros.tex");
    let own = import_latex(&std::fs::read_to_string(path).unwrap(), &settings);
    let mut none = Vec::new();
    tracked_nodes(&own.doc, &mut none);
    assert!(none.is_empty(), "{none:?}");
    assert!(own.doc.to_string().contains(r"\\added{eigenem Makro}"));
    assert!(own.settings_patch.get("review").is_none());
}

/// Review H1: Fremddokument mit eigenem `\added`/`\deleted` (ohne `changes`) + neue Änderung →
/// VisuTeX lädt `changes` mit `commandnameprefix=always` und schreibt `\chadded`; nach dem
/// Wiederöffnen bleiben die eigenen Makros Roh-LaTeX, nur die neue Änderung ist eine Marke.
#[test]
fn tracked_changes_with_own_added_macro_use_prefixed_commands() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/fremd/aenderungen-eigene-makros.tex");
    let source = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let settings = DocumentSettings::default();
    let imported = import_latex(&source, &settings);
    let mut doc = imported.doc.clone();
    let paragraph = doc["content"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|node| node["type"] == "paragraph")
        .expect("Absatz");
    paragraph["content"].as_array_mut().unwrap().push(serde_json::json!({
        "type": "text",
        "text": " Neu",
        "marks": [{ "type": "trackedChange", "attrs": {
            "kind": "added", "author": "AB", "comment": "", "group": "", "options": "", "date": ""
        } }]
    }));
    let patched = settings.with_patch(&imported.settings_patch);
    let options = ExportOptions {
        settings: &patched,
        custom_preamble: imported.preamble.as_deref(),
        addon_preamble: &[],
    };
    let exported = export_document(&doc, &options);
    assert!(
        exported.preamble.contains(
            "\\PassOptionsToPackage{commandnameprefix=always,commentmarkup=margin}{changes}\n\\usepackage{changes}"
        ),
        "{}",
        exported.preamble
    );
    assert!(exported.preamble.contains(r"\definechangesauthor{AB}"));
    assert!(
        exported.body.contains(r"\chadded[id=AB]{ Neu}"),
        "{}",
        exported.body
    );
    assert!(exported.body.contains(r"\added{eigenem Makro}"));
    assert!(exported.body.contains(r"\deleted{verstecktem Text}"));
    // Eigene Präambelzeilen bleiben unverändert erhalten.
    assert!(exported
        .preamble
        .starts_with(source.split("\\begin{document}").next().unwrap().trim_end()));

    // Wiederöffnen: nur `\chadded` ist eine Änderung, die eigenen Makros bleiben Roh-LaTeX.
    let again = import_latex(&exported.latex, &settings);
    let mut found = Vec::new();
    tracked_nodes(&again.doc, &mut found);
    assert_eq!(
        found,
        vec![(
            "added".to_string(),
            "AB".to_string(),
            String::new(),
            " Neu".to_string()
        )]
    );
    let text = again.doc.to_string();
    assert!(text.contains(r"\\added{eigenem Makro}"), "{text}");
    assert!(text.contains(r"\\deleted{verstecktem Text}"), "{text}");
    // Zweiter Export: gleiche Präambel (kein zweites `changes`), gleicher Körper
    let patched = settings.with_patch(&again.settings_patch);
    let options = ExportOptions {
        settings: &patched,
        custom_preamble: again.preamble.as_deref(),
        addon_preamble: &[],
    };
    let second = export_document(&again.doc, &options);
    assert_eq!(second.latex, exported.latex);
}

/// Erster Absatz (auch in Einbinde-Bereichen), dessen Text `needle` enthält.
fn paragraph_with<'a>(node: &'a mut Value, needle: &str) -> Option<&'a mut Value> {
    if node["type"] == "paragraph" && node.to_string().contains(needle) {
        return Some(node);
    }
    node.get_mut("content")?
        .as_array_mut()?
        .iter_mut()
        .find_map(|child| paragraph_with(child, needle))
}

/// Review M6 H-1: eigene `\added`/`\deleted` stehen in `\input{makros}` (für VisuTeX unsichtbar) und
/// werden auch in einer eingebundenen Teildatei benutzt. Öffnen wie in der App (`includes::expand`),
/// neue Änderung in der Teildatei, Speichern (`includes::split`), Wiederöffnen: Nur die neue Änderung
/// ist eine Marke (`\chadded`), die eigenen Aufrufe bleiben Roh-LaTeX und unverändert – „Alle
/// annehmen/ablehnen“ kann sie nicht löschen. Die Teildatei allein (ohne Präambel) zeigt keine Marken.
#[test]
fn tracked_changes_with_macros_from_input_file_and_partial_files() {
    use visutex_lib::core::includes;
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/fremd/aenderungen-input");
    let source = std::fs::read_to_string(root.join("haupt.tex"))
        .unwrap()
        .replace("\r\n", "\n");
    let settings = DocumentSettings::default();
    let expanded = includes::expand(&source, &root);
    assert_eq!(expanded.files, vec!["kapitel.tex".to_string()]);
    let imported = import_latex(&expanded.latex, &settings);
    let mut found = Vec::new();
    tracked_nodes(&imported.doc, &mut found);
    assert!(
        found.is_empty(),
        "eigene Makros sind keine Änderungen: {found:?}"
    );

    // Unverändert gespeichert = Original, Teildatei unverändert
    let patched = settings.with_patch(&imported.settings_patch);
    let options = ExportOptions {
        settings: &patched,
        custom_preamble: imported.preamble.as_deref(),
        addon_preamble: &[],
    };
    let unchanged = export_document(&imported.doc, &options);
    let (main, parts) = includes::split(&unchanged.latex);
    let collapse = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(collapse(&main), collapse(&source));
    let original_part = std::fs::read_to_string(root.join("kapitel.tex"))
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(parts.len(), 1);
    assert_eq!(collapse(&parts[0].content), collapse(&original_part));

    // Neue Änderung in der Teildatei
    let mut doc = imported.doc.clone();
    let paragraph = paragraph_with(&mut doc, "Teildatei mit").expect("Absatz der Teildatei");
    paragraph["content"].as_array_mut().unwrap().push(serde_json::json!({
        "type": "text",
        "text": " Neu",
        "marks": [{ "type": "trackedChange", "attrs": {
            "kind": "added", "author": "AB", "comment": "", "group": "", "options": "", "date": ""
        } }]
    }));
    let exported = export_document(&doc, &options);
    assert!(
        exported.preamble.contains(
            "\\PassOptionsToPackage{commandnameprefix=always,commentmarkup=margin}{changes}\n\\usepackage{changes}\n\\providecommand{\\chadded}{\\added}"
        ),
        "{}",
        exported.preamble
    );
    assert!(exported.preamble.contains("\\input{makros}"));
    let (main, parts) = includes::split(&exported.latex);
    assert!(main.contains("\\added{eigenem Makro}"), "{main}");
    assert!(main.contains("\\input{kapitel}"), "{main}");
    let part = &parts[0].content;
    assert!(part.contains("\\chadded[id=AB]{ Neu}"), "{part}");
    assert!(part.contains("\\added{betontem Text}"), "{part}");
    assert!(part.contains("\\deleted{verstecktem Text}"), "{part}");
    assert!(!part.contains("\\added[id="), "{part}");

    // Wiederöffnen der gespeicherten Dateien: nur `\chadded` ist eine Marke
    let saved = std::env::temp_dir().join(format!("visutex-h1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&saved);
    std::fs::create_dir_all(&saved).unwrap();
    std::fs::write(saved.join("haupt.tex"), &main).unwrap();
    std::fs::write(saved.join(&parts[0].path), part).unwrap();
    let reopened = includes::expand(&main, &saved);
    let again = import_latex(&reopened.latex, &settings);
    let mut found = Vec::new();
    tracked_nodes(&again.doc, &mut found);
    assert_eq!(
        found,
        vec![(
            "added".to_string(),
            "AB".to_string(),
            String::new(),
            " Neu".to_string()
        )]
    );
    let text = again.doc.to_string();
    for own in [
        r"\\added{eigenem Makro}",
        r"\\added{betontem Text}",
        r"\\deleted{verstecktem Text}",
    ] {
        assert!(text.contains(own), "{own}: {text}");
    }
    // Zweiter Export stabil
    let patched = settings.with_patch(&again.settings_patch);
    let second = export_document(
        &again.doc,
        &ExportOptions {
            settings: &patched,
            custom_preamble: again.preamble.as_deref(),
            addon_preamble: &[],
        },
    );
    assert_eq!(collapse(&second.latex), collapse(&exported.latex));
    assert_eq!(collapse(&second.latex), collapse(&reopened.latex));

    // Teildatei allein geöffnet (ohne Präambel): Bedeutung von `\added` unbekannt → Roh-LaTeX; nur die
    // VisuTeX-Schreibweise `\chadded` ist eine Änderung (Review-Nachprüfung M-2).
    for (body, expected) in [(original_part.as_str(), 0), (part.as_str(), 1)] {
        let alone = import_latex(body, &settings);
        assert!(alone.preamble.is_none());
        let mut found = Vec::new();
        tracked_nodes(&alone.doc, &mut found);
        assert_eq!(found.len(), expected, "{found:?}");
        assert!(alone.doc.to_string().contains(r"\\added{betontem Text}"));
    }
    let _ = std::fs::remove_dir_all(&saved);
}

/// Review-Nachprüfung M-2: Eine Teildatei ohne Präambel, allein geöffnet, bleibt beim Speichern eine
/// Teildatei – nur der Inhalt, keine erzeugte Präambel; eigene `\added`/`\deleted` (aus `\input{makros}`
/// des Hauptdokuments) bleiben unberührtes Roh-LaTeX, neue Änderungen heißen `\chadded`. Zweimal
/// speichern und wieder öffnen (wie die App: Export mit `partial`, `partial_file::file_text`).
#[test]
fn partial_file_stays_partial_over_two_save_cycles() {
    use visutex_lib::core::partial_file;
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/fremd/aenderungen-input");
    let original = std::fs::read_to_string(root.join("kapitel.tex"))
        .unwrap()
        .replace("\r\n", "\n");
    assert!(partial_file::is_partial_source(&original));
    let settings = DocumentSettings::default();
    let own = [r"\added{betontem Text}", r"\deleted{verstecktem Text}"];

    // Speichern wie die App: Export (vollständiges Dokument zum Setzen) → nur der Inhalt.
    let save = |doc: &Value, patch: &Value| -> String {
        let patched = settings.with_patch(patch);
        let exported = partial_file::export_partial(
            doc,
            &ExportOptions {
                settings: &patched,
                custom_preamble: None,
                addon_preamble: &[],
            },
        );
        assert!(exported.latex.contains("\\documentclass"));
        let saved = partial_file::file_text(&exported.latex, &exported.generated_preamble);
        assert!(saved.partial, "{}", exported.latex);
        saved.text
    };
    let add_change = |doc: &mut Value, needle: &str, text: &str, author: &str| {
        let paragraph = paragraph_with(doc, needle).expect("Absatz");
        paragraph["content"].as_array_mut().unwrap().push(serde_json::json!({
            "type": "text",
            "text": text,
            "marks": [{ "type": "trackedChange", "attrs": {
                "kind": "added", "author": author, "comment": "", "group": "", "options": "", "date": ""
            } }]
        }));
    };

    // 1. Öffnen: keine Marken, eigene Makros Roh-LaTeX; unverändert gespeichert = Original
    let first = import_latex(&original, &settings);
    assert!(first.preamble.is_none());
    let mut found = Vec::new();
    tracked_nodes(&first.doc, &mut found);
    assert!(found.is_empty(), "{found:?}");
    let unchanged = save(&first.doc, &first.settings_patch);
    assert_eq!(unchanged.trim_end(), original.trim_end());

    // 2. Neue Änderung, speichern: Teildatei ohne Präambel, `\chadded`, eigene Makros unverändert
    let mut doc = first.doc.clone();
    add_change(&mut doc, "Teildatei mit", " Neu", "AB");
    let saved_once = save(&doc, &first.settings_patch);
    for forbidden in [
        "\\documentclass",
        "\\begin{document}",
        "\\end{document}",
        "\\usepackage",
    ] {
        assert!(!saved_once.contains(forbidden), "{forbidden}: {saved_once}");
    }
    assert!(
        saved_once.contains("\\chadded[id=AB]{ Neu}"),
        "{saved_once}"
    );
    assert!(!saved_once.contains("\\added[id="), "{saved_once}");
    for own in own {
        assert!(saved_once.contains(own), "{own}: {saved_once}");
    }

    // 3. Wieder öffnen: genau die neue Änderung ist eine Marke; zweite Änderung, erneut speichern
    let second = import_latex(&saved_once, &settings);
    assert!(second.preamble.is_none());
    let mut found = Vec::new();
    tracked_nodes(&second.doc, &mut found);
    assert_eq!(
        found,
        vec![(
            "added".to_string(),
            "AB".to_string(),
            String::new(),
            " Neu".to_string()
        )]
    );
    let text = second.doc.to_string();
    assert!(text.contains(r"\\added{betontem Text}"), "{text}");
    assert_eq!(
        save(&second.doc, &second.settings_patch),
        saved_once,
        "stabil"
    );
    let mut doc = second.doc.clone();
    add_change(&mut doc, "Teildatei mit", " Zwei", "CD");
    let saved_twice = save(&doc, &second.settings_patch);
    assert!(!saved_twice.contains("\\documentclass"), "{saved_twice}");
    assert!(
        saved_twice.contains("\\chadded[id=CD]{ Zwei}"),
        "{saved_twice}"
    );
    for own in own {
        assert!(saved_twice.contains(own), "{own}: {saved_twice}");
    }

    // 4. Noch einmal öffnen: zwei Marken, eigene Makros weiter Roh-LaTeX, Speichern stabil
    let third = import_latex(&saved_twice, &settings);
    let mut found = Vec::new();
    tracked_nodes(&third.doc, &mut found);
    let authors: Vec<&str> = found.iter().map(|entry| entry.1.as_str()).collect();
    assert_eq!(authors, vec!["AB", "CD"], "{found:?}");
    assert_eq!(save(&third.doc, &third.settings_patch), saved_twice);

    // 5. Eingebunden ins Hauptdokument (eigene Makros in `\input{makros}`): `\chadded` ist eine Marke,
    // die eigenen Aufrufe nicht; das Hauptdokument lädt `changes` mit Präfix nach.
    let main = std::fs::read_to_string(root.join("haupt.tex"))
        .unwrap()
        .replace("\r\n", "\n");
    let project = std::env::temp_dir().join(format!("visutex-m2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&project);
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("kapitel.tex"), &saved_twice).unwrap();
    let expanded = visutex_lib::core::includes::expand(&main, &project);
    let whole = import_latex(&expanded.latex, &settings);
    let mut found = Vec::new();
    tracked_nodes(&whole.doc, &mut found);
    assert_eq!(
        found.len(),
        2,
        "{found:?}\n{:?}\n{}",
        expanded.files,
        whole.doc
    );
    let _ = std::fs::remove_dir_all(&project);
}

/// Notizen hinter `\end{document}` (auch mit weiterem `\end{document}` darin) und Beispielcode im Text
/// überstehen Einlesen und Neu-Export (Review Teildatei N-6).
#[test]
fn text_hinter_dem_dokumentende_bleibt_erhalten() {
    let source = "\\documentclass{article}\n\\begin{document}\n\nVorher.\n\n\\begin{verbatim}\n\\end{document}\n\\end{verbatim}\n\nNachher.\n\n\\end{document}\n\nNotiz: hier endete es mit \\end{document}.\n";
    let (preamble, body, after) =
        visutex_lib::core::export::split_document(source).expect("vollständiges Dokument");
    assert!(preamble.starts_with("\\documentclass"));
    assert!(body.contains("Nachher."));
    assert!(after.contains("Notiz:"));

    let mut settings = DocumentSettings::default();
    let imported = import_latex(source, &settings);
    assert!(imported.postamble.contains("Notiz:"));
    settings.after_document = imported.postamble.clone();
    let exported = export_document(
        &imported.doc,
        &ExportOptions {
            settings: &settings,
            custom_preamble: imported.preamble.as_deref(),
            addon_preamble: &[],
        },
    );
    assert!(
        exported.latex.ends_with(&imported.postamble),
        "{}",
        exported.latex
    );
    assert!(exported.latex.contains("Nachher."));
}

/// R6: Tabellen und Werte mit Datenverknüpfung überstehen den Weg über den Code.
#[test]
fn datenverknuepfungen_bleiben_erhalten() {
    let link = serde_json::json!({
        "file": "Daten/messung.csv", "range": "A1:B2", "header": true,
        "format": { "decimals": 1, "thousands": false, "percent": false }, "fingerprint": "0123456789ab"
    });
    let cell = |kind: &str, text: &str| {
        serde_json::json!({ "type": kind, "content": [
            { "type": "paragraph", "content": [{ "type": "text", "text": text }] }] })
    };
    let value =
        serde_json::json!({ "type": "dataValue", "attrs": { "link": link, "text": "12,5" } });
    let doc = serde_json::json!({ "type": "doc", "content": [
        { "type": "table", "attrs": { "dataLink": link }, "content": [
            { "type": "tableRow", "content": [cell("tableHeader", "t"), cell("tableHeader", "U")] },
            { "type": "tableRow", "content": [cell("tableCell", "1"), cell("tableCell", "12,5")] } ] },
        { "type": "paragraph", "content": [
            { "type": "text", "text": "Statt 12,5 wurden " },
            value,
            { "type": "text", "text": " V und " },
            value,
            { "type": "text", "text": " V gemessen." } ] }
    ] });
    let settings = DocumentSettings::default();
    let export = |doc: &Value| {
        export_document(
            doc,
            &ExportOptions {
                settings: &settings,
                custom_preamble: None,
                addon_preamble: &[],
            },
        )
        .latex
    };
    let latex = export(&doc);
    assert!(latex.contains("%% VisuTeX-begin: daten {"), "{latex}");
    assert!(latex.contains("%% VisuTeX-begin: datenwerte {"), "{latex}");
    assert!(
        latex.contains("Statt 12,5 wurden 12,5 V und 12,5 V gemessen."),
        "{latex}"
    );

    let imported = import_latex(&latex, &settings);
    let blocks = imported.doc["content"].as_array().expect("Blöcke");
    assert_eq!(blocks[0]["type"], "table", "{}", imported.doc);
    assert_eq!(blocks[0]["attrs"]["dataLink"]["file"], "Daten/messung.csv");
    let inline = blocks[1]["content"].as_array().expect("Absatz");
    let kinds: Vec<&str> = inline.iter().filter_map(|n| n["type"].as_str()).collect();
    assert_eq!(
        kinds,
        ["text", "dataValue", "text", "dataValue", "text"],
        "{}",
        blocks[1]
    );
    assert_eq!(inline[0]["text"], "Statt 12,5 wurden ");
    assert_eq!(export(&imported.doc), latex);

    // Von Hand geändert: der Wert wird Text, die Tabelle bleibt verknüpft.
    let edited = latex.replace("wurden 12,5 V und 12,5 V", "wurden 13 V und 13 V");
    let imported = import_latex(&edited, &settings);
    let blocks = imported.doc["content"].as_array().expect("Blöcke");
    assert_eq!(blocks[0]["attrs"]["dataLink"]["range"], "A1:B2");
    assert!(!imported.doc.to_string().contains("dataValue"));
    assert!(imported.doc.to_string().contains("13 V"));
    assert!(export(&imported.doc).contains("wurden 13 V und 13 V"));
}

/// R6: die Datenquelle eines Diagramms steht im Modell-Kommentar.
#[test]
fn diagramm_behaelt_seine_datenquelle() {
    use visutex_lib::core::chart::{from_code, to_latex, Chart};
    let chart = Chart {
        data: vec![vec!["x".into(), "y".into()], vec!["1".into(), "2".into()]],
        source: serde_json::from_value(
            serde_json::json!({ "file": "Daten/a.xlsx", "sheet": "Blatt 1" }),
        )
        .ok(),
        ..Chart::default()
    };
    assert!(chart.source.is_some());
    let code = to_latex(&chart).expect("Diagramm");
    assert_eq!(from_code(&code).expect("lesbar").source, chart.source);
}

/// Ein geöffnetes Fremddokument behält beim Speichern den Abstand nach `\begin{document}` und vor
/// `\end{document}` (kein Zeilenlärm im Versionsverlauf).
#[test]
fn abstand_um_den_dokumentkoerper_bleibt_erhalten() {
    use visutex_lib::core::export::body_margins;
    for (start, end) in [
        ("\n", "\n"),
        ("\n\n", "\n"),
        ("\n\n\n", "\n\n\n"),
        ("\n", "\n\n"),
    ] {
        let source = format!(
            "\\documentclass{{article}}\n\\begin{{document}}{start}Hallo Welt.\n\n\\begin{{itemize}}\n\\item Eins\n\\end{{itemize}}{end}\\end{{document}}\n"
        );
        let mut settings = DocumentSettings::default();
        let imported = import_latex(&source, &settings);
        (settings.body_start, settings.body_end) = body_margins(&source);
        let exported = export_document(
            &imported.doc,
            &ExportOptions {
                settings: &settings,
                custom_preamble: imported.preamble.as_deref(),
                addon_preamble: &[],
            },
        )
        .latex;
        assert!(
            exported.contains(&format!("\\begin{{document}}{start}Hallo Welt.")),
            "Anfang {start:?}: {exported}"
        );
        assert!(
            exported.contains(&format!("\\end{{itemize}}{end}\\end{{document}}")),
            "Ende {end:?}: {exported}"
        );
    }
    // üblicher Abstand: nichts wird gemerkt
    assert_eq!(
        body_margins("\\documentclass{article}\n\\begin{document}\n\nText\n\n\\end{document}\n"),
        (String::new(), String::new())
    );
}
