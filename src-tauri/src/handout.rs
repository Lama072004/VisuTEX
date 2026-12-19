//! Handzettel zu einer Präsentation: die Folien als Beamer-`handout` setzen und – bei mehreren je
//! Seite – mit `pdfpages` auf A4 verteilen.

use crate::compile::{self, CompileRequest};
use crate::core::slides::{deck_to_latex, SlideDeck};
use crate::texbundle::BundleConfig;
use std::path::{Path, PathBuf};

/// Beamer-Fassung als Handzettel; `notes`: Notizseiten mit ausgeben.
pub fn beamer_source(latex: &str, notes: bool) -> String {
    let with_option = latex.replacen(
        "\\documentclass[aspectratio=",
        "\\documentclass[handout,aspectratio=",
        1,
    );
    if !notes {
        return with_option;
    }
    with_option.replacen(
        "\\begin{document}",
        "\\setbeameroption{show notes}\n\\begin{document}",
        1,
    )
}

/// Seite, die die gesetzten Folien auf A4 anordnet; `None` bei einer Folie je Seite.
pub fn sheet_source(per_page: u8) -> Option<String> {
    let (nup, orientation) = match per_page {
        2 => ("1x2", ""),
        4 => ("2x2", ",landscape"),
        6 => ("2x3", ""),
        _ => return None,
    };
    Some(format!(
        "\\documentclass[a4paper]{{article}}\n\\usepackage{{pdfpages}}\n\\begin{{document}}\n\\includepdf[pages=-,nup={nup},delta=6mm 6mm,scale=0.92,frame=true{orientation}]{{folien.pdf}}\n\\end{{document}}\n"
    ))
}

fn run(
    latex: String,
    root: &Path,
    search: Vec<PathBuf>,
    config: &BundleConfig,
) -> Result<Vec<u8>, String> {
    compile::compile(
        CompileRequest {
            latex,
            project_root: Some(root.to_path_buf()),
            extra_search_paths: search,
        },
        config,
        &mut |_| {},
    )
    .map(|output| output.pdf)
    .map_err(|failure| failure.message)
}

/// Fertiges Handzettel-PDF; `work` ist ein eigener Arbeitsordner für Bilder und Zwischendateien.
pub fn build(
    deck: &SlideDeck,
    per_page: u8,
    notes: bool,
    work: &Path,
    search: Vec<PathBuf>,
    config: &BundleConfig,
) -> Result<Vec<u8>, String> {
    let exported = deck_to_latex(deck);
    std::fs::create_dir_all(work)
        .map_err(|error| format!("Arbeitsordner nicht verfügbar: {error}"))?;
    crate::files::write_assets(work, &exported.assets)?;
    let slides = run(
        beamer_source(&exported.latex, notes),
        work,
        search.clone(),
        config,
    )?;
    let Some(sheet) = sheet_source(per_page) else {
        return Ok(slides);
    };
    crate::files::write_bytes_atomic(&work.join("folien.pdf"), &slides)?;
    run(sheet, work, search, config)
}
