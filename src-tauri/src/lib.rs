//! VisuTeX – Tauri-Setup und dünne Command-Schicht.
//!
//! Die Logik liegt in `core/*` (reine, getestete LaTeX-Logik) und den Modulen
//! für Kompilieren, PDF, Dateien, Bilder, Zotero und Add-ons. Alle Commands, die
//! Dateien oder Tectonic benutzen, laufen in `spawn_blocking`, damit die
//! Oberfläche nie einfriert.

pub mod addon_runtime;
pub mod addons;
pub mod compile;
pub mod container;
pub mod core;
pub mod daten;
pub mod embedded;
pub mod fenster;
pub mod files;
pub mod fonts;
pub mod handout;
pub mod history;
pub mod images;
pub mod launch;
pub mod linux_grafik;
pub mod pathguard;
pub mod pdf;
pub mod pdf_worker;
pub mod prepare;
pub mod preview;
pub mod references;
pub mod serial;
pub mod setup;
pub mod share;
pub mod spell;
pub mod system;
pub mod templates;
pub mod tex_worker;
pub mod texbundle;
pub mod texformat;
pub mod updates;
pub mod zotero;

use crate::core::analysis::{self, Analysis};
use crate::core::bibtex::{self, BibEntry};
use crate::core::export::{
    export_document as export_core, EmbeddedAsset, ExportOptions, ExportResult,
};
use crate::core::import::{import_latex as import_core, ImportResult};
use crate::core::markers::same_latex;
use crate::core::project::{self, LoadedProject, Project};
use crate::core::settings::{is_safe_relative_path, merge_json, DocumentSettings};
use addons::{AddonDirs, InstalledAddon};
use compile::{CompileFailure, CompileRequest, TexMessage};
use files::FileStamp;
use pdf::{PageSize, PdfStore};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager, State};
use texbundle::{BundleConfig, BundleInfo};

#[derive(Default)]
struct AppState {
    pdfs: PdfStore,
    tex: std::sync::Mutex<TexOptions>,
    data: std::sync::Arc<daten::DataCache>,
    bib: std::sync::Arc<references::BibCache>,
    spelling: std::sync::Arc<spell::Spelling>,
}

/// Einstellungen der TeX-Engine aus den App-Optionen (vom Frontend gesetzt).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TexOptions {
    allow_online: bool,
    /// Vom Nutzer gewählter Speicherort für nachgeladene Pakete.
    package_cache_dir: Option<String>,
    /// Eigene Bundle-Datei statt der mitgelieferten.
    bundle_path: Option<String>,
}

// ---------------------------------------------------------------- Hilfsfunktionen

async fn blocking<T, F>(task: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| format!("Interner Fehler: {error}"))?
}

fn resource_path(app: &AppHandle, relative: &str) -> Option<PathBuf> {
    app.path()
        .resolve(relative, tauri::path::BaseDirectory::Resource)
        .ok()
        .filter(|path| path.exists())
}

/// Cache-Ordner der App (hier werden eingebettete Dateien beim ersten Bedarf entpackt).
fn cache_dir_root(app: &AppHandle) -> PathBuf {
    app.path()
        .app_cache_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("visutex"))
}

fn tex_options(app: &AppHandle) -> TexOptions {
    app.state::<AppState>()
        .tex
        .lock()
        .map(|options| options.clone())
        .unwrap_or_default()
}

/// Bundle-Konfiguration: eigenes Bundle (falls gewählt) vor dem mitgelieferten;
/// nachgeladene Pakete im gewählten Ordner bzw. im App-Datenordner (`tex-pakete`).
fn bundle_config(app: &AppHandle, allow_online: bool) -> Result<BundleConfig, String> {
    let options = tex_options(app);
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|error| format!("Cache-Ordner nicht verfügbar: {error}"))?;
    let custom_bundle = options
        .bundle_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let online_cache = match options
        .package_cache_dir
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
    {
        Some(path) => Some(PathBuf::from(path)),
        None => app
            .path()
            .app_data_dir()
            .ok()
            .map(|dir| dir.join("tex-pakete")),
    };
    Ok(BundleConfig {
        // eigenes Bundle → in die EXE eingebettetes → Ordner `resources` (Entwicklung)
        embedded_zip: custom_bundle
            .or_else(|| embedded::tex_bundle(&cache_dir_root(app)))
            .or_else(|| resource_path(app, &format!("resources/{}", texbundle::BUNDLE_FILE_NAME))),
        allow_online: allow_online || options.allow_online,
        cache_dir,
        online_cache,
    })
}

fn addon_dirs(app: &AppHandle) -> Result<AddonDirs, String> {
    let user = app
        .path()
        .app_data_dir()
        .map_err(|error| format!("Datenordner nicht verfügbar: {error}"))?
        .join("addons");
    std::fs::create_dir_all(&user)
        .map_err(|error| format!("Add-on-Ordner konnte nicht angelegt werden: {error}"))?;
    Ok(AddonDirs {
        user,
        builtin: embedded::addons(&cache_dir_root(app))
            .or_else(|| resource_path(app, "resources/addons")),
    })
}

fn ensure_project_root(path: &Option<String>) -> Result<Option<PathBuf>, String> {
    match path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
    {
        None => Ok(None),
        Some(path) => {
            let path = PathBuf::from(path);
            std::fs::create_dir_all(&path).map_err(|error| {
                format!(
                    "Projektordner „{}“ nicht verfügbar: {error}",
                    path.display()
                )
            })?;
            Ok(Some(path))
        }
    }
}

/// Arbeitsordner eines ungespeicherten Dokuments (je Fenster), für eingebettete Bilder.
fn unsaved_root(window_label: &str) -> Result<PathBuf, String> {
    let name: String = window_label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let path = std::env::temp_dir()
        .join("visutex-ungespeichert")
        .join(name);
    std::fs::create_dir_all(&path).map_err(|error| {
        format!(
            "Arbeitsordner „{}“ nicht verfügbar: {error}",
            path.display()
        )
    })?;
    Ok(path)
}

fn parent_dir(path: &Path) -> Result<PathBuf, String> {
    path.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "Ungültiger Dateipfad.".to_string())
}

fn allow_asset_directory(app: &AppHandle, root: &Path) {
    let _ = app.asset_protocol_scope().allow_directory(root, true);
}

fn new_temp_root(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_cache_dir()
        .map_err(|error| format!("Cache-Ordner nicht verfügbar: {error}"))?
        .join("ungespeichert");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default();
    // Alte ungespeicherte Projekte (älter als 14 Tage) entfernen.
    if let Ok(entries) = std::fs::read_dir(&base) {
        let limit = std::time::Duration::from_secs(14 * 24 * 3600);
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let old = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age > limit);
            if old && path.is_dir() && entry.file_name().to_string_lossy().starts_with("projekt-") {
                let _ = std::fs::remove_dir_all(&path);
            }
        }
    }
    // immer ein **neuer** Ordner: zwei Aufrufe in derselben Millisekunde teilten sonst einen
    // Ordner, und das Aufräumen eines fehlgeschlagenen Imports löschte den des anderen
    let root = files::create_unique_dir(&base, &format!("projekt-{stamp}")).map_err(|error| {
        format!("Temporärer Projektordner konnte nicht angelegt werden: {error}")
    })?;
    allow_asset_directory(app, &root);
    Ok(root)
}

/// Legt eine fehlende Literaturdatei als leere .bib an.
fn ensure_bib_file(root: &Path, settings: &DocumentSettings) {
    let file = settings.bibliography.file.trim();
    if !file.is_empty() && is_safe_relative_path(file) {
        let path = root.join(file);
        if !path.exists() {
            let _ = files::write_text_atomic(
                &path,
                "% Literaturdatenbank (BibTeX) – Einträge über „Referenzen → Zitat einfügen“ oder Zotero hinzufügen.\n",
            );
        }
    }
}

// ---------------------------------------------------------------- Allgemein

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: String,
    bundle: BundleInfo,
    available_fonts: Vec<String>,
    /// Testversion mit lokalem Update-Feed (Feature `update-testfeed`)
    update_testfeed: bool,
}

/// Nur erhalten, wenn hinter `\end{document}` wirklich etwas steht (sonst die übliche Leerzeile).
fn text_after_document(postamble: &str) -> String {
    if postamble.trim().is_empty() {
        String::new()
    } else {
        postamble.to_string()
    }
}

#[tauri::command]
async fn app_info(app: AppHandle, allow_online: bool) -> Result<AppInfo, String> {
    let config = bundle_config(&app, allow_online)?;
    let version = updates::current_version().to_string();
    blocking(move || {
        let available_fonts = core::settings::AVAILABLE_FONTS
            .iter()
            .filter(|font| **font == core::settings::DEFAULT_FONT || fonts::is_installed(font))
            .map(|font| font.to_string())
            .collect();
        Ok(AppInfo {
            version,
            bundle: texbundle::bundle_info(&config),
            available_fonts,
            update_testfeed: updates::TESTFEED_BUILD,
        })
    })
    .await
}

#[tauri::command]
fn set_tex_options(state: State<'_, AppState>, options: TexOptions) {
    if let Ok(mut current) = state.tex.lock() {
        *current = options;
    }
}

/// Systemprüfung: mitgelieferte und gefundene Komponenten, mit Lösungsvorschlag.
#[tauri::command]
async fn system_check(app: AppHandle) -> Result<system::SystemCheck, String> {
    let bundle = bundle_config(&app, false)?;
    let data_dir = app.path().app_data_dir().ok();
    let webview_version = tauri::webview_version().map_err(|error| {
        format!("Die WebView-Laufzeit wurde nicht gefunden ({error}). Unter Windows bitte die Microsoft-Edge-WebView2-Laufzeit installieren; unter Linux das Paket webkit2gtk-4.1.")
    });
    blocking(move || {
        Ok(system::run(system::CheckInput {
            bundle,
            data_dir,
            webview_version,
            check_zotero: true,
        }))
    })
    .await
}

// ---------------------------------------------------------------- LaTeX-Kern

#[tauri::command]
async fn export_document(
    app: AppHandle,
    document: Value,
    settings: Value,
    custom_preamble: Option<String>,
    exact_code: Option<String>,
    partial: Option<bool>,
) -> Result<ExportResult, String> {
    let dirs = addon_dirs(&app)?;
    blocking(move || {
        let settings = DocumentSettings::from_value(&settings);
        let addon_preamble = dirs.preamble();
        let options = ExportOptions {
            settings: &settings,
            custom_preamble: custom_preamble.as_deref(),
            addon_preamble: &addon_preamble,
        };
        // Teildatei ohne Präambel (Review-Nachprüfung M-2): Änderungen mit Präfix, siehe `core::partial_file`.
        let partial = partial.unwrap_or(false);
        // Ohne `exact_code` (oder bei gleichem Text) unverändert wie bisher.
        let Some(exact) = exact_code else {
            return Ok(if partial {
                core::partial_file::export_partial(&document, &options)
            } else {
                export_core(&document, &options)
            });
        };
        let (mut result, codes) =
            core::export::export_with_block_codes_mode(&document, &options, partial);
        if exact != result.latex {
            let count = document
                .get("content")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            result.block_lines = core::cursor::locate_block_lines(&exact, &codes, count);
            result.block_lines_located = true;
        }
        Ok(result)
    })
    .await
}

/// Zu speichernder Inhalt einer Teildatei ohne Präambel (`core::partial_file::file_text`).
#[tauri::command]
async fn partial_file_text(
    latex: String,
    generated_preamble: String,
) -> Result<core::partial_file::PartialText, String> {
    blocking(move || Ok(core::partial_file::file_text(&latex, &generated_preamble))).await
}

#[tauri::command]
async fn import_latex(source: String, settings: Value) -> Result<ImportResult, String> {
    blocking(move || {
        Ok(import_core(
            &source,
            &DocumentSettings::from_value(&settings),
        ))
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncResult {
    document: Value,
    settings: DocumentSettings,
    custom_preamble: Option<String>,
    warnings: Vec<String>,
    raw_block_count: usize,
    missing_resources: Vec<String>,
    /// Zeilen je oberstem Block im übergebenen `code` ([0, 0] = kein Code) – für den Cursor-Sync.
    block_lines: Vec<[u32; 2]>,
}

/// Code-Ansicht → visuelle Ansicht. Entspricht die Präambel der beim Wechsel
/// erzeugten, bleibt sie „verwaltet“; sonst wird sie zur eigenen Präambel.
#[tauri::command]
async fn code_to_document(
    code: String,
    settings: Value,
    generated_preamble: Option<String>,
    custom_preamble: Option<String>,
    project_root: Option<String>,
    locate_blocks: Option<bool>,
) -> Result<SyncResult, String> {
    let root = project_root_opt(&project_root);
    let locate_blocks = locate_blocks.unwrap_or(false);
    blocking(move || {
        let mut settings = DocumentSettings::from_value(&settings);
        let imported = import_core(&code, &settings);
        let mut custom = custom_preamble.filter(|text| !text.trim().is_empty());
        if let Some(preamble) = &imported.preamble {
            let generated = generated_preamble.as_deref().unwrap_or("");
            if same_latex(preamble, generated) {
                custom = None;
            } else if custom
                .as_deref()
                .is_none_or(|known| !same_latex(known, preamble))
            {
                let mut merged =
                    serde_json::to_value(&settings).map_err(|error| error.to_string())?;
                merge_json(&mut merged, &imported.settings_patch);
                settings = DocumentSettings::from_value(&merged);
                custom = Some(preamble.trim_end().to_string());
            }
            // Text hinter dem Dokumentende gehört zur Datei, auch bei unveränderter Präambel
            settings.after_document = text_after_document(&imported.postamble);
            (settings.body_start, settings.body_end) = core::export::body_margins(&code);
        }
        let missing_resources = match &root {
            Some(root) => files::missing_resources(&code, root)
                .into_iter()
                .map(|resource| resource.path)
                .collect(),
            None => Vec::new(),
        };
        // Ortung (zweiter Export) nur auf Anforderung: nur der Moduswechsel braucht sie.
        let block_lines = if locate_blocks {
            core::cursor::locate_for_document(
                &imported.doc,
                &ExportOptions {
                    settings: &settings,
                    custom_preamble: custom.as_deref(),
                    addon_preamble: &[],
                },
                &code,
            )
        } else {
            Vec::new()
        };
        Ok(SyncResult {
            document: imported.doc,
            settings,
            custom_preamble: custom,
            warnings: imported.warnings,
            raw_block_count: imported.raw_block_count,
            missing_resources,
            block_lines,
        })
    })
    .await
}

/// Cursor-Sync visuell → Code (Position des Texthinweises im Block des angezeigten Codes).
#[tauri::command]
async fn cursor_to_code(
    code: String,
    block_lines: Vec<[u32; 2]>,
    block: usize,
    hint: core::cursor::CursorHint,
) -> Result<core::cursor::CodeCursor, String> {
    blocking(move || Ok(core::cursor::to_code(&code, &block_lines, block, &hint))).await
}

/// Cursor-Sync Code → visuell (Block und Texthinweis zu Zeile/Spalte).
#[tauri::command]
async fn cursor_to_block(
    code: String,
    block_lines: Vec<[u32; 2]>,
    line: u32,
    column: u32,
) -> Result<Option<core::cursor::BlockCursor>, String> {
    blocking(move || Ok(core::cursor::to_block(&code, &block_lines, line, column))).await
}

fn project_root_opt(path: &Option<String>) -> Option<PathBuf> {
    path.as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

/// Diagramm (Daten + Art) → Inhalt eines `tikzpicture` (pgfplots), Modell als erste Kommentarzeile.
#[tauri::command]
fn chart_to_latex(chart: core::chart::Chart) -> Result<String, String> {
    core::chart::to_latex(&chart)
}

/// Diagramm-Modell aus dem Code eines TikZ-Blocks (zum erneuten Bearbeiten).
#[tauri::command]
fn chart_from_code(code: String) -> Option<core::chart::Chart> {
    core::chart::from_code(&code)
}

/// Tabelle aus eingefügtem Text (aus Excel kopiert, CSV mit `;` oder `,`).
#[tauri::command]
fn chart_parse_table(text: String) -> Vec<Vec<String>> {
    core::chart::parse_table(&text)
}

/// Zitatsuche beim Tippen in der Literaturdatei des Projekts.
#[tauri::command]
async fn bib_search(
    app: AppHandle,
    project_root: String,
    file: String,
    query: String,
) -> Result<Vec<bibtex::BibHit>, String> {
    let cache = app.state::<AppState>().bib.clone();
    blocking(move || {
        let path = bib_path(&project_root, &file)?;
        Ok(bibtex::search(&cache.entries(&path), &query, 8))
    })
    .await
}

/// Literaturansicht: Einträge mit Problemen und Verwendung.
#[tauri::command]
async fn bib_report(
    project_root: String,
    file: String,
    cited: Vec<String>,
) -> Result<core::bib_check::LiteratureReport, String> {
    blocking(move || {
        let path = bib_path(&project_root, &file)?;
        let entries = if path.exists() {
            bibtex::parse(&files::read_text(&path)?)
        } else {
            Vec::new()
        };
        Ok(core::bib_check::report(&entries, &cited))
    })
    .await
}

// ---------------------------------------------------------------- Serienbriefe

static SERIAL_CANCELLED: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

fn serial_cancelled() -> std::sync::MutexGuard<'static, std::collections::BTreeSet<String>> {
    SERIAL_CANCELLED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SerialRequest {
    document: Value,
    settings: Value,
    custom_preamble: Option<String>,
    project_root: Option<String>,
    data: String,
    folder: String,
    allow_online: bool,
}

/// Je Zeile der Datendatei ein PDF.
#[tauri::command]
async fn serial_export(
    app: AppHandle,
    window: tauri::WebviewWindow,
    request: SerialRequest,
) -> Result<serial::SerialResult, String> {
    let dirs = addon_dirs(&app)?;
    let config = bundle_config(&app, request.allow_online)?;
    let label = window.label().to_string();
    serial_cancelled().remove(&label);
    let progress = app.clone();
    blocking(move || {
        let addon_preamble = dirs.preamble();
        let root = project_root_opt(&request.project_root);
        serial::run(
            &serial::SerialInput {
                document: &request.document,
                settings: &request.settings,
                custom_preamble: request.custom_preamble.as_deref(),
                addon_preamble: &addon_preamble,
                project_root: root.as_deref(),
                data: Path::new(&request.data),
                folder: Path::new(&request.folder),
            },
            &config,
            &dirs.search_paths(),
            &mut |done, total| {
                let _ = progress.emit_to(
                    label.as_str(),
                    "serial-progress",
                    serde_json::json!({ "done": done, "total": total }),
                );
                !serial_cancelled().contains(&label)
            },
        )
    })
    .await
}

#[tauri::command]
fn serial_cancel(window: tauri::WebviewWindow) {
    serial_cancelled().insert(window.label().to_string());
}

// ---------------------------------------------------------------- Export HTML, Markdown, EPUB

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WebExport {
    path: String,
    /// `html` | `md` | `epub`
    format: String,
    document: Value,
    settings: Value,
    custom_preamble: Option<String>,
    project_root: Option<String>,
    /// LaTeX → MathML (von der Oberfläche mit KaTeX gesetzt)
    math: std::collections::HashMap<String, String>,
    /// Zeitstempel fürs EPUB
    modified: String,
}

#[tauri::command]
async fn export_web(export: WebExport) -> Result<Vec<String>, String> {
    blocking(move || {
        let settings = DocumentSettings::from_value(&export.settings);
        let root = project_root_opt(&export.project_root);
        let bibliography = export
            .project_root
            .as_deref()
            .and_then(|root| bib_path(root, &settings.bibliography.file).ok())
            .and_then(|path| files::read_text(&path).ok())
            .map(|text| bibtex::parse(&text))
            .unwrap_or_default();
        let preamble = export.custom_preamble.unwrap_or_default();
        let image = |path: &str| {
            let root = root.as_deref()?;
            let loaded = images::docx_project_image(root, path, &preamble).ok()??;
            Some((format!("image/{}", loaded.extension), loaded.bytes))
        };
        let source = core::web_export::Source {
            document: &export.document,
            settings: &settings,
            bibliography: &bibliography,
            math: &export.math,
            image: &image,
        };
        let (bytes, warnings) = match export.format.as_str() {
            "html" => {
                let (text, warnings) = core::web_export::html::document(&source);
                (text.into_bytes(), warnings)
            }
            "md" => {
                let (text, warnings) = core::web_export::markdown::document(&source);
                (text.into_bytes(), warnings)
            }
            "epub" => core::web_export::epub::document(&source, &export.modified)?,
            other => return Err(format!("Unbekanntes Format „{other}“.")),
        };
        files::write_bytes_atomic(Path::new(&export.path), &bytes)?;
        Ok(warnings)
    })
    .await
}

// ---------------------------------------------------------------- Rechtschreibung

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SpellResult {
    /// gibt es ein Wörterbuch für die Sprache?
    available: bool,
    /// Funde je übergebenem Text
    blocks: Vec<Vec<spell::Miss>>,
}

fn spell_bcp47(language: &str) -> &'static str {
    core::languages::get(language).bcp47.as_str()
}

#[tauri::command]
async fn spell_check(
    app: AppHandle,
    texts: Vec<String>,
    language: String,
    project_root: Option<String>,
) -> Result<SpellResult, String> {
    let data = data_dir(&app)?;
    let spelling = app.state::<AppState>().spelling.clone();
    blocking(move || {
        let Some(checker) = spelling.checker(&data, spell_bcp47(&language))? else {
            return Ok(SpellResult {
                available: false,
                blocks: Vec::new(),
            });
        };
        let extra = spell::extra_words(&data, project_root_opt(&project_root).as_deref());
        Ok(SpellResult {
            available: true,
            blocks: texts
                .iter()
                .map(|text| checker.check(text, &extra))
                .collect(),
        })
    })
    .await
}

#[tauri::command]
async fn spell_suggest(
    app: AppHandle,
    word: String,
    language: String,
) -> Result<Vec<String>, String> {
    let data = data_dir(&app)?;
    let spelling = app.state::<AppState>().spelling.clone();
    blocking(move || {
        Ok(spelling
            .checker(&data, spell_bcp47(&language))?
            .map(|checker| checker.suggest(&word))
            .unwrap_or_default())
    })
    .await
}

/// `project_root`: ins Projektwörterbuch, sonst ins Benutzerwörterbuch.
#[tauri::command]
async fn spell_add_word(
    app: AppHandle,
    word: String,
    project_root: Option<String>,
) -> Result<(), String> {
    let data = data_dir(&app)?;
    blocking(move || spell::add_word(&data, project_root_opt(&project_root).as_deref(), &word))
        .await
}

#[tauri::command]
async fn spell_add_dictionary(app: AppHandle, path: String) -> Result<String, String> {
    let data = data_dir(&app)?;
    let spelling = app.state::<AppState>().spelling.clone();
    blocking(move || spell::add_dictionary(&data, Path::new(&path), &spelling)).await
}

// ---------------------------------------------------------------- Verknüpfte Daten

fn data_root(project_root: &str) -> Result<PathBuf, String> {
    project_root_opt(&Some(project_root.to_string()))
        .ok_or_else(|| "Kein Projektordner vorhanden.".to_string())
}

/// Datei verknüpfen: liegt sie außerhalb des Projekts, wird sie nach `Daten/` kopiert.
#[tauri::command]
async fn data_link_file(
    app: AppHandle,
    project_root: String,
    source: String,
) -> Result<String, String> {
    let store = data_dir(&app)?;
    blocking(move || daten::link_file(&data_root(&project_root)?, Path::new(&source), &store)).await
}

#[tauri::command]
async fn data_inspect(
    app: AppHandle,
    project_root: String,
    file: String,
    language: String,
) -> Result<daten::Inspection, String> {
    let store = data_dir(&app)?;
    let cache = app.state::<AppState>().data.clone();
    blocking(move || daten::inspect(&data_root(&project_root)?, &file, &language, &store, &cache))
        .await
}

#[tauri::command]
async fn data_extract(
    app: AppHandle,
    project_root: String,
    link: core::daten::DataLink,
    language: String,
) -> Result<core::daten::Extract, String> {
    let cache = app.state::<AppState>().data.clone();
    blocking(move || daten::extract(&data_root(&project_root)?, &link, &language, &cache)).await
}

/// Zustand der Verknüpfungen des Dokuments (`ok`, `changed`, `missing`, `error`).
#[tauri::command]
async fn data_links_status(
    app: AppHandle,
    project_root: String,
    links: Vec<core::daten::DataLink>,
    language: String,
) -> Result<Vec<daten::LinkStatus>, String> {
    let store = data_dir(&app)?;
    let cache = app.state::<AppState>().data.clone();
    blocking(move || {
        Ok(daten::status(
            &data_root(&project_root)?,
            &links,
            &language,
            &store,
            &cache,
        ))
    })
    .await
}

#[tauri::command]
async fn data_refresh_from_original(
    app: AppHandle,
    project_root: String,
    file: String,
) -> Result<(), String> {
    let store = data_dir(&app)?;
    blocking(move || daten::refresh_from_original(&data_root(&project_root)?, &file, &store)).await
}

// ---------------------------------------------------------------- Versionsverlauf und Vergleich

/// Wo der Verlauf eines Dokuments liegt.
/// - `project`: Projektdatei (.visutex-Container) – Arbeitskopie im lokalen App-Datenordner,
///   beim Speichern in die Datei gepackt (reist mit der Datei)
/// - `file`: einzelne .tex-Datei – `location`: `app` (App-Datenordner), `beside` (Ordner
///   `.visutex-versionen` neben dem Dokument) oder `custom` (`dir`)
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum VersionStore {
    Project {
        path: String,
    },
    File {
        path: String,
        #[serde(default)]
        location: String,
        #[serde(default)]
        dir: Option<String>,
    },
}

fn local_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(root) = setup::sandbox() {
        return Ok(root.join("daten-lokal"));
    }
    app.path()
        .app_local_data_dir()
        .map_err(|error| format!("Datenordner nicht verfügbar: {error}"))
}

fn version_dir(app: &AppHandle, store: &VersionStore) -> Result<PathBuf, String> {
    let (VersionStore::Project { path } | VersionStore::File { path, .. }) = store;
    if path.trim().is_empty() {
        return Err("Versionen gibt es erst, wenn das Dokument gespeichert ist.".into());
    }
    let document = PathBuf::from(path);
    let stem = document
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "dokument".into());
    Ok(match store {
        VersionStore::Project { .. } => {
            container::work_dir(&local_data_dir(app)?, &document).join("versionen")
        }
        VersionStore::File { location, dir, .. } => match (location.as_str(), dir) {
            ("beside", _) => parent_dir(&document)?.join(".visutex-versionen").join(stem),
            ("custom", Some(dir)) if !dir.trim().is_empty() => {
                PathBuf::from(dir).join(format!("{stem}-{}", history::path_key(path)))
            }
            _ => history::store_dir(&local_data_dir(app)?, path),
        },
    })
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis() as u64)
}

/// Projektdateien, die zu einer Version gehören (Bilder, Literatur, Teildateien …).
fn version_files(latex: &str, root: &Path) -> Vec<(String, PathBuf)> {
    files::local_resource_files(latex, root)
        .into_iter()
        .map(|relative| {
            let path = root.join(&relative);
            (relative, path)
        })
        .collect()
}

/// Ordner des Verlaufs (für die Anzeige „Gespeichert in …“).
#[tauri::command]
fn history_location(app: AppHandle, store: VersionStore) -> Result<String, String> {
    Ok(version_dir(&app, &store)?.display().to_string())
}

/// Versionen eines Dokuments (neueste zuerst).
#[tauri::command]
async fn history_list(
    app: AppHandle,
    store: VersionStore,
) -> Result<Vec<history::VersionInfo>, String> {
    let dir = version_dir(&app, &store)?;
    blocking(move || Ok(history::list(&dir))).await
}

/// Legt eine Version an (beim Speichern automatisch, mit Namen auf Wunsch des Nutzers);
/// `root`: Projektordner – dessen Bilder/Literatur gehören mit zur Version.
#[tauri::command]
async fn history_snapshot(
    app: AppHandle,
    store: VersionStore,
    latex: String,
    name: Option<String>,
    root: Option<String>,
) -> Result<Option<history::VersionInfo>, String> {
    let dir = version_dir(&app, &store)?;
    let (VersionStore::Project { path } | VersionStore::File { path, .. }) = store;
    blocking(move || {
        let files = project_root_opt(&root)
            .map(|root| version_files(&latex, &root))
            .unwrap_or_default();
        history::snapshot(&dir, &path, &latex, &files, name.as_deref(), now_ms())
    })
    .await
}

#[tauri::command]
async fn history_read(app: AppHandle, store: VersionStore, id: String) -> Result<String, String> {
    let dir = version_dir(&app, &store)?;
    blocking(move || history::read(&dir, &id)).await
}

/// Bilder/Literatur einer Version zurück in den Projektordner (nur abweichende Dateien).
#[tauri::command]
async fn history_restore_files(
    app: AppHandle,
    store: VersionStore,
    id: String,
    root: String,
) -> Result<Vec<String>, String> {
    let dir = version_dir(&app, &store)?;
    blocking(move || history::restore_files(&dir, &id, Path::new(&root))).await
}

#[tauri::command]
async fn history_rename(
    app: AppHandle,
    store: VersionStore,
    id: String,
    name: String,
) -> Result<history::VersionInfo, String> {
    let dir = version_dir(&app, &store)?;
    blocking(move || history::rename(&dir, &id, &name)).await
}

#[tauri::command]
async fn history_delete(app: AppHandle, store: VersionStore, id: String) -> Result<(), String> {
    let dir = version_dir(&app, &store)?;
    blocking(move || history::delete(&dir, &id)).await
}

/// Kopie der Projektdatei zum Weitergeben: ohne Versionsverlauf bzw. als reines LaTeX-Projekt-ZIP
/// (für Overleaf und andere Editoren). `target`: leer = temporäre Datei (zum Teilen).
#[tauri::command]
async fn project_copy(
    app: AppHandle,
    path: String,
    target: Option<String>,
    keep_versions: bool,
    keep_meta: bool,
) -> Result<String, String> {
    let temporary = app
        .path()
        .app_cache_dir()
        .map_err(|error| format!("Cache-Ordner nicht verfügbar: {error}"))?
        .join("teilen");
    blocking(move || {
        let source = PathBuf::from(&path);
        if !container::is_container(&source) {
            return Err("Bitte zuerst als VisuTeX-Projekt speichern.".into());
        }
        let target = match target.filter(|target| !target.trim().is_empty()) {
            Some(target) => PathBuf::from(target),
            None => {
                let _ = std::fs::remove_dir_all(&temporary);
                std::fs::create_dir_all(&temporary).map_err(|error| error.to_string())?;
                temporary.join(source.file_name().ok_or("Ungültiger Dateiname.")?)
            }
        };
        container::copy_filtered(&source, &target, keep_versions, keep_meta)?;
        Ok(target.display().to_string())
    })
    .await
}

/// LaTeX-Projekt als ZIP für Overleaf und andere Editoren: `.tex` + Bilder/Literatur/Teildateien,
/// ohne VisuTeX-Daten. Gibt nicht gefundene Dateien zurück.
#[tauri::command]
async fn export_latex_zip(
    path: String,
    latex: String,
    assets: Vec<EmbeddedAsset>,
    source_root: Option<String>,
) -> Result<Vec<String>, String> {
    blocking(move || {
        let target = PathBuf::from(&path);
        let root = project_root_opt(&source_root).ok_or("Kein Projektordner vorhanden.")?;
        files::write_assets(&root, &assets)?;
        // eigene TeX-Dateien von VisuTeX (z. B. deutscher IEEE-Stil) mitliefern
        core::support::write_files(&latex, &root, false)?;
        let list = files::local_resource_files(&latex, &root);
        let staging = target.with_file_name(format!(
            ".~{}.tmp.zip",
            target
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default()
        ));
        let missing = container::write(
            &staging,
            &container::Contents {
                main_name: &container::main_name(&target),
                latex: &latex,
                project_json: "{}",
                root: &root,
                files: &list,
                versions: None,
            },
        )?;
        let result = container::copy_filtered(&staging, &target, false, false);
        let _ = std::fs::remove_file(&staging);
        result?;
        Ok(missing)
    })
    .await
}

// ------------------------------------------------------------------ Word-Dokumente (.docx)

/// Höchstgröße einer Word-Datei beim Öffnen (der ZIP-Leser begrenzt zusätzlich den entpackten Inhalt).
const MAX_DOCX_FILE: u64 = 256 * 1024 * 1024;

/// Word-Dokument öffnen: der Inhalt wird zu einem neuen, ungespeicherten VisuTeX-Dokument
/// (Arbeitsordner wie bei neuen Dokumenten, Bilder in `Abbildungen/`).
#[tauri::command]
async fn import_docx(app: AppHandle, path: String) -> Result<OpenedProject, String> {
    let root = new_temp_root(&app)?;
    let handle = app.clone();
    let cleanup = root.clone();
    let result = blocking(move || {
        let path = PathBuf::from(path);
        let size = std::fs::metadata(&path)
            .map_err(|error| format!("Die Word-Datei ist nicht lesbar: {error}"))?
            .len();
        if size > MAX_DOCX_FILE {
            return Err("Die Word-Datei ist zu groß (höchstens 256 MB).".into());
        }
        let bytes = std::fs::read(&path)
            .map_err(|error| format!("Die Word-Datei ist nicht lesbar: {error}"))?;
        let mut store = |image: &core::docx::DocxImage| {
            images::store_image_bytes(&root, &image.stem, &image.extension, &image.bytes)
                .map(|stored| stored.latex_path)
        };
        let imported = core::docx::import_docx(&bytes, &mut store)?;
        let mut settings =
            serde_json::to_value(DocumentSettings::default()).map_err(|error| error.to_string())?;
        merge_json(&mut settings, &imported.settings_patch);
        let settings = DocumentSettings::from_value(&settings);
        ensure_bib_file(&root, &settings);
        let loaded = LoadedProject {
            project: Project::new(settings, imported.doc),
            assets: Vec::new(),
            warnings: imported.warnings,
            migrated: false,
        };
        finish_opened(&handle, loaded, root, None, "visutex", true)
    })
    .await;
    if result.is_err() {
        // eben angelegter Arbeitsordner (nur Bilder aus diesem Import) – nichts liegen lassen
        let _ = std::fs::remove_dir_all(&cleanup);
    }
    result
}

/// Meldung bei Abbruch (die Oberfläche erkennt sie und zeigt keinen Fehlerdialog).
const EXPORT_CANCELLED: &str = "Export abgebrochen.";

/// Fenster, deren laufender Word-Export abgebrochen werden soll.
static DOCX_CANCELLED: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

fn docx_cancelled(window: &str) -> bool {
    DOCX_CANCELLED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(window)
}

#[tauri::command]
async fn cancel_docx_export(window: tauri::WebviewWindow) {
    DOCX_CANCELLED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(window.label().to_string());
}

/// Dokument als Word-Datei schreiben. LaTeX-Inhalte ohne Word-Entsprechung (TikZ, eigene
/// Umgebungen, Titelseiten …) werden mit der eingebauten TeX-Engine als Bild gesetzt.
/// Gibt Hinweise zu nicht oder nur näherungsweise übernommenen Inhalten zurück.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn export_docx(
    app: AppHandle,
    window: tauri::WebviewWindow,
    path: String,
    document: Value,
    settings: Value,
    custom_preamble: Option<String>,
    project_root: Option<String>,
    options: core::docx::DocxExportOptions,
    allow_online: bool,
) -> Result<Vec<String>, String> {
    let dirs = addon_dirs(&app)?;
    let config = bundle_config(&app, allow_online)?;
    let progress_window = window.label().to_string();
    let progress_app = app.clone();
    DOCX_CANCELLED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&progress_window);
    blocking(move || {
        let settings = DocumentSettings::from_value(&settings);
        let root = project_root_opt(&project_root);
        let addon_preamble = dirs.preamble();
        let exported = export_core(
            &document,
            &ExportOptions {
                settings: &settings,
                custom_preamble: custom_preamble.as_deref(),
                addon_preamble: &addon_preamble,
            },
        );
        if let Some(root) = &root {
            // eingebettete Bilder und eigene TeX-Dateien für das Setzen bereitstellen
            files::write_assets(root, &exported.assets)?;
            core::support::write_files(&exported.latex, root, false)?;
        }
        let bibliography = root.as_ref().and_then(|root| {
            let file = settings.bibliography.file.trim();
            (!file.is_empty() && is_safe_relative_path(file))
                .then(|| files::read_text(&root.join(file)).ok())
                .flatten()
        });
        let preamble = exported.preamble.clone();
        // Bilder nur aus dem Projektordner und begrenzt groß; abgelehnte Pfade für die Hinweise
        let mut outside: Vec<String> = Vec::new();
        let mut too_large: Vec<String> = Vec::new();
        let mut load_image = |src: &str, latex_path: &str| {
            if let Some((extension, bytes)) = core::docx::image_from_data_url(src) {
                return images::docx_image(&extension, bytes);
            }
            let root = root.as_deref()?;
            match images::docx_project_image(root, latex_path, &preamble) {
                Ok(image) => image,
                Err(skip) => {
                    let list = match skip {
                        images::DocxImageSkip::Outside => &mut outside,
                        images::DocxImageSkip::TooLarge => &mut too_large,
                    };
                    let path = latex_path.trim().to_string();
                    if !list.contains(&path) {
                        list.push(path);
                    }
                    None
                }
            }
        };
        let search_paths = dirs.search_paths();
        let mut progress = |done: usize, total: usize| {
            let _ = progress_app.emit_to(
                progress_window.as_str(),
                "docx-progress",
                serde_json::json!({ "done": done, "total": total }),
            );
        };
        let mut render = |blocks: &[String]| {
            preview::render_blocks_png(
                &preamble,
                blocks,
                root.as_deref(),
                &search_paths,
                &config,
                &mut progress,
                &|| docx_cancelled(&progress_window),
            )
            .into_iter()
                .map(|image| {
                    image.map(|image| core::docx::LoadedImage {
                        bytes: image.png,
                        extension: "png".into(),
                        width_emu: (image.width_pt * 12_700.0) as u64,
                        height_emu: (image.height_pt * 12_700.0) as u64,
                    })
                })
                .collect()
        };
        let result = core::docx::export_docx(
            &document,
            &core::docx::DocxSources {
                settings: &settings,
                custom_preamble: custom_preamble.as_deref(),
                bibliography: bibliography.as_deref(),
                options,
            },
            &mut load_image,
            &mut render,
        )?;
        if docx_cancelled(&progress_window) {
            return Err(EXPORT_CANCELLED.to_string());
        }
        files::write_bytes_atomic(Path::new(&path), &result.bytes)?;
        let mut warnings = result.warnings;
        if !outside.is_empty() {
            warnings.push(format!(
                "Bilder außerhalb des Projektordners nicht übernommen (bitte in den Projektordner kopieren): {}",
                outside.join(", ")
            ));
        }
        if !too_large.is_empty() {
            warnings.push(format!(
                "Bilder größer als 64 MB nicht übernommen: {}",
                too_large.join(", ")
            ));
        }
        Ok(warnings)
    })
    .await
}

/// Vergleich zweier Fassungen (Zeilen, geänderte Zeilen wortweise).
#[tauri::command]
async fn compare_texts(old: String, new: String) -> Result<core::diff::TextDiff, String> {
    blocking(move || Ok(core::diff::compare(&old, &new, core::diff::CONTEXT))).await
}

/// Skizze (Raster-Modell) → TikZ/CircuiTikZ-Code.
#[tauri::command]
fn sketch_to_latex(sketch: core::sketch::Sketch) -> core::sketch::SketchCode {
    core::sketch::to_latex(&sketch)
}

/// Skizzenmodell aus dem Code eines TikZ-Blocks (zum erneuten Bearbeiten).
#[tauri::command]
fn sketch_from_code(code: String) -> Option<core::sketch::Sketch> {
    core::sketch::from_code(&code)
}

// ------------------------------------------------------------------ Einrichtung und Updates

fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(root) = setup::sandbox() {
        return Ok(root.join("daten"));
    }
    app.path()
        .app_data_dir()
        .map_err(|error| format!("Datenordner nicht verfügbar: {error}"))
}

/// Startet `exe` neu und beendet diese Instanz (nach kurzer Pause, damit die Antwort ankommt).
/// `--neustart=<pid>`: die neue Instanz wartet auf das Ende dieser, bevor sie Single-Instance
/// übernimmt – sonst übergäbe sie sich an die (noch laufende) alte und endete sofort.
fn restart_into(app: &AppHandle, exe: PathBuf) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        // Add-on-Prozesse vor dem Start der neuen Instanz beenden (eine laufende Add-on-EXE würde ein
        // Update des Add-ons sperren; die neue Instanz startet sie wieder). Plan R1, A.6.3.
        addon_runtime::app::shutdown_all();
        if std::process::Command::new(&exe)
            .arg(launch::restart_argument())
            .spawn()
            .is_ok()
        {
            app.exit(0);
        } else {
            // Neue Instanz startet nicht: diese läuft weiter, also auch ihre Add-ons
            addon_runtime::app::resume(&app);
        }
    });
}

#[tauri::command]
async fn setup_status(app: AppHandle) -> Result<setup::SetupStatus, String> {
    let dir = data_dir(&app)?;
    blocking(move || Ok(setup::status(&dir))).await
}

/// Installieren und die installierte Kopie starten.
#[tauri::command]
async fn setup_install(app: AppHandle, options: setup::InstallOptions) -> Result<String, String> {
    let dir = data_dir(&app)?;
    let exe = blocking(move || setup::install(&options, &dir)).await?;
    let text = exe.display().to_string();
    restart_into(&app, exe);
    Ok(text)
}

#[tauri::command]
async fn setup_use_portable(app: AppHandle) -> Result<(), String> {
    let dir = data_dir(&app)?;
    blocking(move || setup::use_portable(&dir)).await
}

#[tauri::command]
async fn setup_set_autostart(app: AppHandle, enabled: bool) -> Result<(), String> {
    let dir = data_dir(&app)?;
    blocking(move || setup::set_autostart(&dir, enabled)).await
}

/// Deinstallieren und beenden.
#[tauri::command]
async fn setup_uninstall(app: AppHandle) -> Result<(), String> {
    let dir = data_dir(&app)?;
    let cache = cache_dir_root(&app);
    let resume = app.clone();
    blocking(move || {
        // Add-on-Prozesse vorher beenden (sie liegen im Datenordner und hielten Dateien offen).
        addon_runtime::app::shutdown_all();
        let result = setup::uninstall(&dir, &cache);
        if result.is_err() {
            // Deinstallation gescheitert: die App läuft weiter, ihre Add-ons auch
            addon_runtime::app::resume(&resume);
        }
        result
    })
    .await?;
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        handle.exit(0);
    });
    Ok(())
}

/// Gespeicherte Datei teilen (Windows: Teilen-Fenster, Linux: E-Mail mit Anhang).
#[tauri::command]
async fn share_file(window: tauri::WebviewWindow, path: String) -> Result<String, String> {
    blocking(move || share::share(&window, std::path::Path::new(&path))).await
}

#[tauri::command]
async fn update_check() -> Result<updates::UpdateInfo, String> {
    blocking(updates::check).await
}

/// Neue Version laden, Programmdatei ersetzen und neu starten. Fortschritt als Ereignis
/// `update-progress` ({ loaded, total }).
#[tauri::command]
async fn update_install(app: AppHandle, name: String) -> Result<(), String> {
    // URL, Größe und Prüfsumme kommen aus der letzten Update-Prüfung, nicht von der Oberfläche
    let asset = updates::checked_asset(&name)?;
    let work = cache_dir_root(&app).join("update");
    let emitter = app.clone();
    let restart = blocking(move || {
        let mut last = 0u64;
        updates::install(&asset, &work, &mut |loaded, total| {
            // höchstens etwa alle 1 MB melden
            if loaded - last >= 1 << 20 || loaded == total {
                last = loaded;
                let _ = emitter.emit(
                    "update-progress",
                    serde_json::json!({ "loaded": loaded, "total": total }),
                );
            }
        })
    })
    .await?;
    match restart {
        Some(exe) => restart_into(&app, exe),
        // Setup.exe übernimmt (still) und startet VisuTeX danach selbst neu
        None => {
            let handle = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(400));
                handle.exit(0);
            });
        }
    }
    Ok(())
}

/// deb/rpm: Paket laden, prüfen und im Download-Ordner ablegen (Fortschritt wie bei
/// `update_install`); installiert wird nicht – das übernimmt die Softwareverwaltung.
#[tauri::command]
async fn update_download_package(
    app: AppHandle,
    name: String,
) -> Result<updates::PackageDownload, String> {
    let asset = updates::checked_asset(&name)?;
    let work = cache_dir_root(&app).join("update");
    blocking(move || {
        let mut last = 0u64;
        updates::download_package(&asset, &work, &mut |loaded, total| {
            if loaded - last >= 1 << 20 || loaded == total {
                last = loaded;
                let _ = app.emit(
                    "update-progress",
                    serde_json::json!({ "loaded": loaded, "total": total }),
                );
            }
        })
    })
    .await
}

/// Das zuletzt heruntergeladene Paket der Softwareverwaltung übergeben (`xdg-open`).
#[tauri::command]
async fn update_open_package(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let path = updates::last_package().ok_or("Kein heruntergeladenes Paket vorhanden.")?;
    app.opener()
        .open_path(path.display().to_string(), None::<&str>)
        .map_err(|error| format!("Paket konnte nicht geöffnet werden: {error}"))
}

/// Symbole des Skizzier-Werkzeugs (SVG), beim Bauen eingebettet (≈ 0,5 MB). Bewusst keine
/// Datei neben dem Programm: eine dort liegengebliebene ältere Fassung passte nicht mehr zum Katalog.
const EMBEDDED_SKETCH_SYMBOLS: &str = include_str!("../resources/sketch-symbols.json");

/// Alle Symbole des Skizzier-Werkzeugs (CircuiTikZ-Bauteile, TikZ-Formen) mit
/// Vorschaubild und Anschlüssen (aus `resources/sketch-symbols.json`).
#[tauri::command]
async fn sketch_catalog() -> Result<core::sketch_catalog::Catalog, String> {
    static CATALOG: std::sync::OnceLock<core::sketch_catalog::Catalog> = std::sync::OnceLock::new();
    if let Some(catalog) = CATALOG.get() {
        return Ok(catalog.clone());
    }
    let catalog = blocking(|| core::sketch_catalog::build_catalog(EMBEDDED_SKETCH_SYMBOLS)).await?;
    Ok(CATALOG.get_or_init(|| catalog).clone())
}

/// Signaturen (Präambel, Katalog, Nutzung, Add-ons) für die Bedienelemente unbekannter Befehle.
/// Add-on-Befehle (`latexCommands`, R4-j) kommen aus den eingeschalteten Add-ons; `addon_ids` (nicht leer)
/// beschränkt auf diese.
#[tauri::command]
async fn command_signatures(
    app: AppHandle,
    preamble: String,
    document: Option<Value>,
    addon_ids: Option<Vec<String>>,
) -> Result<Vec<core::signatures::Signature>, String> {
    blocking(move || {
        let wanted = addon_ids.filter(|ids| !ids.is_empty());
        let addon: Vec<core::signatures::Signature> = addon_dirs(&app)
            .map(|dirs| dirs.list())
            .unwrap_or_default()
            .into_iter()
            .filter(|addon| addon.enabled)
            .filter(|addon| {
                wanted
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&addon.manifest.id))
            })
            .flat_map(|addon| {
                core::signatures::addon_signatures(
                    &addon.manifest.latex_commands,
                    &addon.manifest.name,
                )
            })
            .collect();
        Ok(core::signatures::all_signatures(
            &preamble,
            &document.unwrap_or(Value::Null),
            addon,
        ))
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ParsedInvocation {
    signature: core::signatures::Signature,
    invocation: core::signatures::Invocation,
}

/// Zerlegt den Code eines `rawLatexInline`/`rawLatexBlock` in Argument-Spannen (Name aus dem
/// Code). `None`, wenn die Form nicht zerlegbar ist – dann bleibt der Code-Dialog.
#[tauri::command]
async fn parse_invocation(
    latex: String,
    preamble: String,
    document: Option<Value>,
) -> Result<Option<ParsedInvocation>, String> {
    blocking(move || {
        let signatures = core::signatures::all_signatures(
            &preamble,
            &document.unwrap_or(Value::Null),
            Vec::new(),
        );
        Ok(
            core::signatures::parse_with(&latex, &signatures).map(|(signature, invocation)| {
                ParsedInvocation {
                    signature,
                    invocation,
                }
            }),
        )
    })
    .await
}

/// Ersetzt nur die geänderten Argumente eines Aufrufs (der Rest bleibt zeichengleich).
#[tauri::command]
async fn replace_args(
    latex: String,
    preamble: String,
    document: Option<Value>,
    changes: Vec<core::signatures::ArgChange>,
) -> Result<String, String> {
    blocking(move || {
        let signatures = core::signatures::all_signatures(
            &preamble,
            &document.unwrap_or(Value::Null),
            Vec::new(),
        );
        let (signature, invocation) = core::signatures::parse_with(&latex, &signatures)
            .ok_or_else(|| "Dieser Befehl lässt sich nicht in Felder zerlegen.".to_string())?;
        core::signatures::replace_args(&latex, &invocation, &signature, &changes)
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PatchedBlock {
    block: Value,
    /// `false`: nicht geflickt (kein Original, mehrfach vorhanden …) – normaler Neuaufbau
    patched: bool,
}

/// „Original flicken“: ersetzt `old_fragment` im Originalcode des bearbeiteten Blocks
/// `document.content[block_index]` durch `new_fragment` und setzt den Fingerabdruck neu, damit
/// der Export nur diese Stelle ändert. `document` ist das ganze Dokument im bearbeiteten Zustand
/// (Vorlauf wie beim Export).
#[tauri::command]
async fn patch_block_source(
    document: Value,
    block_index: usize,
    old_fragment: String,
    new_fragment: String,
    settings: Value,
    custom_preamble: Option<String>,
) -> Result<PatchedBlock, String> {
    blocking(move || {
        let settings = DocumentSettings::from_value(&settings);
        let (block, patched) = core::export::patch_block_source(
            &document,
            block_index,
            &old_fragment,
            &new_fragment,
            &settings,
            custom_preamble.as_deref(),
        );
        Ok(PatchedBlock { block, patched })
    })
    .await
}

/// Eigene Makros einer Präambel (für die Anzeige im Editor).
#[tauri::command]
async fn preamble_macros(preamble: String) -> Result<Vec<core::macros::MacroDef>, String> {
    blocking(move || Ok(core::macros::collect(&preamble))).await
}

#[tauri::command]
async fn analyze_document(document: Value) -> Result<Analysis, String> {
    blocking(move || Ok(analysis::analyze(&document))).await
}

/// Abgabe-Check: typische Probleme vor der Abgabe (Querverweise, Literatur, Abbildungen,
/// Gliederung, Platzhalter, Kommentare, überlange Zeilen aus dem letzten Kompilieren).
#[tauri::command]
async fn review_document(
    document: Value,
    project_root: Option<String>,
    bibliography: String,
    compile: Option<core::review::CompileInfo>,
    language: Option<String>,
) -> Result<Vec<core::review::Finding>, String> {
    let root = project_root_opt(&project_root);
    blocking(move || {
        let bibliography = bibliography.trim().to_string();
        let source = (!bibliography.is_empty())
            .then(|| {
                root.as_ref()
                    .and_then(|root| std::fs::read_to_string(root.join(&bibliography)).ok())
            })
            .flatten();
        let file_exists = |path: &str| match &root {
            // ungespeichertes Dokument: Bilder liegen eingebettet vor
            None => true,
            Some(root) => {
                let base = root.join(path);
                base.is_file()
                    || ["pdf", "png", "jpg", "jpeg", "eps", "svg"]
                        .iter()
                        .any(|extension| base.with_extension(extension).is_file())
            }
        };
        let image_size = |path: &str| {
            let root = root.as_ref()?;
            let file = images::resolve_in_project(root, path)?;
            ["", "png", "jpg", "jpeg"].iter().find_map(|extension| {
                let file = if extension.is_empty() {
                    file.clone()
                } else {
                    file.with_extension(extension)
                };
                // nur innerhalb des Projekts, nur der Kopf der Datei wird gelesen
                pathguard::relative_inside(root, &file)?;
                image::image_dimensions(&file).ok()
            })
        };
        let mut findings = core::review::review(&core::review::ReviewInput {
            document: &document,
            bibliography: source.as_deref(),
            file_exists: &file_exists,
            image_size: &image_size,
            compile: compile.as_ref(),
            language: language.as_deref(),
        });
        // Literaturdatei gewählt, aber nicht vorhanden – statt „keine Literaturdatei gewählt“
        if !bibliography.is_empty() && source.is_none() {
            for finding in &mut findings {
                if finding.code == "citation-no-bibliography" {
                    finding.code = "bibliography-missing";
                    finding.detail = bibliography.clone();
                }
            }
        }
        Ok(findings)
    })
    .await
}

#[tauri::command]
async fn check_resources(
    latex: String,
    project_root: Option<String>,
) -> Result<Vec<files::Resource>, String> {
    let root = project_root_opt(&project_root);
    blocking(move || {
        Ok(match root {
            Some(root) => files::missing_resources(&latex, &root),
            None => Vec::new(),
        })
    })
    .await
}

// ---------------------------------------------------------------- Kompilieren und PDF

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CompileResult {
    pdf_id: u64,
    pages: Vec<PageSize>,
    messages: Vec<TexMessage>,
    duration_ms: u64,
    /// Fehlende TeX-Dateien (PDF trotzdem erzeugt)
    missing_files: Vec<String>,
    /// Überlange Zeilen und zu volle Seiten (für den Abgabe-Check)
    layout_issues: Vec<core::review::LayoutIssue>,
    /// Fingerabdruck je Seite: gleiche Seiten muss die Vorschau nicht neu zeichnen (R3-8)
    page_fingerprints: Vec<String>,
}

#[tauri::command]
async fn compile_document(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    latex: String,
    project_root: Option<String>,
    assets: Vec<EmbeddedAsset>,
    allow_online: bool,
) -> Result<CompileResult, CompileFailure> {
    // F5 ersetzt einen laufenden Live-Lauf desselben Fensters; eigene Marke, damit Schließen des
    // Fensters auch F5 abbricht (Review N3)
    tex_worker::cancel_live(window.label());
    let owner = format!("{}#f5", window.label());
    compile_document_run(
        app,
        window,
        state,
        latex,
        project_root,
        assets,
        allow_online,
        (owner, 0),
    )
    .await
}

/// Live-Setzen (R3-7): wie `compile_document`, bricht aber den vorigen Live-Lauf des Fensters ab;
/// ein abgebrochener Lauf endet mit `cancelled: true`.
#[tauri::command]
async fn live_compile(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    latex: String,
    project_root: Option<String>,
    assets: Vec<EmbeddedAsset>,
    allow_online: bool,
    seq: u64,
) -> Result<CompileResult, CompileFailure> {
    // `seq`: Laufnummer der Oberfläche – ein zu spät eintreffender älterer Lauf bricht den neueren
    // nicht ab (Review M3)
    let owner = window.label().to_string();
    compile_document_run(
        app,
        window,
        state,
        latex,
        project_root,
        assets,
        allow_online,
        (owner, seq),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn compile_document_run(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    latex: String,
    project_root: Option<String>,
    assets: Vec<EmbeddedAsset>,
    allow_online: bool,
    (owner, seq): (String, u64),
) -> Result<CompileResult, CompileFailure> {
    let fail = |message: String| CompileFailure::simple(message);
    let config = bundle_config(&app, allow_online).map_err(fail)?;
    let root = ensure_project_root(&project_root).map_err(fail)?;
    // Ungespeichertes Dokument mit eingebetteten Bildern (z. B. aus der Zwischenablage): die Bilder
    // brauchen einen Ordner, sonst erschienen nur Platzhalter.
    let root = match root {
        None if !assets.is_empty() => Some(unsaved_root(window.label()).map_err(fail)?),
        other => other,
    };
    let search_paths = addon_dirs(&app).map_err(fail)?.search_paths();
    // Abbruchmarke erst nach den fehlbaren Schritten (kein liegengebliebener Eintrag, Review N8)
    let token = tex_worker::begin_live(&owner, seq);
    if token.is_cancelled() {
        return Err(CompileFailure::cancelled());
    }
    let handle = app.clone();
    // Fortschritt und PDF gehören dem auslösenden Fenster
    let label = window.label().to_string();
    let progress_label = label.clone();
    let started = std::time::Instant::now();
    let run_token = token.clone();
    let window_label = label.clone();
    let output = tauri::async_runtime::spawn_blocking(move || {
        if let Some(root) = &root {
            files::write_assets(root, &assets).map_err(fail)?;
            // Fehlende Bilder werden beim Kompilieren durch Platzhalter ersetzt
            // (prepare.rs), fehlende .bib erzeugen nur BibTeX-Warnungen – abbrechen
            // nur bei fehlenden eingebundenen Teildateien.
            let missing: Vec<String> = files::missing_resources(&latex, root)
                .into_iter()
                .filter(|resource| matches!(resource.command.as_str(), "input" | "include"))
                .map(|resource| resource.path)
                .collect();
            if !missing.is_empty() {
                return Err(fail(format!(
                    "Fehlende Dateien im Projektordner „{}“: {}",
                    root.display(),
                    missing.join(", ")
                )));
            }
        }
        let engine_latex = format!("{}{latex}", fonts::hint_prefix(&latex));
        let mut progress = |text: &str| {
            let _ = handle.emit_to(
                progress_label.as_str(),
                "compile-progress",
                text.to_string(),
            );
        };
        // Setz-Dienst (R3-6) mit vorkompilierter Präambel (R3-3, nur geprüft) und Hilfsdateien
        let mut output = compile::compile_document(
            CompileRequest {
                latex: engine_latex.clone(),
                project_root: root,
                extra_search_paths: search_paths,
            },
            &config,
            &mut progress,
            Some(&run_token),
        )
        .map_err(|mut failure| {
            core::texlog::locate_columns(&mut failure.messages, &engine_latex, &latex);
            failure
        })?;
        core::texlog::locate_columns(&mut output.messages, &engine_latex, &latex);
        let layout_issues = core::review::layout_issues(&output.log);
        let mut stored = pdf::load(output.pdf).map_err(fail)?;
        stored.synctex = output.synctex.as_deref().map(core::synctex::parse);
        let fingerprints = pdf::page_fingerprints(&stored);
        Ok::<_, CompileFailure>((
            stored,
            output.messages,
            output.missing_files,
            layout_issues,
            fingerprints,
        ))
    })
    .await
    .map_err(|error| fail(format!("Interner Fehler: {error}")));
    tex_worker::end_live(&owner, &token);
    let (stored, messages, missing_files, layout_issues, page_fingerprints) = output??;
    // Fenster inzwischen geschlossen: kein PDF für ein geschlossenes Fenster ablegen (Review N3)
    if token.is_cancelled() || app.get_webview_window(&window_label).is_none() {
        return Err(CompileFailure::cancelled());
    }
    let (pdf_id, pages) = state.pdfs.insert(&label, stored);
    Ok(CompileResult {
        pdf_id,
        pages,
        messages,
        duration_ms: started.elapsed().as_millis() as u64,
        missing_files,
        layout_issues,
        page_fingerprints,
    })
}

/// Doppelklick in der PDF-Vorschau → Zeile im kompilierten Dokument (SyncTeX). Punkt in bp ab
/// links oben.
#[tauri::command]
async fn synctex_to_source(
    state: State<'_, AppState>,
    pdf_id: u64,
    page: usize,
    x: f32,
    y: f32,
) -> Result<Option<u32>, String> {
    let stored = state.pdfs.get(pdf_id)?;
    Ok(stored
        .synctex
        .as_ref()
        .and_then(|sync| sync.line_at(page, x, y)))
}

/// „Im PDF zeigen“: Zeile des kompilierten Dokuments → Stelle im PDF (SyncTeX).
#[tauri::command]
async fn synctex_to_pdf(
    state: State<'_, AppState>,
    pdf_id: u64,
    line: u32,
) -> Result<Option<core::synctex::PdfPoint>, String> {
    let stored = state.pdfs.get(pdf_id)?;
    Ok(stored
        .synctex
        .as_ref()
        .and_then(|sync| sync.pdf_for_line(line)))
}

/// PDF-Notizen (R2.3) aus einer vom Nutzer gewählten Datei lesen (nur dieser Pfad wird gelesen).
/// Fremde PDFs werden im Kindprozess ausgewertet (Review M6): ein Absturz oder eine Endlosschleife
/// im Parser beendet nicht die App.
#[tauri::command]
async fn pdf_notes_read(path: String) -> Result<pdf_worker::PdfNotesFile, String> {
    blocking(move || pdf_worker::read(&path)).await
}

#[derive(serde::Deserialize)]
struct NoteAnchor {
    page: usize,
    x: f32,
    y: f32,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct NoteLocation {
    /// Zeile im kompilierten Dokument (SyncTeX)
    line: Option<u32>,
    /// exact (Seite gleich) | approximate (Seite weicht ab) | none (keine Zuordnung)
    quality: &'static str,
}

/// Ordnet Notizen über SyncTeX der aktuellen Kompilierung zu; Seiten mit anderem Fingerabdruck
/// (ältere Fassung) gelten nur als ungefähr.
#[tauri::command]
async fn pdf_notes_locate(
    state: State<'_, AppState>,
    pdf_id: u64,
    fingerprints: Vec<String>,
    anchors: Vec<NoteAnchor>,
) -> Result<Vec<NoteLocation>, String> {
    let stored = state.pdfs.get(pdf_id)?;
    blocking(move || {
        let current = pdf::page_fingerprints(&stored);
        let Some(sync) = stored.synctex.as_ref() else {
            return Ok(anchors
                .iter()
                .map(|_| NoteLocation {
                    line: None,
                    quality: "none",
                })
                .collect());
        };
        Ok(anchors
            .iter()
            .take(core::pdf_notes::MAX_NOTES)
            .map(|anchor| {
                let line = sync.line_at(anchor.page, anchor.x, anchor.y);
                let same = fingerprints.get(anchor.page).is_some()
                    && fingerprints.get(anchor.page) == current.get(anchor.page);
                NoteLocation {
                    line,
                    quality: match (line, same) {
                        (None, _) => "none",
                        (Some(_), true) => "exact",
                        (Some(_), false) => "approximate",
                    },
                }
            })
            .collect())
    })
    .await
}

#[tauri::command]
async fn render_pdf_page(
    state: State<'_, AppState>,
    pdf_id: u64,
    page: usize,
    scale: f32,
) -> Result<tauri::ipc::Response, String> {
    let stored = state.pdfs.get(pdf_id)?;
    let png = blocking(move || pdf::render_page_png(&stored, page, scale)).await?;
    Ok(tauri::ipc::Response::new(png))
}

/// Ganze PDF-Seite als SVG-Text (Vektor, weißer Hintergrund).
#[tauri::command]
async fn render_pdf_page_svg(
    state: State<'_, AppState>,
    pdf_id: u64,
    page: usize,
) -> Result<String, String> {
    let stored = state.pdfs.get(pdf_id)?;
    blocking(move || pdf::render_page_svg_white(&stored, page)).await
}

#[tauri::command]
async fn save_pdf(state: State<'_, AppState>, pdf_id: u64, path: String) -> Result<(), String> {
    let stored = state.pdfs.get(pdf_id)?;
    blocking(move || files::write_bytes_atomic(Path::new(&path), &stored.bytes)).await
}

/// TikZ-/CircuiTikZ-Vorschau als PNG-data-URL.
#[tauri::command]
async fn render_tikz(
    app: AppHandle,
    code: String,
    environment: String,
    options: String,
    allow_online: bool,
) -> Result<String, String> {
    let trimmed = code.trim().to_string();
    if trimmed.is_empty() {
        return Err("Der TikZ-Code ist leer.".into());
    }
    if trimmed.len() > 100_000 {
        return Err("TikZ-Zeichnungen dürfen höchstens 100.000 Zeichen enthalten.".into());
    }
    let environment = if environment == "circuitikz" {
        "circuitikz"
    } else {
        "tikzpicture"
    };
    let options = options.trim().replace(['\r', '\n'], " ");
    let config = bundle_config(&app, allow_online)?;
    let dirs = addon_dirs(&app)?;
    blocking(move || {
        let addon_preamble = dirs.preamble().join("\n");
        let circuit = if environment == "circuitikz" {
            "\\usepackage[european]{circuitikz}\n"
        } else {
            ""
        };
        // Diagramme (Achsen) brauchen pgfplots
        let plots = if core::chart::uses_pgfplots(&trimmed) {
            "\\usepackage{pgfplots}\n\\pgfplotsset{compat=1.18}\n"
        } else {
            ""
        };
        let option_text = if options.is_empty() { String::new() } else { format!("[{options}]") };
        let document = format!(
            "\\documentclass[border=4pt]{{standalone}}\n\\usepackage{{amsmath,amssymb}}\n\\usepackage{{tikz}}\n\\usetikzlibrary{{arrows.meta,positioning,calc,shapes.geometric}}\n{circuit}{plots}{addon_preamble}\n\\begin{{document}}\n\\begin{{{environment}}}{option_text}\n{trimmed}\n\\end{{{environment}}}\n\\end{{document}}\n"
        );
        let output = compile::compile(
            CompileRequest {
                latex: document,
                project_root: None,
                extra_search_paths: dirs.search_paths(),
            },
            &config,
            &mut |_| {},
        )
        .map_err(|failure| failure.message)?;
        let stored = pdf::load(output.pdf)?;
        // Vektorgrafik (standalone schneidet bereits zu); Größe wie die frühere 2,5-fach-PNG
        let view = pdf::page_view(&stored, 0).ok_or("Die Vorschau ist leer.")?;
        let svg = pdf::render_page_svg(&stored, 0)?;
        Ok(pdf::svg_data_url(&pdf::stack_svg(&[(svg, view)], 2.5)))
    })
    .await
}

/// Vorschau-Bilder für Roh-LaTeX-Blöcke (Tabellen, Titelseiten, eigene Umgebungen …)
/// mit der Präambel des Dokuments.
#[tauri::command]
async fn render_latex_previews(
    app: AppHandle,
    preamble: String,
    blocks: Vec<String>,
    project_root: Option<String>,
    allow_online: bool,
) -> Result<Vec<preview::BlockPreview>, String> {
    let config = bundle_config(&app, allow_online)?;
    let search_paths = addon_dirs(&app)?.search_paths();
    let root = project_root_opt(&project_root);
    blocking(move || {
        Ok(preview::render_blocks(
            &preamble,
            &blocks,
            root.as_deref(),
            &search_paths,
            &config,
        ))
    })
    .await
}

/// Bilddatei wie LaTeX auflösen (Unterordner, \graphicspath, ohne Endung, PDF).
#[tauri::command]
async fn resolve_image(
    app: AppHandle,
    project_root: String,
    path: String,
    preamble: Option<String>,
) -> Result<preview::ResolvedImage, String> {
    let handle = app.clone();
    blocking(move || {
        let root = PathBuf::from(project_root);
        let resolved = preview::resolve_image(&root, &path, preamble.as_deref().unwrap_or(""));
        // Bilder in Unterordnern bzw. per \graphicspath auch für das Asset-Protokoll freigeben –
        // nur, wenn die Datei nach `canonicalize` im Projektordner liegt (`relative` ist dann der
        // bereinigte Pfad darin; textlich `projekt/../..` zählt nicht)
        if let Some(relative) = &resolved.relative {
            if let Some(parent) = root.join(relative).parent() {
                allow_asset_directory(&handle, parent);
            }
        }
        Ok(resolved)
    })
    .await
}

// ---------------------------------------------------------------- Projekte und Dateien

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenedProject {
    project: Project,
    /// Projektordner (Bilder, .bib)
    root: String,
    /// Gespeicherte Datei (leer bei Vorlagen/neuen Dokumenten)
    path: Option<String>,
    /// visutex | tex
    kind: String,
    warnings: Vec<String>,
    missing_files: Vec<String>,
    stamp: Option<FileStamp>,
    temporary: bool,
    /// Per `\input`/`\include` eingebundene Teildateien (relativ zum Projektordner)
    included_files: Vec<String>,
    /// Teildatei ohne Präambel (`core::partial_file`): beim Speichern nur den Inhalt schreiben
    partial: bool,
}

fn finish_opened(
    app: &AppHandle,
    loaded: LoadedProject,
    root: PathBuf,
    path: Option<PathBuf>,
    kind: &str,
    temporary: bool,
) -> Result<OpenedProject, String> {
    files::write_assets(&root, &loaded.assets)?;
    allow_asset_directory(app, &root);
    let missing_files =
        project::referenced_files(&loaded.project.document, &loaded.project.settings)
            .into_iter()
            .filter(|file| !root.join(file).is_file())
            .collect();
    Ok(OpenedProject {
        stamp: path.as_deref().and_then(files::stamp),
        project: loaded.project,
        root: root.display().to_string(),
        path: path.map(|path| path.display().to_string()),
        kind: kind.into(),
        warnings: loaded.warnings,
        missing_files,
        temporary,
        included_files: Vec::new(),
        partial: false,
    })
}

#[tauri::command]
async fn new_project(
    app: AppHandle,
    template: Option<String>,
    addon: Option<String>,
    language: Option<String>,
) -> Result<OpenedProject, String> {
    let root = new_temp_root(&app)?;
    let dirs = addon_dirs(&app)?;
    let handle = app.clone();
    blocking(move || {
        // Leere Dokumente in der Sprache der Oberfläche (Vorlagen behalten ihre Sprache)
        let neutral = matches!(
            template.as_deref(),
            None | Some("leer-bericht" | "leer-artikel")
        ) && addon.is_none();
        let mut loaded = match (template.as_deref(), addon.as_deref()) {
            (Some(template), Some(addon)) => {
                project::parse_project(&dirs.template(addon, template)?)?
            }
            (Some(template), None) => LoadedProject {
                project: templates::build(template)?,
                assets: Vec::new(),
                warnings: Vec::new(),
                migrated: false,
            },
            _ => LoadedProject {
                project: Project::new(DocumentSettings::default(), project::empty_document()),
                assets: Vec::new(),
                warnings: Vec::new(),
                migrated: false,
            },
        };
        if let Some(language) = language.filter(|_| neutral) {
            if core::languages::all()
                .iter()
                .any(|entry| entry.id == language)
            {
                loaded.project.settings.language = language;
            }
        }
        ensure_bib_file(&root, &loaded.project.settings);
        finish_opened(&handle, loaded, root, None, "visutex", true)
    })
    .await
}

#[tauri::command]
async fn load_project(app: AppHandle, path: String) -> Result<OpenedProject, String> {
    let handle = app.clone();
    let local = local_data_dir(&app)?;
    blocking(move || {
        let path = PathBuf::from(path);
        // Projektdatei als Container (ZIP wie .docx): in den Arbeitsordner entpacken
        if container::is_container(&path) {
            let work = container::work_dir(&local, &path);
            let root = work.join("dateien");
            let json = container::extract(&path, &root, &work.join("versionen"))?;
            let loaded = project::parse_project(&json)?;
            return finish_opened(&handle, loaded, root, Some(path), "visutex", false);
        }
        let root = parent_dir(&path)?;
        let text = files::read_text(&path)?;
        let is_tex = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("tex"));
        if is_tex {
            // Mehrteilige Projekte: \input/\include im Körper einlesen (beim
            // Speichern werden die Teildateien wieder getrennt geschrieben).
            let expanded = core::includes::expand(&text, &root);
            let text = expanded.latex;
            let partial = core::partial_file::is_partial_source(&text);
            let mut settings = DocumentSettings::default();
            let imported = import_core(&text, &settings);
            let mut merged = serde_json::to_value(&settings).map_err(|error| error.to_string())?;
            merge_json(&mut merged, &imported.settings_patch);
            settings = DocumentSettings::from_value(&merged);
            settings.after_document = text_after_document(&imported.postamble);
            (settings.body_start, settings.body_end) = core::export::body_margins(&text);
            let mut project = Project::new(settings, imported.doc);
            project.custom_preamble = imported.preamble.map(|text| text.trim_end().to_string());
            project.code = Some(text.clone());
            let included_files = expanded.files.clone();
            let mut warnings = imported.warnings;
            warnings.extend(expanded.warnings);
            if !expanded.files.is_empty() {
                warnings.push(format!(
                    "Teildateien eingebunden (werden beim Speichern zurückgeschrieben): {}",
                    expanded.files.join(", ")
                ));
            }
            let missing: Vec<String> = files::missing_resources(&text, &root)
                .into_iter()
                .map(|resource| resource.path)
                .collect();
            if !missing.is_empty() {
                warnings.push(format!(
                    "Fehlende Dateien im Projektordner: {}",
                    missing.join(", ")
                ));
            }
            let loaded = LoadedProject {
                project,
                assets: Vec::new(),
                warnings,
                migrated: false,
            };
            let mut opened = finish_opened(&handle, loaded, root, Some(path), "tex", false)?;
            opened.included_files = included_files;
            opened.partial = partial;
            return Ok(opened);
        }
        let loaded = project::parse_project(&text)?;
        finish_opened(&handle, loaded, root, Some(path), "visutex", false)
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedFile {
    root: String,
    path: String,
    stamp: Option<FileStamp>,
    missing_files: Vec<String>,
    /// beim Speichern angelegte Version (Projektdatei)
    version: Option<history::VersionInfo>,
    /// Version konnte nicht angelegt werden (Speichern selbst hat geklappt)
    version_error: Option<String>,
    /// .tex wurde als UTF-8 gespeichert, weil die ursprüngliche Kodierung ein Zeichen nicht kennt
    encoding_changed: bool,
}

/// Versionsverlauf beim Speichern einer Projektdatei.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct SaveVersions {
    /// Verlauf in die Projektdatei packen (sonst nur auf diesem Computer)
    include: bool,
    /// Name der Version (*Version speichern …*)
    name: Option<String>,
}

#[tauri::command]
async fn save_project(
    app: AppHandle,
    path: String,
    project: Value,
    source_root: Option<String>,
    latex: Option<String>,
    versions: Option<SaveVersions>,
    previous_path: Option<String>,
) -> Result<SavedFile, String> {
    let handle = app.clone();
    let local = local_data_dir(&app)?;
    blocking(move || {
        let path = PathBuf::from(path);
        let root = parent_dir(&path)?;
        let settings =
            DocumentSettings::from_value(project.get("settings").unwrap_or(&Value::Null));
        let document = project
            .get("document")
            .cloned()
            .unwrap_or_else(project::empty_document);
        let text_field = |key: &str| {
            project
                .get(key)
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty())
                .map(str::to_string)
        };
        let mut model = Project::new(settings, document);
        model.custom_preamble = text_field("customPreamble");
        model.code = text_field("code");
        if project.get("lastMode").and_then(Value::as_str) == Some("code") {
            model.last_mode = "code".into();
        }
        // Projektdatei als Container (wie .docx): LaTeX + Projektdateien + Verlauf in einer Datei
        if let Some(latex) = latex {
            let source = project_root_opt(&source_root).unwrap_or(root);
            let options = versions.unwrap_or_default();
            let versions_dir = container::work_dir(&local, &path).join("versionen");
            // Speichern unter: bisherigen Verlauf mitnehmen
            if let Some(previous) =
                previous_path.filter(|previous| *previous != path.to_string_lossy())
            {
                if !versions_dir.join("index.json").is_file() {
                    let previous_path = PathBuf::from(&previous);
                    let candidates = [
                        container::work_dir(&local, &previous_path).join("versionen"),
                        history::store_dir(&local, &previous),
                    ];
                    if let Some(found) = candidates
                        .iter()
                        .find(|dir| dir.join("index.json").is_file())
                    {
                        history::copy_store(found, &versions_dir)?;
                    }
                }
            }
            let mut list = files::local_resource_files(&latex, &source);
            for file in project::referenced_files(&model.document, &model.settings) {
                if !list.contains(&file) && source.join(&file).is_file() {
                    list.push(file);
                }
            }
            let snapshot_files: Vec<(String, PathBuf)> = list
                .iter()
                .map(|relative| (relative.clone(), source.join(relative)))
                .collect();
            let (version, version_error) = match history::snapshot(
                &versions_dir,
                &path.to_string_lossy(),
                &latex,
                &snapshot_files,
                options.name.as_deref(),
                now_ms(),
            ) {
                Ok(version) => (version, None),
                Err(error) => (None, Some(error)),
            };
            let missing_files = container::write(
                &path,
                &container::Contents {
                    main_name: &container::main_name(&path),
                    latex: &latex,
                    project_json: &project::serialize_project(&model)?,
                    root: &source,
                    files: &list,
                    versions: options.include.then_some(versions_dir.as_path()),
                },
            )?;
            allow_asset_directory(&handle, &source);
            return Ok(SavedFile {
                root: source.display().to_string(),
                stamp: files::stamp(&path),
                path: path.display().to_string(),
                missing_files,
                version,
                version_error,
                encoding_changed: false,
            });
        }
        let mut missing_files = Vec::new();
        if let Some(source) = project_root_opt(&source_root) {
            missing_files = files::copy_project_files(
                &source,
                &root,
                &project::referenced_files(&model.document, &model.settings),
            )?;
        }
        files::write_text_atomic(&path, &project::serialize_project(&model)?)?;
        allow_asset_directory(&handle, &root);
        Ok(SavedFile {
            root: root.display().to_string(),
            stamp: files::stamp(&path),
            path: path.display().to_string(),
            missing_files,
            version: None,
            version_error: None,
            encoding_changed: false,
        })
    })
    .await
}

/// Speichert ein vollständiges LaTeX-Dokument und kopiert alle lokalen
/// Ressourcen (Bilder, .bib, eigene Pakete, Add-on-TeX-Dateien) mit.
#[tauri::command]
async fn export_tex(
    app: AppHandle,
    path: String,
    latex: String,
    assets: Vec<EmbeddedAsset>,
    source_root: Option<String>,
) -> Result<SavedFile, String> {
    let dirs = addon_dirs(&app)?;
    let handle = app.clone();
    blocking(move || {
        let path = PathBuf::from(path);
        let root = parent_dir(&path)?;
        files::write_assets(&root, &assets)?;
        let mut missing_files = Vec::new();
        if let Some(source) = project_root_opt(&source_root) {
            files::write_assets(&source, &assets)?;
            let resources = files::local_resource_files(&latex, &source);
            missing_files = files::copy_project_files(&source, &root, &resources)?;
        }
        // Eigene Dateien von VisuTeX (z. B. deutscher IEEE-Stil) mitliefern
        core::support::write_files(&latex, &root, false)?;
        for file in dirs.tex_files() {
            if let Some(name) = file.file_name() {
                let target = root.join(name);
                if !target.exists() {
                    std::fs::copy(&file, &target).map_err(|error| {
                        format!("Add-on-Datei konnte nicht kopiert werden: {error}")
                    })?;
                }
            }
        }
        missing_files.extend(
            files::missing_resources(&latex, &root)
                .into_iter()
                .filter(|resource| {
                    resource.command != "usepackage" && resource.command != "documentclass"
                })
                .map(|resource| resource.path),
        );
        missing_files.dedup();
        // Eingebundene Teildateien (\input/\include) wieder getrennt schreiben –
        // nur, wenn sich ihr Inhalt geändert hat.
        let (main, parts) = core::includes::split(&latex);
        for part in parts {
            let target = root.join(&part.path);
            let unchanged = std::fs::read(&target)
                .map(|existing| existing == part.content.as_bytes())
                .unwrap_or(false);
            if !unchanged {
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).map_err(|error| {
                        format!("Ordner für „{}“ nicht anlegbar: {error}", part.path)
                    })?;
                }
                files::write_text_atomic(&target, &part.content)?;
            }
        }
        files::write_text_atomic(&path, &main)?;
        let encoding_changed = files::take_encoding_notice(&path);
        allow_asset_directory(&handle, &root);
        Ok(SavedFile {
            root: root.display().to_string(),
            stamp: files::stamp(&path),
            path: path.display().to_string(),
            missing_files,
            version: None,
            version_error: None,
            encoding_changed,
        })
    })
    .await
}

// ---------------------------------------------------------------- Folien-Editor

/// Präsentation → vollständiges Beamer-Dokument (+ eingebettete Bilder).
#[tauri::command]
async fn slides_to_latex(
    deck: core::slides::SlideDeck,
) -> Result<core::slides::SlidesLatex, String> {
    blocking(move || Ok(core::slides::deck_to_latex(&deck))).await
}

/// SVG-Datei als TikZ-Zeichnung (F26).
#[tauri::command]
async fn svg_to_tikz(path: String) -> Result<core::svg_tikz::TikzDrawing, String> {
    blocking(move || {
        let bytes =
            crate::pathguard::read_limited(Path::new(&path), core::svg::MAX_SVG_BYTES as u64)?;
        core::svg_tikz::convert(&bytes)
    })
    .await
}

/// Ist `path` ein Beamer-Dokument mit Folien? Dann als Präsentation (wörtlich erhalten, siehe `core::beamer`).
#[tauri::command]
async fn beamer_probe(path: String) -> Result<Option<core::slides::SlideDeck>, String> {
    blocking(move || {
        let text = files::read_text(Path::new(&path))?;
        if !core::beamer::is_beamer(&text) {
            return Ok(None);
        }
        let dir = Path::new(&path)
            .parent()
            .map(|dir| dir.display().to_string())
            .unwrap_or_default();
        // Ohne Folien (nur Rahmen-Makros o. Ä.) bleibt es ein gewöhnliches Dokument
        Ok(core::beamer::import(&text, &dir).ok())
    })
    .await
}

#[tauri::command]
async fn slides_load(path: String) -> Result<core::slides::SlideDeck, String> {
    blocking(move || {
        let bytes = std::fs::read(&path)
            .map_err(|error| format!("„{path}“ konnte nicht gelesen werden: {error}"))?;
        core::slides::parse_deck(&String::from_utf8_lossy(&bytes))
    })
    .await
}

#[tauri::command]
async fn slides_save(
    path: String,
    mut deck: core::slides::SlideDeck,
) -> Result<Option<FileStamp>, String> {
    blocking(move || {
        core::slides::sanitize(&mut deck);
        let json = serde_json::to_string_pretty(&deck)
            .map_err(|error| format!("Präsentation nicht speicherbar: {error}"))?;
        let path = PathBuf::from(path);
        files::write_text_atomic(&path, &json)?;
        Ok(files::stamp(&path))
    })
    .await
}

/// Präsentation kompilieren (Beamer). Eingebettete Bilder landen in einem
/// temporären Arbeitsordner, nicht neben der Foliendatei.
#[tauri::command]
async fn slides_compile(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    deck: core::slides::SlideDeck,
    allow_online: bool,
) -> Result<CompileResult, CompileFailure> {
    let source_dir = deck.beamer.as_ref().map(|source| source.source_dir.clone());
    let exported = blocking(move || Ok(core::slides::deck_to_latex(&deck)))
        .await
        .map_err(CompileFailure::simple)?;
    // Je Fenster ein eigener Arbeitsordner (zwei Fenster kompilieren sonst in dieselben Dateien)
    // Geöffnetes Beamer-Dokument: im Ordner der Originaldatei setzen (relative Bilder und Dateien)
    let root = match source_dir.filter(|dir| Path::new(dir).is_dir()) {
        Some(dir) => PathBuf::from(dir),
        None => slides_work_dir(window.label()),
    };
    compile_document(
        app,
        window,
        state,
        exported.latex,
        Some(root.display().to_string()),
        exported.assets,
        allow_online,
    )
    .await
}

/// Handzettel als PDF speichern (`per_page`: 1, 2, 4 oder 6 Folien je Seite).
#[tauri::command]
async fn slides_handout(
    app: AppHandle,
    window: tauri::WebviewWindow,
    deck: core::slides::SlideDeck,
    per_page: u8,
    notes: bool,
    path: String,
    allow_online: bool,
) -> Result<(), String> {
    let config = bundle_config(&app, allow_online)?;
    let search = addon_dirs(&app)?.search_paths();
    let work = slides_work_dir(window.label()).join("handzettel");
    blocking(move || {
        let pdf = handout::build(&deck, per_page, notes, &work, search, &config)?;
        files::write_bytes_atomic(Path::new(&path), &pdf)
    })
    .await
}

/// Bilddatei für eine Folie als data:-URL (konvertiert nicht webtaugliche Formate).
#[tauri::command]
async fn slides_read_image(path: String) -> Result<images::SlideImage, String> {
    blocking(move || images::slide_image(Path::new(&path))).await
}

#[tauri::command]
async fn file_stamp(path: String) -> Result<Option<FileStamp>, String> {
    blocking(move || Ok(files::stamp(Path::new(&path)))).await
}

#[tauri::command]
async fn read_text_file(path: String) -> Result<String, String> {
    blocking(move || files::read_text(Path::new(&path))).await
}

#[tauri::command]
fn allow_project_dir(app: AppHandle, root: String) {
    allow_asset_directory(&app, Path::new(&root));
}

// ---------------------------------------------------------------- Bilder

#[tauri::command]
async fn import_image(
    source: String,
    project_root: String,
) -> Result<images::ImportedImage, String> {
    blocking(move || images::import_image_file(Path::new(&source), Path::new(&project_root))).await
}

#[tauri::command]
async fn import_image_data(
    data_url: String,
    project_root: String,
) -> Result<images::ImportedImage, String> {
    blocking(move || images::import_image_data_url(&data_url, Path::new(&project_root))).await
}

// ---------------------------------------------------------------- Literatur

fn bib_path(project_root: &str, file: &str) -> Result<PathBuf, String> {
    let file = file.trim().replace('\\', "/");
    if file.is_empty()
        || !is_safe_relative_path(&file)
        || !file.to_ascii_lowercase().ends_with(".bib")
    {
        return Err("Bitte zuerst eine Literaturdatei (.bib) im Projektordner festlegen.".into());
    }
    Ok(Path::new(project_root).join(file))
}

#[tauri::command]
async fn read_bib(project_root: String, file: String) -> Result<Vec<BibEntry>, String> {
    blocking(move || {
        let path = bib_path(&project_root, &file)?;
        if !path.exists() {
            return Ok(Vec::new());
        }
        Ok(bibtex::parse(&files::read_text(&path)?))
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BibMerge {
    added: Vec<String>,
    skipped: Vec<String>,
    keys: Vec<String>,
}

fn merge_into_bib(path: &Path, additions: &str) -> Result<BibMerge, String> {
    let existing = if path.exists() {
        files::read_text(path)?
    } else {
        String::new()
    };
    let keys: Vec<String> = bibtex::parse(additions)
        .into_iter()
        .map(|entry| entry.key)
        .collect();
    if keys.is_empty() {
        return Err("Es wurden keine gültigen BibTeX-Einträge gefunden.".into());
    }
    let (merged, added, skipped) = bibtex::merge(&existing, additions);
    if !added.is_empty() {
        files::write_text_atomic(path, &merged)?;
    }
    Ok(BibMerge {
        added,
        skipped,
        keys,
    })
}

#[tauri::command]
async fn add_bib_entries(
    project_root: String,
    file: String,
    bibtex: String,
) -> Result<BibMerge, String> {
    blocking(move || merge_into_bib(&bib_path(&project_root, &file)?, &bibtex)).await
}

/// Literatur per DOI bzw. ISBN nachschlagen (Internet). Liefert einen Vorschlag mit einem
/// Schlüssel, den die Literaturdatei noch nicht hat; hinzugefügt wird über `add_bib_entries`.
#[tauri::command]
async fn lookup_reference(
    input: String,
    project_root: Option<String>,
    file: String,
) -> Result<references::FoundReference, String> {
    blocking(move || {
        let existing: Vec<String> = project_root
            .as_deref()
            .filter(|root| !root.is_empty())
            .and_then(|root| bib_path(root, &file).ok())
            .filter(|path| path.exists())
            .and_then(|path| files::read_text(&path).ok())
            .map(|text| {
                bibtex::parse(&text)
                    .into_iter()
                    .map(|entry| entry.key)
                    .collect()
            })
            .unwrap_or_default();
        references::lookup(&input, &existing)
    })
    .await
}

#[tauri::command]
async fn zotero_status() -> Result<zotero::ZoteroStatus, String> {
    blocking(|| Ok(zotero::status())).await
}

#[tauri::command]
async fn zotero_search(query: String) -> Result<Vec<zotero::ZoteroItem>, String> {
    blocking(move || zotero::search(&query)).await
}

#[tauri::command]
async fn zotero_import(
    ids: Vec<String>,
    source: String,
    project_root: String,
    file: String,
) -> Result<BibMerge, String> {
    blocking(move || {
        let path = bib_path(&project_root, &file)?;
        let text = zotero::bibtex(&ids, &source)?;
        merge_into_bib(&path, &text)
    })
    .await
}

// ---------------------------------------------------------------- Add-ons und Vorlagen

#[tauri::command]
async fn addons_list(app: AppHandle) -> Result<Vec<InstalledAddon>, String> {
    let dirs = addon_dirs(&app)?;
    blocking(move || Ok(dirs.list())).await
}

#[tauri::command]
async fn addons_install(
    app: AppHandle,
    path: String,
) -> Result<core::addon::AddonManifest, String> {
    let dirs = addon_dirs(&app)?;
    blocking(move || {
        // Ein Update beendet den alten Prozess vor dem Ersetzen (Hook in addons.rs); danach wieder
        // angleichen – auch wenn die Installation scheiterte.
        let result = dirs.install(Path::new(&path));
        let id = result.as_ref().ok().map(|manifest| manifest.id.clone());
        addon_runtime::app::after_install(&dirs, id.as_deref());
        result
    })
    .await
}

/// Add-on-Datei, ZIP oder Ordner prüfen, ohne zu installieren (Sicherheitsabfrage).
#[tauri::command]
async fn addons_inspect(app: AppHandle, path: String) -> Result<addons::AddonPreview, String> {
    let dirs = addon_dirs(&app)?;
    blocking(move || dirs.inspect(Path::new(&path))).await
}

/// Ordner im Add-on-Ordner, die nicht geladen werden können (Hinweis für Ersteller).
#[tauri::command]
async fn addons_problems(app: AppHandle) -> Result<Vec<addons::AddonProblem>, String> {
    let dirs = addon_dirs(&app)?;
    blocking(move || Ok(dirs.problems())).await
}

/// Add-on-Ordner im Dateimanager öffnen (eigene Add-ons dort entwickeln oder hineinkopieren).
#[tauri::command]
async fn addons_open_folder(app: AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let dirs = addon_dirs(&app)?;
    app.opener()
        .open_path(dirs.user.display().to_string(), None::<&str>)
        .map_err(|error| format!("Add-on-Ordner konnte nicht geöffnet werden: {error}"))
}

#[tauri::command]
async fn addons_remove(app: AppHandle, id: String) -> Result<(), String> {
    let dirs = addon_dirs(&app)?;
    blocking(move || {
        let result = dirs.remove(&id);
        if result.is_err() {
            addon_runtime::app::sync(&dirs, &id);
        }
        result
    })
    .await
}

#[tauri::command]
async fn addons_set_enabled(app: AppHandle, id: String, enabled: bool) -> Result<(), String> {
    let dirs = addon_dirs(&app)?;
    blocking(move || {
        dirs.set_enabled(&id, enabled)?;
        // Code-Teil folgt dem Schalter (Prozess starten/beenden, AD-4).
        addon_runtime::app::sync(&dirs, &id);
        Ok(())
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewAddonFile {
    source: String,
    target: String,
}

#[tauri::command]
async fn addons_save(
    app: AppHandle,
    manifest: core::addon::AddonManifest,
    new_files: Vec<NewAddonFile>,
) -> Result<core::addon::AddonManifest, String> {
    let dirs = addon_dirs(&app)?;
    blocking(move || {
        let files: Vec<(PathBuf, String)> = new_files
            .into_iter()
            .map(|file| (PathBuf::from(file.source), file.target))
            .collect();
        dirs.save_custom(manifest, &files)
    })
    .await
}

/// Gewählte SVG-Datei prüfen und als Vorschau liefern (Add-on-Editor).
#[tauri::command]
async fn addons_icon_preview(path: String) -> Result<String, String> {
    blocking(move || addons::icon_data_url(Path::new(&path))).await
}

#[tauri::command]
async fn addons_export(app: AppHandle, id: String, path: String) -> Result<(), String> {
    let dirs = addon_dirs(&app)?;
    blocking(move || dirs.export_zip(&id, Path::new(&path))).await
}

#[tauri::command]
async fn templates_list(app: AppHandle) -> Result<Vec<templates::TemplateInfo>, String> {
    let dirs = addon_dirs(&app)?;
    blocking(move || {
        let mut list = templates::list();
        for addon in dirs.enabled() {
            for template in &addon.manifest.templates {
                list.push(templates::TemplateInfo {
                    id: template.id.clone(),
                    name: template.name.clone(),
                    description: format!("Vorlage aus dem Add-on „{}“", addon.manifest.name),
                    source: format!("addon:{}", addon.manifest.id),
                });
            }
        }
        Ok(list)
    })
    .await
}

// ---------------------------------------------------------------- Start

/// Temporärer Arbeitsordner für das Kompilieren der Präsentation eines Fensters.
fn slides_work_dir(label: &str) -> PathBuf {
    let safe: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    // benutzereigen (Review M2)
    tex_worker::private_dir_or_unique("visutex-folien").join(safe)
}

/// Ein Fenster wurde geschlossen: seine PDFs und Folien-Arbeitsdateien freigeben.
fn window_closed(app: &AppHandle, label: &str) {
    addon_runtime::host::window_closed(label);
    tex_worker::cancel_live(label);
    tex_worker::cancel_live(&format!("{label}#f5"));
    app.state::<AppState>().pdfs.remove_window(label);
    let dir = slides_work_dir(label);
    std::thread::spawn(move || {
        let _ = std::fs::remove_dir_all(dir);
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
/// Start ohne eingebettete Dateien (Entwicklung): Bundle und Add-ons aus `resources/`.
pub fn run() {
    run_with(embedded::EmbeddedAssets::default())
}

/// Start mit den in die EXE eingebetteten Dateien (siehe `main.rs`).
pub fn run_with(assets: embedded::EmbeddedAssets) {
    embedded::install(assets);
    // Per Doppelklick übergebene Dateien merken (die Oberfläche fragt sie nach dem Start ab)
    launch::remember(std::env::args_os());
    // Reste eines Updates bzw. einer Installation (`*.old`) aufräumen
    setup::cleanup_leftovers();
    // Fontconfig für die eingebaute TeX-Engine einrichten (vor allen weiteren Threads).
    fonts::configure_fontconfig();
    // Setz-Dienst (R3-6): das Dokument setzt ein Kindprozess dieser EXE (`--tex-dienst`)
    if let Ok(exe) = std::env::current_exe() {
        tex_worker::enable(exe);
        std::thread::spawn(tex_worker::clean_stale_dirs);
    }
    // Schriftliste im Hintergrund aufbauen (erste Kompilierung wird dadurch schneller).
    std::thread::spawn(|| {
        let _ = fonts::installed_families();
    });
    // Single-Instance (F41) als erstes Plugin: eine zweite Instanz reicht ihre Dateien an diese
    // weiter und beendet sich. Nicht bei `--uninstall`; nach einem Neustart erst, wenn die alte
    // Instanz beendet ist (`--neustart=<pid>`); in Debug-Builds nur mit `VISUTEX_EINZELINSTANZ=1`.
    let single_instance = match launch::single_instance_for_this_process() {
        launch::SingleInstance::Off => false,
        launch::SingleInstance::On => true,
        launch::SingleInstance::AfterExitOf(pid) => launch::wait_for_exit(pid),
    };
    let mut builder = tauri::Builder::default();
    if single_instance {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            fenster::handle_forwarded(app, argv, cwd)
        }));
    }
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .manage(fenster::Registry::default())
        .on_window_event(|window, event| {
            fenster::on_window_event(window, event);
            if let tauri::WindowEvent::Destroyed = event {
                window_closed(window.app_handle(), window.label());
            }
        })
        .setup(|app| {
            // nach einem Update: Versionsnummer unter „Apps“ nachziehen (im Hintergrund)
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                if let Ok(dir) = data_dir(&handle) {
                    setup::refresh_after_update(&dir);
                }
                updates::remove_leftovers(&cache_dir_root(&handle).join("update"));
            });
            // Add-ons mit Code: Supervisor der App; aktivierte starten ≈ 2 s nach dem ersten Fenster.
            // Nach einem Absturz liegengebliebene Zwischenordner der Add-on-Installation aufräumen
            if let Ok(dirs) = addon_dirs(app.handle()) {
                dirs.recover_leftovers();
            }
            addon_runtime::app::init(app.handle());
            addon_runtime::host::install(app.handle());
            addon_runtime::app::schedule_autostart(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            export_document,
            partial_file_text,
            import_latex,
            code_to_document,
            cursor_to_code,
            cursor_to_block,
            preamble_macros,
            command_signatures,
            parse_invocation,
            replace_args,
            patch_block_source,
            sketch_to_latex,
            slides_to_latex,
            beamer_probe,
            svg_to_tikz,
            slides_load,
            slides_save,
            slides_read_image,
            slides_handout,
            slides_compile,
            sketch_from_code,
            chart_to_latex,
            chart_from_code,
            chart_parse_table,
            bib_search,
            bib_report,
            export_web,
            serial_export,
            serial_cancel,
            spell_check,
            spell_suggest,
            spell_add_word,
            spell_add_dictionary,
            data_link_file,
            data_inspect,
            data_extract,
            data_links_status,
            data_refresh_from_original,
            history_list,
            history_snapshot,
            history_read,
            history_restore_files,
            history_location,
            project_copy,
            export_latex_zip,
            import_docx,
            export_docx,
            cancel_docx_export,
            history_rename,
            history_delete,
            compare_texts,
            sketch_catalog,
            setup_status,
            setup_install,
            setup_use_portable,
            setup_set_autostart,
            setup_uninstall,
            update_check,
            update_install,
            update_download_package,
            update_open_package,
            share_file,
            fenster::startup_files,
            fenster::window_report,
            fenster::open_documents,
            fenster::window_new,
            fenster::windows_list,
            fenster::window_focus,
            fenster::windows_side_by_side,
            analyze_document,
            check_resources,
            compile_document,
            live_compile,
            render_pdf_page,
            render_pdf_page_svg,
            review_document,
            synctex_to_source,
            synctex_to_pdf,
            pdf_notes_read,
            pdf_notes_locate,
            save_pdf,
            render_tikz,
            render_latex_previews,
            resolve_image,
            new_project,
            load_project,
            save_project,
            export_tex,
            file_stamp,
            read_text_file,
            allow_project_dir,
            import_image,
            import_image_data,
            read_bib,
            add_bib_entries,
            zotero_status,
            zotero_search,
            zotero_import,
            lookup_reference,
            addons_list,
            addons_install,
            addons_remove,
            addons_set_enabled,
            addons::addons_set_code_enabled,
            addons::addons_remove_with_data,
            addon_runtime::bridge::addon_respond,
            addon_runtime::bridge::addon_cancel,
            addon_runtime::bridge::addon_host_ready,
            addon_runtime::bridge::addon_dev_request,
            addon_runtime::app::addons_runtime_status,
            addon_runtime::app::addons_restart,
            addon_runtime::app::addons_log,
            addon_runtime::app::addons_stop,
            addon_runtime::host::addons_cancel_command,
            addon_runtime::host::addons_dynamic_commands,
            addons::addons_set_dev_mode,
            addons::addons_open_data_folder,
            addons::addons_open_log_folder,
            addon_runtime::host::addon_emit_event,
            addon_runtime::host::addons_set_app_prefs,
            addon_runtime::host::addon_window_view,
            addon_runtime::host::addon_ui_items,
            addon_runtime::host::addon_status_click,
            addon_runtime::host::addons_run_command,
            addon_runtime::host::addons_settings_get,
            addon_runtime::host::addons_settings_set,
            addons_save,
            addons_export,
            addons_icon_preview,
            addons_inspect,
            addons_problems,
            addons_open_folder,
            templates_list,
            set_tex_options,
            system_check,
        ])
        .build(tauri::generate_context!())
        .expect("VisuTeX konnte nicht gestartet werden")
        .run(|_app, event| {
            // App-Ende (letztes Fenster zu, `exit`, Update): Add-on-Prozesse geordnet beenden
            // (`shutdown`, ≈ 3 s, danach Prozessbaum). Job-Objekt/PDEATHSIG sind die zweite Sicherung.
            if let tauri::RunEvent::Exit = event {
                addon_runtime::app::shutdown_all();
            }
        });
}
