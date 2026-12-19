//! VisuTeX-Kern: reine, testbare Logik ohne Tauri-Abhängigkeiten.
//!
//! - `settings`: Dokumenteinstellungen (tolerantes Einlesen + Validierung)
//! - `escape`: Maskierung von Text/URLs für LaTeX
//! - `markers`: Kommentar-Marker für strukturierte Bereiche
//! - `preamble`: engine-neutrale Präambel (pdfLaTeX/XeLaTeX/LuaLaTeX/Tectonic)
//! - `changes_setup`: Paket `changes` in der Präambel (Befehlsnamen, Rückfallzeilen, Autoren)
//! - `export`: Tiptap-JSON → vollständiges LaTeX-Dokument
//! - `import`: LaTeX → Tiptap-JSON (verlustfrei, Roh-LaTeX als Fallback)
//! - `partial_file`: Teildateien ohne Präambel (nur den Inhalt speichern)
//! - `bibtex`: .bib-Parser und Zusammenführen von Einträgen
//! - `project`: Projektformat v2 und Migration alter Projektdateien
//! - `analysis`: Labels, Zitate und Statistik für Dialoge und Statusleiste
//! - `addon`: Manifest der Add-ons (deklarativ und mit Code)
//! - `addon_protocol`: JSON-RPC-Protokoll zu Add-on-Prozessen (Zeilenrahmen, Fehlercodes, Methodentabelle)
//! - `addon_api`: reiner Kern der Host-API (Blockliste, LaTeX → Blöcke, Suchen, Projektpfade)
//! - `slides`: Folien-Editor (Datenmodell, Export nach LaTeX-Beamer)
//! - `preamble_split`: Präambel in festen (Format) und dynamischen Teil teilen (R3-2)
//! - `diff`: Vergleich zweier Fassungen (Zeilen und Wörter) für Versionsverlauf und Vergleich
//! - `svg`: SVG sicher lesen (Bildverweise nur als data:-URL, Schriften einmal geladen)
//! - `xml_guard`: Vorprüfung fremden XMLs (Verschachtelung, DTD-Entitäten) vor dem Parsen

pub mod addon;
pub mod addon_api;
pub mod addon_protocol;
pub mod analysis;
pub mod beamer;
pub mod bib_check;
pub mod bibtex;
pub mod changes_setup;
pub mod chart;
pub mod cursor;
pub mod daten;
pub mod diff;
pub mod docx;
pub mod encoding;
pub mod escape;
pub mod export;
pub mod glossary;
pub mod identifiers;
pub mod import;
pub mod includes;
pub mod languages;
pub mod macros;
pub mod markers;
pub mod partial_file;
pub mod pdf_notes;
pub mod preamble;
pub mod preamble_split;
pub mod project;
pub mod pruefen;
pub mod review;
pub mod settings;
pub mod signatures;
pub mod sketch;
pub mod sketch_catalog;
pub mod slides;
pub mod support;
pub mod svg;
pub mod svg_tikz;
pub mod synctex;
pub mod texlog;
pub mod web_export;
pub mod xml_guard;
