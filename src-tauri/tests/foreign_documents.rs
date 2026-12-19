//! Fremddokumente: alle `.tex`-Hauptdateien in `tests/fixtures/fremd/` (synthetische
//! Beispiele) und – falls vorhanden – in `Vorlagen_Test_TEX/` (private Vorlagen und
//! Arbeiten, nicht versioniert) werden importiert, exportiert und erneut importiert.
//!
//! - `fremddokumente_round_trip`: Import → Export → Import muss stabil sein
//!   (verlustfreier Round-Trip), Bericht in `target/visutex-fremd/bericht.md`
//!   mit allen Stellen, die visuell noch als Roh-LaTeX erscheinen.
//! - `fremddokumente_kompilieren` (`--ignored`, braucht TeX-Bundle): Original und
//!   Export werden mit der eingebauten Engine kompiliert.
//!
//! Fehlt der private Ordner (z. B. in der CI), laufen nur die synthetischen Beispiele.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use visutex_lib::core::export::{export_document, ExportOptions};
use visutex_lib::core::import::import_latex;
use visutex_lib::core::settings::DocumentSettings;

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect(&path, files);
        } else if path.extension().is_some_and(|e| e == "tex") {
            files.push(path);
        }
    }
}

/// Ordner mit Fremddokumenten: eigene synthetische Beispiele (versioniert) und
/// optional die privaten Vorlagen des Nutzers (nicht versioniert).
fn roots() -> [PathBuf; 2] {
    [
        manifest().join("../tests/fixtures/fremd"),
        manifest().join("../Vorlagen_Test_TEX"),
    ]
}

/// Nur Hauptdokumente (mit `\documentclass`); eingebundene Teildateien werden
/// über ihr Hauptdokument mitgeprüft.
fn documents() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for root in roots() {
        collect(&root, &mut files);
    }
    files.retain(|path| {
        std::fs::read(path)
            .map(|bytes| String::from_utf8_lossy(&bytes).contains("\\documentclass"))
            .unwrap_or(false)
    });
    files
}

fn name(path: &Path) -> String {
    roots()
        .iter()
        .find_map(|root| path.strip_prefix(root).ok())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Kurzbezeichnung eines Roh-LaTeX-Blocks: Umgebung bzw. erster Befehl.
fn raw_kind(raw: &str) -> String {
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed.strip_prefix("\\begin{") {
        return format!("\\begin{{{}}}", rest.split('}').next().unwrap_or(""));
    }
    if trimmed.starts_with('%') {
        return "Kommentar".into();
    }
    if let Some(rest) = trimmed.strip_prefix('\\') {
        let command: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphabetic() || *c == '@')
            .collect();
        if !command.is_empty() {
            return format!("\\{command}");
        }
    }
    let first: String = trimmed.chars().take(30).collect();
    format!("Text „{}“", first.replace('\n', " "))
}

fn walk(node: &Value, out: &mut Vec<(String, String)>) {
    match node["type"].as_str() {
        Some("rawLatexBlock") => {
            let raw = node["attrs"]["rawLatex"].as_str().unwrap_or("");
            out.push((format!("Block {}", raw_kind(raw)), raw.to_string()));
        }
        Some("rawLatexInline") => {
            let raw = node["attrs"]["latex"].as_str().unwrap_or("");
            out.push((format!("Inline {}", raw_kind(raw)), raw.to_string()));
        }
        _ => {}
    }
    if let Some(children) = node["content"].as_array() {
        for child in children {
            walk(child, out);
        }
    }
}

/// Entfernt flüchtige Attribute für den Vergleich zweier Importe.
fn normalize(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(normalize).collect()),
        Value::Object(object) => Value::Object(
            object
                .iter()
                .filter(|(key, _)| {
                    !matches!(
                        key.as_str(),
                        "src" | "missingResources" | "preview" | "previewCode"
                    )
                })
                .map(|(key, item)| (key.clone(), normalize(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn export(doc: &Value, preamble: Option<&str>, settings: &DocumentSettings) -> String {
    export_document(
        doc,
        &ExportOptions {
            settings,
            custom_preamble: preamble,
            addon_preamble: &[],
        },
    )
    .latex
}

#[test]
fn fremddokumente_round_trip() {
    let files = documents();
    if files.is_empty() {
        eprintln!("Vorlagen_Test_TEX fehlt – übersprungen");
        return;
    }
    let mut report = String::from("# Fremddokumente – Import-Bericht\n\n");
    let mut totals: BTreeMap<String, usize> = BTreeMap::new();
    let mut examples: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut failures = Vec::new();
    for path in &files {
        let source = match std::fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) => {
                failures.push(format!("{}: nicht lesbar ({error})", name(path)));
                continue;
            }
        };
        let settings = DocumentSettings::default();
        let first = import_latex(&source, &settings);
        let latex = export(&first.doc, first.preamble.as_deref(), &settings);
        let second = import_latex(&latex, &settings);
        let again = export(&second.doc, second.preamble.as_deref(), &settings);

        let mut raws = Vec::new();
        walk(&first.doc, &mut raws);
        let blocks = first.doc["content"].as_array().map_or(0, Vec::len);
        report.push_str(&format!(
            "## {}\n\n{} Blöcke, {} Roh-LaTeX-Stellen\n\n",
            name(path),
            blocks,
            raws.len()
        ));
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for (kind, raw) in &raws {
            *kinds.entry(kind.clone()).or_default() += 1;
            *totals.entry(kind.clone()).or_default() += 1;
            let list = examples.entry(kind.clone()).or_default();
            if list.len() < 6 {
                let snippet: String = raw.chars().take(700).collect();
                list.push(format!("{}:\n```latex\n{snippet}\n```", name(path)));
            }
        }
        for (kind, count) in &kinds {
            report.push_str(&format!("- {kind}: {count}\n"));
        }
        for warning in &first.warnings {
            report.push_str(&format!("- Warnung: {warning}\n"));
        }
        report.push('\n');

        if normalize(&first.doc) != normalize(&second.doc) {
            let left = first.doc["content"].as_array().cloned().unwrap_or_default();
            let right = second.doc["content"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let index = (0..left.len().max(right.len()))
                .find(|i| left.get(*i).map(normalize) != right.get(*i).map(normalize))
                .unwrap_or(0);
            failures.push(format!(
                "{}: zweiter Import weicht ab (Block {index})\n  vorher:  {}\n  nachher: {}",
                name(path),
                left.get(index).map(Value::to_string).unwrap_or_default(),
                right.get(index).map(Value::to_string).unwrap_or_default()
            ));
        } else if latex != again {
            failures.push(format!("{}: Export nicht stabil", name(path)));
        }
        if first.preamble.is_some() && !latex.contains("\\begin{document}") {
            failures.push(format!("{}: Export ohne \\begin{{document}}", name(path)));
        }
        // Unverändert exportiert = Original (bis auf Leerraum zwischen Blöcken).
        let collapse = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let original = collapse(&source);
        let exported = collapse(&latex);
        if original != exported {
            let position = original
                .chars()
                .zip(exported.chars())
                .take_while(|(a, b)| a == b)
                .count();
            let context = |text: &str| -> String {
                text.chars()
                    .skip(position.saturating_sub(60))
                    .take(160)
                    .collect()
            };
            failures.push(format!(
                "{}: Export weicht vom Original ab (Zeichen {position})\n  Original: {}\n  Export:   {}",
                name(path),
                context(&original),
                context(&exported)
            ));
        }
    }
    report.push_str("## Summe aller Roh-LaTeX-Stellen\n\n");
    let mut sorted: Vec<_> = totals.into_iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1));
    for (kind, count) in sorted {
        report.push_str(&format!("- {kind}: {count}\n"));
    }
    let out = manifest().join("target/visutex-fremd");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("bericht.md"), &report).unwrap();
    let mut listing = String::from("# Roh-LaTeX-Beispiele\n\n");
    for (kind, list) in &examples {
        listing.push_str(&format!("## {kind}\n\n{}\n\n", list.join("\n\n")));
    }
    std::fs::write(out.join("beispiele.md"), &listing).unwrap();
    eprintln!("Bericht: {}", out.join("bericht.md").display());
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// K3: Kein Roh-LaTeX geht beim Export verloren – jeder Rohcode-Inhalt des Imports
/// steht unverändert im exportierten Dokument.
#[test]
fn rohcode_bleibt_im_export_erhalten() {
    let mut files = Vec::new();
    collect(&manifest().join("../tests/fixtures/fremd"), &mut files);
    files.retain(|path| {
        std::fs::read(path)
            .map(|bytes| String::from_utf8_lossy(&bytes).contains("\\documentclass"))
            .unwrap_or(false)
    });
    assert!(!files.is_empty(), "keine synthetischen Fremddokumente");
    let mut lost = Vec::new();
    let mut total = 0;
    for path in &files {
        let source = String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).into_owned();
        let settings = DocumentSettings::default();
        let imported = import_latex(&source, &settings);
        let latex = export(&imported.doc, imported.preamble.as_deref(), &settings);
        let mut raws = Vec::new();
        walk(&imported.doc, &mut raws);
        for (kind, raw) in raws {
            total += 1;
            if !raw.trim().is_empty() && !latex.contains(raw.trim()) {
                lost.push(format!("{}: {kind} fehlt im Export:\n{raw}", name(path)));
            }
        }
    }
    assert!(total > 0, "Fixtures enthalten keinen Rohcode");
    assert!(lost.is_empty(), "{}", lost.join("\n\n"));
}

#[test]
fn verschachtelte_unbekannte_umgebungen_bleiben_ein_block() {
    let path = manifest().join("../tests/fixtures/fremd/unbekannte-bloecke.tex");
    let source = std::fs::read_to_string(&path).expect("Fixture lesbar");
    let settings = DocumentSettings::default();
    let imported = import_latex(&source, &settings);
    let mut raws = Vec::new();
    walk(&imported.doc, &mut raws);
    let outer = raws
        .iter()
        .find(|(_, raw)| raw.trim_start().starts_with("\\begin{seltsameumgebung}"))
        .expect("äußere Umgebung als Rohblock");
    assert!(outer.1.contains("\\begin{nochtiefer}") && outer.1.contains("\\end{seltsameumgebung}"));
    let latex = export(&imported.doc, imported.preamble.as_deref(), &settings);
    for needle in [
        "\\fantasiebefehl[opt]{Argument eins}{Argument zwei}",
        "\\zweiterfantasiebefehl{noch ein Argument}",
        "\\dritterbefehl*",
        "\\begin{andereumgebung}",
        "\\inlinefantasie{Wert}",
    ] {
        assert!(latex.contains(needle), "fehlt im Export: {needle}");
    }
}

#[test]
#[ignore]
fn fremddokumente_kompilieren() {
    use visutex_lib::compile::{compile, CompileRequest};
    use visutex_lib::texbundle::BundleConfig;
    let files = documents();
    if files.is_empty() {
        return;
    }
    let embedded = manifest().join("resources").join("tex-bundle.zip");
    let bundle = BundleConfig {
        embedded_zip: embedded.is_file().then_some(embedded),
        allow_online: false,
        cache_dir: manifest().join("target").join("visutex-cache"),
        online_cache: None,
    };
    let mut report = String::from("# Fremddokumente – Kompilier-Bericht\n\n");
    let mut failed = 0;
    for path in &files {
        let source = String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned();
        let settings = DocumentSettings::default();
        let imported = import_latex(&source, &settings);
        let exported = export(&imported.doc, imported.preamble.as_deref(), &settings);
        let root = path.parent().map(Path::to_path_buf);
        for (label, latex) in [("Original", &source), ("Export", &exported)] {
            let latex = format!("{}{}", visutex_lib::fonts::hint_prefix(latex), latex);
            let started = std::time::Instant::now();
            let result = compile(
                CompileRequest {
                    latex,
                    project_root: root.clone(),
                    extra_search_paths: Vec::new(),
                },
                &bundle,
                &mut |_| {},
            );
            let line = match result {
                Ok(output) => format!(
                    "ok ({:.1} s, {} Meldungen)",
                    started.elapsed().as_secs_f32(),
                    output.messages.len()
                ),
                Err(failure) => {
                    failed += 1;
                    format!(
                        "FEHLER: {} {:?}",
                        failure.message.replace('\n', " "),
                        failure.missing_files
                    )
                }
            };
            eprintln!("{} [{label}]: {line}", name(path));
            report.push_str(&format!("- {} [{label}]: {line}\n", name(path)));
        }
    }
    let out = manifest().join("target/visutex-fremd");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("kompilieren.md"), &report).unwrap();
    assert_eq!(failed, 0, "siehe target/visutex-fremd/kompilieren.md");
}

/// R4: Jeder `rawLatexInline`/`rawLatexBlock` jedes Fremddokuments lässt sich in
/// Argument-Spannen zerlegen und wieder zeichengleich zusammensetzen
/// (`rebuild(parse(x)) == x`; `replace_args` ohne Änderung = Identität).
#[test]
fn signaturen_zerlegen_verlustfrei() {
    use visutex_lib::core::signatures::{all_signatures, parse_with, rebuild, replace_args};
    let files = documents();
    let (mut parsed, mut total) = (0, 0);
    for path in &files {
        let source = String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).into_owned();
        let settings = DocumentSettings::default();
        let imported = import_latex(&source, &settings);
        let signatures = all_signatures(
            imported.preamble.as_deref().unwrap_or(""),
            &imported.doc,
            Vec::new(),
        );
        let mut raws = Vec::new();
        walk(&imported.doc, &mut raws);
        // Kopfzeilen von Umgebungen (`\begin{name}args`) wie im Befehlsdialog
        fn environment_heads(node: &Value, out: &mut Vec<(String, String)>) {
            if node["type"] == "environmentBlock" {
                let head = format!(
                    "\\begin{{{}}}{}",
                    node["attrs"]["name"].as_str().unwrap_or(""),
                    node["attrs"]["args"].as_str().unwrap_or("")
                );
                out.push(("Umgebung".into(), head));
            }
            for child in node["content"].as_array().into_iter().flatten() {
                environment_heads(child, out);
            }
        }
        environment_heads(&imported.doc, &mut raws);
        for (_, raw) in raws {
            total += 1;
            let Some((signature, invocation)) = parse_with(&raw, &signatures) else {
                continue;
            };
            parsed += 1;
            assert_eq!(
                rebuild(&raw, &invocation).as_deref(),
                Some(raw.as_str()),
                "{}: Zerlegung nicht verlustfrei: {raw:?}",
                name(path)
            );
            assert_eq!(
                replace_args(&raw, &invocation, &signature, &[]).as_deref(),
                Ok(raw.as_str()),
                "{}: {raw:?}",
                name(path)
            );
        }
    }
    eprintln!("{parsed} von {total} Roh-Stellen zerlegt");
    assert!(total == 0 || parsed > 0, "keine einzige Stelle zerlegbar");
}

// ------------------------------------------------------------------ Add-on-API (AD-6, Plan D.1)

/// Fremddokumente: einen Rohblock und einen Absatz durch ihr eigenes LaTeX ersetzen (Fragment-Import mit
/// der Präambel des Dokuments) → Export byte-gleich, Präambel bleibt byte-gleich.
#[test]
fn addon_replace_block_with_own_latex_in_foreign_documents() {
    use visutex_lib::core::addon_api::{blocks_view, inherit_leading_gap, latex_to_blocks};
    let files = documents();
    if files.is_empty() {
        eprintln!("keine Fremddokumente – übersprungen");
        return;
    }
    let mut failures = Vec::new();
    let mut tested = 0;
    for path in &files {
        let source = String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).into_owned();
        let settings = DocumentSettings::default();
        let imported = import_latex(&source, &settings);
        let preamble = imported.preamble.as_deref();
        let options = ExportOptions {
            settings: &settings,
            custom_preamble: preamble,
            addon_preamble: &[],
        };
        let before = export_document(&imported.doc, &options).latex;
        // Originalquelltext hat Vorrang (docCode): der Export gilt hier als angezeigter Code
        let list = blocks_view(&imported.doc, &options, Some(&before));
        let picks: Vec<_> = ["latex", "paragraph"]
            .iter()
            .filter_map(|kind| list.blocks.iter().find(|b| b.exact && b.kind == *kind))
            .collect();
        for block in picks {
            let parsed = match latex_to_blocks(&block.latex, &settings, preamble, Some(&before)) {
                Ok(parsed) => parsed,
                Err(error) => {
                    failures.push(format!(
                        "{} Block {}: {}",
                        name(path),
                        block.index,
                        error.message
                    ));
                    continue;
                }
            };
            let mut changed = imported.doc.clone();
            let mut new_blocks = parsed.blocks;
            inherit_leading_gap(imported.doc["content"].get(block.index), &mut new_blocks);
            if let Some(content) = changed["content"].as_array_mut() {
                content.splice(block.index..=block.index, new_blocks);
            }
            let after = export_document(&changed, &options).latex;
            tested += 1;
            if after != before {
                let at = before
                    .lines()
                    .zip(after.lines())
                    .position(|(a, b)| a != b)
                    .map_or(0, |l| l + 1);
                let around = |text: &str| {
                    (at.saturating_sub(2)..at + 1)
                        .map(|n| text.lines().nth(n).unwrap_or("").to_string())
                        .collect::<Vec<_>>()
                };
                failures.push(format!(
                    "{} Block {} ({}): Export weicht ab (Zeile {at})\n  LaTeX: {:?}\n  vorher:  {:?}\n  nachher: {:?}",
                    name(path),
                    block.index,
                    block.kind,
                    block.latex,
                    around(&before),
                    around(&after)
                ));
            }
            // Präambel byte-gleich
            let split = |text: &str| {
                text.split("\\begin{document}")
                    .next()
                    .unwrap_or("")
                    .to_string()
            };
            if split(&after) != split(&before) {
                failures.push(format!("{}: Präambel verändert", name(path)));
            }
        }
    }
    assert!(tested > 0, "kein Block geprüft");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
