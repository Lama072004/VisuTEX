//! Word-Dokumente (`.docx`, WordprocessingML) ⇄ Dokument-JSON (R2.2).
//!
//! Der Weg führt **direkt** zwischen `.docx` und dem Dokument-JSON des Editors – nicht über LaTeX und
//! ohne Pandoc. Damit nutzt Word dieselben Knoten wie der Editor, und der LaTeX-Export bleibt der
//! einzige Weg zur `.tex`. Dateizugriff liegt **nicht** im Kern: Bilder gibt der Import über einen
//! Rückruf ab (`store_image`), der Export holt sie über einen Rückruf (`load_image`). So laufen alle
//! Tests ohne Dateisystem.
//!
//! - `package`: ZIP lesen mit Grenzen, Beziehungen (`_rels`)
//! - `xml`: sicheres XML (ohne DTD), Namensräume, Maskierung
//! - `styles`, `numbering`: Formatvorlagen und Listen
//! - `read`: Körper → JSON (Import)
//! - `omml`: Office-Formeln → LaTeX; `math_write`: LaTeX → Office-Formeln
//! - `write`: JSON → `.docx` (Export)
//! - `authors`: Autoren nachverfolgter Änderungen → Kürzel (Import)
//!
//! Grenzen gegen präparierte Dateien (Review R2.2): Arbeitsbudget und Blockzahl je Import
//! (`read::ImportLimits`), Feldtiefe, Formel-Rekursion (`math_write`), SVG ohne Datei-/Netzzugriff
//! (`core::svg`); Tests in `hardening_tests.rs`.

pub mod authors;
#[cfg(test)]
mod hardening_tests;
pub mod math_write;
pub mod numbering;
pub mod omml;
pub mod package;
pub mod read;
pub mod styles;
pub mod write;
pub mod xml;

use serde::Serialize;
use serde_json::Value;

pub use read::import_docx;
pub use write::{
    export_docx, image_from_data_url, DocxExport, DocxExportOptions, DocxSources, LoadedImage,
};

/// Ein Bild aus dem Word-Dokument, das der Aufrufer in den Projektordner legt.
#[derive(Clone, Debug)]
pub struct DocxImage {
    /// Dateiname ohne Endung (aus `word/media/…`, nicht vertrauenswürdig – Aufrufer bereinigt)
    pub stem: String,
    /// Endung klein geschrieben (`png`, `jpg`, `gif` …)
    pub extension: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocxImport {
    /// Dokument-JSON (`{"type":"doc","content":[…]}`)
    pub doc: Value,
    /// Einstellungen aus dem Word-Dokument (Seite, Ränder, Sprache, Metadaten, Autoren)
    pub settings_patch: Value,
    /// Was nicht (vollständig) übernommen wurde – gezählt und benannt
    pub warnings: Vec<String>,
}

/// Gesammelte Warnungen: gleiche Meldungen werden gezählt („… (3×)“).
#[derive(Debug, Default)]
pub struct Warnings {
    items: Vec<(String, usize)>,
}

impl Warnings {
    pub fn add(&mut self, message: &str) {
        if let Some(entry) = self.items.iter_mut().find(|(text, _)| text == message) {
            entry.1 += 1;
        } else if self.items.len() < 200 {
            self.items.push((message.to_string(), 1));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn into_list(self) -> Vec<String> {
        self.items
            .into_iter()
            .map(|(text, count)| {
                if count > 1 {
                    format!("{text} ({count}×)")
                } else {
                    text
                }
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::io::{Cursor, Write};

    /// Packt Einträge zu einem ZIP (Tests ohne Binärdateien im Repository).
    pub fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buffer = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, data) in entries {
                writer.start_file(*name, options).expect("Eintrag");
                writer.write_all(data).expect("schreiben");
            }
            writer.finish().expect("abschließen");
        }
        buffer.into_inner()
    }
}
