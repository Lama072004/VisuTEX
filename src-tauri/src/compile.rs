//! Kompilieren mit der eingebauten Tectonic-Engine.
//!
//! - läuft immer in einem Hintergrund-Thread (`spawn_blocking` im Command),
//! - Tectonic-Engines sind global – eine Warteschlange (`ENGINE_LOCK`) serialisiert Läufe im
//!   App-Prozess; das Dokument selbst setzt nach Möglichkeit der **Setz-Dienst** (eigener Prozess,
//!   `tex_worker.rs`, R3-6): abbrechbar, ein Absturz der Engine trifft die App nicht,
//! - Projektordner als Dateisystemwurzel (Bilder, .bib, eigene .sty),
//! - zusätzliche Suchpfade für TeX-Dateien aktivierter Add-ons,
//! - BibTeX wird von Tectonic automatisch ausgeführt,
//! - Fehler werden mit Zeilennummer aus dem Log zurückgegeben.
//!
//! Aufbau: [`run_engine`] ist der eigentliche Engine-Lauf (bis „stabil“, im App-Prozess oder im
//! Setz-Dienst); `compile_inner` bereitet vor (prepare.rs, Hilfsdateien R3-1, Präambel-Format
//! R3-3, gekürzte Schriftzuordnung R3-4) und wertet aus (Meldungen, Speicher der Hilfsdateien).

use crate::tex_worker::{CancelToken, WorkerError};
use crate::texbundle::{open_bundle, BundleConfig, FontTracker, OverlayBundle};
use crate::texformat::{self, Lookup};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Mutex;
use tectonic_bridge_core::{SecuritySettings, SecurityStance};
use tectonic_errors::Error as TexError;
use tectonic_status_base::{MessageKind, StatusBackend};

pub(crate) static ENGINE_LOCK: Mutex<()> = Mutex::new(());

pub const MAIN_NAME: &str = "dokument";

#[derive(Clone)]
pub struct CompileRequest {
    pub latex: String,
    pub project_root: Option<PathBuf>,
    pub extra_search_paths: Vec<PathBuf>,
}

pub use crate::core::texlog::TexMessage;

pub struct CompileOutput {
    pub pdf: Vec<u8>,
    pub messages: Vec<TexMessage>,
    pub log: String,
    /// Inhalt der .aux-Datei (z. B. für die Seitenzuordnung der Vorschau).
    pub aux: String,
    /// TeX-Dateien, die fehlten (PDF trotzdem erzeugt) – z. B. zum Nachladen anbieten.
    pub missing_files: Vec<String>,
    /// SyncTeX-Zuordnung PDF ↔ Quelltext (Textform, entpackt)
    pub synctex: Option<String>,
}

/// Textform der SyncTeX-Datei (`.synctex.gz` wird entpackt).
fn synctex_text(files: &tectonic::io::memory::MemoryFileCollection) -> Option<String> {
    use std::io::Read;
    let data = files
        .get(&format!("{MAIN_NAME}.synctex.gz"))
        .or_else(|| files.get(&format!("{MAIN_NAME}.synctex")))?
        .data
        .clone();
    if data.starts_with(&[0x1f, 0x8b]) {
        let mut text = String::new();
        flate2::read::GzDecoder::new(data.as_slice())
            .read_to_string(&mut text)
            .ok()?;
        Some(text)
    } else {
        String::from_utf8(data).ok()
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompileFailure {
    pub message: String,
    pub messages: Vec<TexMessage>,
    pub log: String,
    /// TeX-Dateien, die weder im Bundle noch im Projekt gefunden wurden.
    pub missing_files: Vec<String>,
    /// Lauf wurde durch einen neueren ersetzt (Live-Setzen, R3-7) – keine Fehlermeldung zeigen.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cancelled: bool,
}

impl CompileFailure {
    pub fn simple(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            messages: Vec::new(),
            log: String::new(),
            missing_files: Vec::new(),
            cancelled: false,
        }
    }

    pub fn cancelled() -> Self {
        Self {
            cancelled: true,
            ..Self::simple("Der Lauf wurde durch einen neueren ersetzt.")
        }
    }
}

/// Fortschrittsmeldung der TeX-Engine für die Anzeige auf Deutsch (die Oberfläche übersetzt weiter,
/// `src/workspace/useCompile.ts`); `None` bei Meldungen, die nur ins Protokoll gehören.
fn progress_text(note: &str) -> Option<&str> {
    let lower = note.to_lowercase();
    if lower.starts_with("running tex") {
        Some("TeX läuft …")
    } else if lower.starts_with("rerunning tex") {
        Some("TeX läuft erneut (Verweise) …")
    } else if lower.starts_with("running bibtex") {
        Some("Literaturverzeichnis wird erstellt …")
    } else if lower.starts_with("running xdvipdfmx") {
        Some("PDF wird geschrieben …")
    } else if lower.starts_with("writing ") || lower.starts_with("skipped writing") {
        None
    } else {
        Some(note)
    }
}

/// Sammelt Tectonic-Meldungen und leitet Hinweise (z. B. Downloads) weiter.
struct Collector<'a> {
    messages: Vec<String>,
    progress: &'a mut dyn FnMut(&str),
    /// Anzahl gestarteter TeX-Läufe (Meldung „Running TeX“/„Rerunning TeX“)
    tex_runs: u32,
}

impl StatusBackend for Collector<'_> {
    fn report(&mut self, kind: MessageKind, args: std::fmt::Arguments, error: Option<&TexError>) {
        let mut text = args.to_string();
        if let Some(error) = error {
            text.push_str(&format!(" ({error:#})"));
        }
        if kind == MessageKind::Note {
            if text.to_lowercase().contains("running tex") {
                self.tex_runs += 1;
            }
            if let Some(progress) = progress_text(&text) {
                (self.progress)(progress);
            }
        }
        self.messages.push(format!("{kind:?}: {text}"));
    }

    fn dump_error_logs(&mut self, output: &[u8]) {
        self.messages
            .push(String::from_utf8_lossy(output).into_owned());
    }
}

pub use crate::core::texlog::parse_log;

/// Hinweis aus `prepare.rs` („Zeile N: Text“) → (Zeile, Text).
fn split_note(note: &str) -> (Option<u32>, String) {
    if let Some(rest) = note.strip_prefix("Zeile ") {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let (Ok(line), Some(text)) = (
            digits.parse::<u32>(),
            rest[digits.len()..].strip_prefix(": "),
        ) {
            return (Some(line), text.to_string());
        }
    }
    (None, note.to_string())
}

/// Dateinamen aus „File `x.sty' not found“ bzw. „I can't find file `x'“.
pub fn missing_files(log: &str) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for marker in ["File `", "I can't find file `", "can't find file `"] {
        let mut rest = log;
        while let Some(index) = rest.find(marker) {
            let after = &rest[index + marker.len()..];
            let Some(end) = after.find('\'') else {
                break;
            };
            let name = after[..end].trim();
            let tail = &after[end..];
            let is_missing = marker != "File `" || tail.starts_with("' not found");
            // Makro-Parameter wie `#1.#2` aus LaTeX-Hilfetexten sind keine Dateien.
            let plausible = !name.contains(['#', '\\', '{', '}']);
            if is_missing
                && plausible
                && !name.is_empty()
                && name.len() < 200
                && !files.iter().any(|f| f == name)
            {
                files.push(name.to_string());
            }
            rest = &after[end..];
        }
    }
    files
}
// ---------------------------------------------------------------- Hilfsdateien (R3-1)

/// Dateiendungen, die ein Lauf erst liest und dann schreibt (Querverweise, Verzeichnisse, Literatur).
pub const AUX_EXTENSIONS: &[&str] = &[
    "aux", "toc", "lof", "lot", "lol", "bbl", "out", "nav", "snm", "vrb",
];
/// Höchstzahl TeX-Läufe im Ein-Lauf-Modus (danach gilt der Stand als „gut genug“, wie bei Tectonic).
const MAX_CACHED_PASSES: usize = 4;
const AUX_CACHE_ENTRIES: usize = 16;
const AUX_MAX_BYTES: usize = 8 * 1024 * 1024;

pub type AuxFiles = std::collections::HashMap<String, std::sync::Arc<Vec<u8>>>;
type AuxKey = (String, u64);

static AUX_CACHE: Mutex<Vec<(AuxKey, AuxFiles)>> = Mutex::new(Vec::new());

/// Ist `name` ein zulässiger Name einer Hilfsdatei (`dokument.aux`, keine Pfade)?
pub fn is_aux_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() < 200
        && !name.contains(['/', '\\', ':'])
        && !name.starts_with('.')
        && name.rsplit_once('.').is_some_and(|(stem, ext)| {
            !stem.is_empty() && AUX_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
        })
}

/// Schlüssel: Projektordner + Hash der Präambel (alles vor `\begin{document}`) und der Suchpfade.
fn aux_key(latex: &str, request: &CompileRequest) -> AuxKey {
    use std::hash::{Hash, Hasher};
    let preamble = latex
        .find("\\begin{document}")
        .map_or(latex, |at| &latex[..at]);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    preamble.hash(&mut hasher);
    request.extra_search_paths.hash(&mut hasher);
    let root = request
        .project_root
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    (root, hasher.finish())
}

fn aux_cache_get(key: &AuxKey) -> Option<AuxFiles> {
    let mut cache = AUX_CACHE.lock().unwrap_or_else(|p| p.into_inner());
    let index = cache.iter().position(|(k, _)| k == key)?;
    let entry = cache.remove(index);
    let files = entry.1.clone();
    cache.push(entry); // zuletzt benutzt = hinten
    Some(files)
}

fn aux_cache_remove(key: &AuxKey) {
    let mut cache = AUX_CACHE.lock().unwrap_or_else(|p| p.into_inner());
    cache.retain(|(k, _)| k != key);
}

fn aux_cache_put(key: AuxKey, files: AuxFiles) {
    let mut cache = AUX_CACHE.lock().unwrap_or_else(|p| p.into_inner());
    cache.retain(|(k, _)| k != &key);
    let size: usize = files.values().map(|data| data.len()).sum();
    if files.is_empty() || size > AUX_MAX_BYTES {
        return;
    }
    cache.push((key, files));
    while cache.len() > AUX_CACHE_ENTRIES {
        cache.remove(0);
    }
}

/// Dokumente (Hilfsdatei-Schlüssel), deren Schriften die gekürzte Zuordnung nicht abdeckt (z. B.
/// TFM-Schriften aus dem Projektordner) – sie bekommen gleich die volle (Review M4).
static FULL_MAP_KEYS: Mutex<Vec<AuxKey>> = Mutex::new(Vec::new());

fn needs_full_map(key: &AuxKey) -> bool {
    FULL_MAP_KEYS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .contains(key)
}

fn remember_full_map(key: &AuxKey) {
    let mut keys = FULL_MAP_KEYS.lock().unwrap_or_else(|p| p.into_inner());
    if !keys.contains(key) {
        keys.push(key.clone());
        while keys.len() > 64 {
            keys.remove(0);
        }
    }
}

/// Hilfsdateien aus den Ausgaben eines Laufs.
fn collect_aux(files: &tectonic::io::memory::MemoryFileCollection) -> AuxFiles {
    files
        .iter()
        .filter(|(name, _)| is_aux_name(name))
        .map(|(name, info)| (name.clone(), std::sync::Arc::new(info.data.clone())))
        .collect()
}

/// Stabil: jede geschriebene Hilfsdatei gleicht der gelesenen (Prüfsummenvergleich wie `is_rerun_needed`).
fn aux_unchanged(old: &AuxFiles, fresh: &AuxFiles) -> bool {
    fresh
        .iter()
        .all(|(name, data)| old.get(name).is_some_and(|previous| previous == data))
}

/// Ob und wie das vorkompilierte Präambel-Format (R3-3) benutzt wird.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FormatMode {
    /// kein Format (Blockvorschauen, Prüf-Referenzlauf)
    Off,
    /// geprüftes Format benutzen; sonst normal setzen und ein Format im Hintergrund vorbereiten
    Auto,
    /// ungeprüftes oder geprüftes Format benutzen (Gleichheitsprüfung)
    Forced,
}

/// Wo die Engine läuft.
#[derive(Clone, Copy)]
enum Exec<'a> {
    /// im App-Prozess (hinter `ENGINE_LOCK`)
    InProcess,
    /// im Setz-Dienst, falls eingeschaltet; sonst im App-Prozess
    Worker(Option<&'a CancelToken>),
}

/// Kompilieren ohne Präambel-Format (Vorschauen, Serienbriefe, Handzettel; Hilfsdateien des
/// letzten Laufs werden weiterverwendet). In der App läuft die Engine im Setz-Dienst.
pub fn compile(
    request: CompileRequest,
    bundle_config: &BundleConfig,
    progress: &mut dyn FnMut(&str),
) -> Result<CompileOutput, CompileFailure> {
    compile_inner(
        request,
        bundle_config,
        progress,
        FormatMode::Off,
        // in der App im eigenen Prozess (Setz-Dienst): die TeX-Engine behält Zustand zwischen
        // Läufen, ein Absturz träfe sonst die ganze App. In Tests und Werkzeugen ist der
        // Dienst nicht eingerichtet, dann läuft es wie bisher im eigenen Prozess.
        Exec::Worker(None),
    )
    .map(|(output, _)| output)
}

/// Kompilieren eines Dokuments im App-Prozess: wie [`compile`], aber mit geprüftem
/// Präambel-Format, sobald es eines gibt (R3-3/R3-5). Das Ergebnis ist in jedem Fall dasselbe PDF.
pub fn compile_doc(
    request: CompileRequest,
    bundle_config: &BundleConfig,
    progress: &mut dyn FnMut(&str),
) -> Result<CompileOutput, CompileFailure> {
    compile_inner(
        request,
        bundle_config,
        progress,
        FormatMode::Auto,
        Exec::InProcess,
    )
    .map(|(output, _)| output)
}

/// Präambel-Format (R3-3) in der App benutzen? **Aus** (Entscheidung 2026-11-23, Plan 5.1): Die
/// Gleichheitsprüfung gilt nur für den geprüften Dokumentstand; beim VisuTeX-Export wich eine Seite
/// ab (Format gesperrt), und ein später geänderter Dokumentkörper könnte trotz geprüftem Format
/// abweichen. Einschalten nur für Versuche: `VISUTEX_PRAEAMBEL_FORMAT=1` bzw. [`set_format_enabled`].
static FORMAT_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_format_enabled(enabled: bool) {
    FORMAT_ENABLED.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn format_enabled() -> bool {
    FORMAT_ENABLED.load(std::sync::atomic::Ordering::Relaxed)
        || std::env::var_os("VISUTEX_PRAEAMBEL_FORMAT").is_some_and(|value| value == "1")
}

/// Kompilieren des Dokuments für die App (F5, Live-Setzen): Hilfsdateien des letzten Laufs (R3-1),
/// gekürzte Schriftzuordnung (R3-4), im Setz-Dienst (R3-6), sofern eingeschaltet. `cancel` bricht
/// den Lauf ab (Prozess wird beendet, Ergebnis [`CompileFailure::cancelled`]); ohne Setz-Dienst
/// wird nur das Ergebnis verworfen. Präambel-Format nur mit [`set_format_enabled`].
pub fn compile_document(
    request: CompileRequest,
    bundle_config: &BundleConfig,
    progress: &mut dyn FnMut(&str),
    cancel: Option<&CancelToken>,
) -> Result<CompileOutput, CompileFailure> {
    let mode = if format_enabled() {
        FormatMode::Auto
    } else {
        FormatMode::Off
    };
    let result = compile_inner(request, bundle_config, progress, mode, Exec::Worker(cancel))
        .map(|(output, _)| output);
    if cancel.is_some_and(CancelToken::is_cancelled) {
        return Err(CompileFailure::cancelled());
    }
    result
}

static FULL_MAP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Nur für Tests/Messungen: immer die volle `pdftex.map` ausliefern (R3-4 aus).
pub fn set_full_map(full: bool) {
    FULL_MAP.store(full, std::sync::atomic::Ordering::Relaxed);
}

/// Erkennt Meldungen von xdvipdfmx, die auf eine zu stark gekürzte Schriftzuordnung hindeuten.
fn map_problem(messages: &[String]) -> bool {
    messages.iter().any(|text| {
        let lower = text.to_lowercase();
        (lower.contains("warning") || lower.contains("error"))
            && (lower.contains("pdftex.map")
                || lower.contains("fontmap")
                || lower.contains("font map")
                || lower.contains("could not locate a font")
                || lower.contains("could not locate a virtual")
                || lower.contains("no fontmap")
                || lower.contains("cannot find font"))
    })
}

/// Nur für Tests/Messungen: wie [`compile_doc`], erzwingt aber ein vorhandenes (auch ungeprüftes)
/// Format; der zweite Rückgabewert sagt, ob es benutzt wurde.
pub fn compile_forced_format(
    request: CompileRequest,
    bundle_config: &BundleConfig,
    progress: &mut dyn FnMut(&str),
) -> Result<(CompileOutput, bool), CompileFailure> {
    compile_inner(
        request,
        bundle_config,
        progress,
        FormatMode::Forced,
        Exec::InProcess,
    )
}

// ---------------------------------------------------------------- Engine-Lauf (App-Prozess oder Setz-Dienst)

/// Vorkompiliertes Präambel-Format für einen Lauf.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FormatUse {
    /// Name, unter dem die Engine das Format anfragt
    pub engine_name: String,
    pub path: PathBuf,
    /// TFM-Schriften aus dem Format (für die gekürzte Schriftzuordnung)
    pub tfms: BTreeSet<String>,
    /// Dokument ohne den festen Präambelteil (Leerzeilen halten die Zeilennummern)
    pub latex: String,
}

/// Auftrag an die Engine: ein Dokument bis „stabil“ setzen.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EngineJob {
    /// vorbereitetes Dokument (prepare.rs)
    pub latex: String,
    pub project_root: Option<PathBuf>,
    pub search_paths: Vec<PathBuf>,
    pub format: Option<FormatUse>,
    /// gekürzte `pdftex.map` (R3-4)
    pub reduce_map: bool,
    /// Hilfsdateien des letzten Laufs (Setz-Dienst: als Dateien übertragen)
    #[serde(skip)]
    pub seed: Option<AuxFiles>,
}

/// Ergebnis eines Engine-Laufs (Setz-Dienst: Großes als Dateien, Rest als JSON).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EngineRun {
    /// Engine konnte nicht gestartet werden (Bundle, Sitzung)
    pub setup_error: Option<String>,
    /// Tectonic meldete einen Fehler
    pub error: Option<String>,
    #[serde(skip)]
    pub pdf: Option<Vec<u8>>,
    pub log: String,
    #[serde(skip)]
    pub synctex: Option<String>,
    pub blg: Option<String>,
    /// Inhalt von `dokument.aux`
    pub aux_text: String,
    #[serde(skip)]
    pub fresh_aux: AuxFiles,
    /// Meldungen von Tectonic (für Fehlermeldungen)
    pub details: Vec<String>,
    pub used_format: bool,
    pub tex_passes: u32,
    /// Die gekürzte Schriftzuordnung reichte nicht, es wurde mit voller gesetzt (R3-4)
    #[serde(default)]
    pub map_fallback: bool,
}

/// Setzt ein Dokument mit der Engine dieses Prozesses (Aufrufer hält `ENGINE_LOCK` bzw. ist der
/// Setz-Dienst). Mit alten Hilfsdateien genügt meist ein TeX-Lauf; die Stabilität wird selbst
/// geprüft, sonst Folgelauf. Format nicht ladbar → ohne Format; gekürzte Schriftzuordnung zu knapp
/// → volle Zuordnung; Fehler mit altem Stand → einmal ohne Hilfsdateien.
pub fn run_engine(
    job: EngineJob,
    bundle_config: &BundleConfig,
    progress: &mut dyn FnMut(&str),
) -> EngineRun {
    crate::fonts::configure_fontconfig();
    let mut collector = Collector {
        messages: Vec::new(),
        progress,
        tex_runs: 0,
    };
    let mut seed = job.seed.clone();
    let mut format = job.format.clone();
    let mut reduce_map = job.reduce_map;
    let mut pass = 0usize;
    loop {
        pass += 1;
        collector.messages.clear();
        (collector.progress)("TeX-Bundle wird geöffnet …");
        let (bundle, format_cache) = match open_bundle(bundle_config) {
            Ok(opened) => opened,
            Err(message) => {
                return EngineRun {
                    setup_error: Some(message),
                    ..EngineRun::default()
                }
            }
        };
        let tracker = FontTracker {
            seen: Default::default(),
            extra: format
                .as_ref()
                .map(|found| found.tfms.clone())
                .unwrap_or_default(),
            reduce_map,
        };
        let mut overlay =
            OverlayBundle::new(bundle, seed.clone().unwrap_or_default()).with_fonts(tracker);
        if let Some(found) = &format {
            overlay = overlay.with_format(&found.engine_name, found.path.clone());
        }
        let bundle: Box<dyn tectonic_bundles::Bundle> = Box::new(overlay);
        let source = format.as_ref().map_or(&job.latex, |found| &found.latex);
        // Zusätzliche Suchpfade sind ein „unsicheres“ Tectonic-Feature – Add-ons sind
        // deklarativ und Shell-Escape bleibt deaktiviert.
        let mut builder = tectonic::driver::ProcessingSessionBuilder::new_with_security(
            SecuritySettings::new(SecurityStance::MaybeAllowInsecures),
        );
        builder
            .bundle(bundle)
            .primary_input_buffer(source.as_bytes())
            .tex_input_name(&format!("{MAIN_NAME}.tex"))
            .format_name(
                format
                    .as_ref()
                    .map_or("latex", |found| found.engine_name.as_str()),
            )
            .format_cache_path(format_cache)
            .keep_logs(true)
            .keep_intermediates(false)
            // Doppelklick in der PDF-Vorschau ↔ Stelle im Editor
            .synctex(true)
            .print_stdout(false)
            .output_format(tectonic::driver::OutputFormat::Pdf)
            .shell_escape_disabled()
            .do_not_write_output_files();
        if seed.is_some() {
            // Genau ein TeX-Lauf (+ BibTeX); Stabilität prüfen wir unten selbst.
            builder.reruns(0);
        }
        if let Some(root) = &job.project_root {
            builder.filesystem_root(root);
        }
        // Wie TeXstudio/Overleaf (nonstopmode): Fehler im Dokument stoppen nicht, das PDF
        // entsteht trotzdem und die Fehler werden mit Zeilennummer gemeldet. Fehlende
        // Dateien bleiben fatal (→ Dialog zum Nachladen).
        builder.unstables(tectonic::unstable_opts::UnstableOptions {
            extra_search_paths: job.search_paths.clone(),
            continue_on_errors: true,
            ..Default::default()
        });

        (collector.progress)("Kompiliere …");
        let mut session = match builder.create(&mut collector) {
            Ok(session) => session,
            Err(error) => {
                return EngineRun {
                    setup_error: Some(format!("Tectonic konnte nicht gestartet werden: {error:#}")),
                    details: collector.messages.clone(),
                    ..EngineRun::default()
                }
            }
        };
        let result = session.run(&mut collector);
        let files = session.into_file_data();
        if format.is_some() && result.is_err() {
            // Format nicht ladbar o. Ä.: einmal wie bisher ohne Format setzen (gleiche Meldungen
            // wie früher, nie ein anderes PDF)
            format = None;
            pass -= 1;
            continue;
        }
        let pdf_stage_failed = result
            .as_ref()
            .err()
            .is_some_and(|error| format!("{error:#}").to_lowercase().contains("xdvipdfmx"))
            || collector
                .messages
                .iter()
                .any(|text| text.starts_with("Error") && text.to_lowercase().contains("xdvipdfmx"));
        if reduce_map && (map_problem(&collector.messages) || pdf_stage_failed) {
            // gekürzte Schriftzuordnung hat eine Schrift verloren (Warnung oder Abbruch von
            // xdvipdfmx) → derselbe Lauf mit voller Zuordnung
            reduce_map = false;
            pass -= 1;
            continue;
        }
        let log = files
            .get(&format!("{MAIN_NAME}.log"))
            .map(|file| String::from_utf8_lossy(&file.data).into_owned())
            .unwrap_or_default();
        let fresh = collect_aux(&files);
        if let Some(old) = &seed {
            let has_error = result.is_err()
                || parse_log(&log)
                    .iter()
                    .any(|message| message.severity == "error");
            if has_error {
                // Veralteter Stand kann Folgefehler verursachen → einmal wie bisher ohne Hilfsdateien.
                seed = None;
                continue;
            }
            if pass < MAX_CACHED_PASSES && !aux_unchanged(old, &fresh) {
                seed = Some(fresh);
                continue;
            }
        }
        return EngineRun {
            setup_error: None,
            error: result.err().map(|error| format!("{error:#}")),
            pdf: files
                .get(&format!("{MAIN_NAME}.pdf"))
                .map(|file| file.data.clone()),
            synctex: synctex_text(&files),
            blg: files
                .get(&format!("{MAIN_NAME}.blg"))
                .map(|file| String::from_utf8_lossy(&file.data).into_owned()),
            aux_text: files
                .get(&format!("{MAIN_NAME}.aux"))
                .map(|file| String::from_utf8_lossy(&file.data).into_owned())
                .unwrap_or_default(),
            fresh_aux: fresh,
            log,
            details: collector.messages.clone(),
            used_format: format.is_some(),
            tex_passes: collector.tex_runs,
            map_fallback: job.reduce_map && !reduce_map,
        };
    }
}

/// Lauf ausführen: im Setz-Dienst (falls gewünscht und verfügbar), sonst im App-Prozess.
fn execute(
    job: EngineJob,
    bundle_config: &BundleConfig,
    progress: &mut dyn FnMut(&str),
    exec: Exec<'_>,
) -> Result<EngineRun, CompileFailure> {
    if let Exec::Worker(cancel) = exec {
        if crate::tex_worker::enabled() {
            match crate::tex_worker::run_compile(&job, bundle_config, progress, cancel) {
                Ok(run) => return Ok(run),
                Err(WorkerError::Cancelled) => return Err(CompileFailure::cancelled()),
                Err(WorkerError::Failed(message)) => return Err(CompileFailure::simple(message)),
                // Dienst nicht startbar → für diese Sitzung abschalten, im App-Prozess weiter
                Err(WorkerError::Unavailable(reason)) => crate::tex_worker::disable(&reason),
                // nur dieser Lauf im App-Prozess
                Err(WorkerError::Skip(_)) => {}
            }
        }
    }
    let _guard = ENGINE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Ok(run_engine(job, bundle_config, progress))
}

fn compile_inner(
    request: CompileRequest,
    bundle_config: &BundleConfig,
    progress: &mut dyn FnMut(&str),
    mode: FormatMode,
    exec: Exec<'_>,
) -> Result<(CompileOutput, bool), CompileFailure> {
    // Anpassungen für die eingebaute Engine (biblatex/Biber, pdfx, fehlende Bilder) –
    // Zeilennummern bleiben gleich.
    let prepared =
        crate::prepare::prepare_for_engine(&request.latex, request.project_root.as_deref());
    // Hilfsdateien des letzten Laufs (R3-1): Mit altem Stand genügt meist ein TeX-Lauf.
    let key = aux_key(&prepared.latex, &request);
    let seed = aux_cache_get(&key);
    // Eigene Dateien von VisuTeX (z. B. deutscher IEEE-Stil) über einen Suchpfad bereitstellen
    let mut search_paths = request.extra_search_paths.clone();
    if !crate::core::support::files_for(&prepared.latex).is_empty() {
        // benutzereigen (Review M2): Unix 0700, Eigentümer geprüft
        let dir = crate::tex_worker::private_dir_or_unique("visutex-tex");
        crate::core::support::write_files(&prepared.latex, &dir, true)
            .map_err(CompileFailure::simple)?;
        search_paths.push(dir);
    }

    // Präambel-Format (R3-3): fester Teil → Format, Rest + Dokument → Engine
    let split = if mode == FormatMode::Off {
        None
    } else {
        crate::core::preamble_split::split_preamble(&prepared.latex)
    };
    let mut plan: Option<(String, PathBuf)> = None; // (Schlüssel, Ordner)
    let mut format: Option<FormatUse> = None;
    let mut missing_format = false;
    if let Some(split) = &split {
        if let Ok(digest) = texformat::bundle_digest(bundle_config) {
            let dir = texformat::format_dir(&crate::texbundle::format_cache_dir(bundle_config));
            let format_key = texformat::format_key(
                &split.fixed,
                &digest,
                request.project_root.as_deref(),
                &search_paths,
            );
            let usable = match texformat::lookup(&dir, &format_key) {
                Lookup::Verified(found) => Some(found),
                Lookup::Unverified(found) if mode == FormatMode::Forced => Some(found),
                Lookup::Unverified(_) | Lookup::Missing => {
                    missing_format = true;
                    None
                }
                Lookup::Blocked(_) => None,
            };
            format = usable.map(|found| FormatUse {
                engine_name: found.engine_name,
                path: found.path,
                tfms: found.tfms,
                latex: split.stripped(),
            });
            plan = Some((format_key, dir));
        }
    }
    let seeded_at_start = seed.is_some();
    let job = EngineJob {
        latex: prepared.latex.clone(),
        project_root: request.project_root.clone(),
        search_paths: search_paths.clone(),
        format,
        reduce_map: !FULL_MAP.load(std::sync::atomic::Ordering::Relaxed) && !needs_full_map(&key),
        seed,
    };
    let run = execute(job, bundle_config, progress, exec)?;
    if run.map_fallback {
        // Review M4: nicht bei jedem Lauf erst gekürzt scheitern und dann voll wiederholen
        remember_full_map(&key);
    }
    if let Some(message) = run.setup_error {
        return Err(CompileFailure {
            log: run.details.join("\n"),
            ..CompileFailure::simple(message)
        });
    }
    let log = run.log;
    let failed = run.error.is_some()
        || parse_log(&log)
            .iter()
            .any(|message| message.severity == "error");
    if mode == FormatMode::Forced {
        // Prüflauf mit ungeprüftem Format: dessen Hilfsdateien nie für echte Läufe merken
    } else if failed {
        aux_cache_remove(&key);
    } else {
        aux_cache_put(key, run.fresh_aux);
    }
    let used_format = run.used_format;
    // Format im Hintergrund vorbereiten, sobald dieselbe Präambel zum zweiten Mal gesetzt wird
    if mode == FormatMode::Auto && !failed && missing_format && seeded_at_start {
        if let (Some((format_key, dir)), Some(split)) = (&plan, &split) {
            schedule_format(
                format_key.clone(),
                dir.clone(),
                split.fixed.clone(),
                CompileRequest {
                    extra_search_paths: search_paths.clone(),
                    ..request.clone()
                },
                bundle_config.clone(),
            );
        }
    }
    let mut messages = parse_log(&log);
    for note in &prepared.notes {
        let (line, detail) = split_note(note);
        messages.push(
            TexMessage::new(line, format!("Hinweis: {note}"), "warning")
                .with_kind("prepare-note", vec![detail]),
        );
    }
    if let Some(blg) = &run.blg {
        for line in blg.lines() {
            if line.starts_with("Warning--")
                || line.contains("I couldn't open")
                || line.contains("I found no")
            {
                messages.push(
                    TexMessage::new(None, format!("BibTeX: {line}"), "warning")
                        .with_kind("bibtex", vec![line.to_string()]),
                );
            }
        }
    }

    match run.error {
        None => match run.pdf {
            Some(pdf) => Ok((
                CompileOutput {
                    pdf,
                    messages,
                    missing_files: missing_files(&log),
                    log,
                    aux: run.aux_text,
                    synctex: run.synctex,
                },
                used_format,
            )),
            None => Err(CompileFailure {
                message: "Tectonic meldete keinen Fehler, erzeugte aber kein PDF.".into(),
                messages,
                missing_files: missing_files(&log),
                log,
                cancelled: false,
            }),
        },
        Some(error) => {
            let first = messages
                .iter()
                .find(|message| message.severity == "error")
                .map(|message| match (message.line, &message.file) {
                    (Some(line), None) => format!("Zeile {line}: {}", message.message),
                    (Some(line), Some(file)) => {
                        format!("{file}, Zeile {line}: {}", message.message)
                    }
                    _ => message.message.clone(),
                });
            let details = run.details.join("\n");
            let mut missing = missing_files(&log);
            for file in missing_files(&details) {
                if !missing.contains(&file) {
                    missing.push(file);
                }
            }
            Err(CompileFailure {
                message: first.unwrap_or_else(|| format!("Kompilierung fehlgeschlagen: {error}")),
                messages,
                missing_files: missing,
                log: if log.is_empty() { details } else { log },
                cancelled: false,
            })
        }
    }
}

// ---------------------------------------------------------------- Format vorbereiten und prüfen (R3-3/R3-5)

static FORMAT_JOBS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Läuft gerade eine Formatvorbereitung (Bau/Prüfung) im Hintergrund?
pub fn format_jobs_running() -> bool {
    !FORMAT_JOBS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .is_empty()
}

fn schedule_format(
    key: String,
    dir: PathBuf,
    fixed: String,
    request: CompileRequest,
    config: BundleConfig,
) {
    {
        let mut running = FORMAT_JOBS.lock().unwrap_or_else(|p| p.into_inner());
        if running.contains(&key) {
            return;
        }
        running.push(key.clone());
    }
    let spawned = std::thread::Builder::new()
        .name("visutex-format".into())
        .spawn({
            let key = key.clone();
            move || {
                format_job(&key, &dir, &fixed, request, &config);
                FORMAT_JOBS
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .retain(|running| running != &key);
            }
        });
    if spawned.is_err() {
        FORMAT_JOBS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|running| running != &key);
    }
}

/// Seiten zweier PDFs vergleichen: gleiche Fingerabdrücke (Inhaltsstrom, Schriften, Objekte),
/// sonst Pixelvergleich (Maßstab 1).
pub fn pdf_difference(a: Vec<u8>, b: Vec<u8>) -> Result<(), String> {
    let a = crate::pdf::load(a)?;
    let b = crate::pdf::load(b)?;
    if a.pages.len() != b.pages.len() {
        return Err(format!(
            "Seitenzahl verschieden ({} gegen {})",
            a.pages.len(),
            b.pages.len()
        ));
    }
    let (fa, fb) = (
        crate::pdf::page_fingerprints(&a),
        crate::pdf::page_fingerprints(&b),
    );
    for page in 0..a.pages.len() {
        if fa[page] == fb[page] {
            continue;
        }
        if crate::pdf::render_page_png(&a, page, 1.0)?
            != crate::pdf::render_page_png(&b, page, 1.0)?
        {
            return Err(format!("Seite {} weicht ab", page + 1));
        }
    }
    Ok(())
}

/// Format bauen (im Setz-Dienst, sonst im App-Prozess).
fn build_format(
    key: &str,
    fixed: &str,
    config: &BundleConfig,
    request: &CompileRequest,
) -> Result<f32, String> {
    if crate::tex_worker::enabled() {
        match crate::tex_worker::run_build(
            key,
            fixed,
            config,
            request.project_root.as_deref(),
            &request.extra_search_paths,
        ) {
            Ok(secs) => return Ok(secs),
            Err(WorkerError::Unavailable(reason)) => crate::tex_worker::disable(&reason),
            Err(WorkerError::Skip(_)) => {}
            Err(WorkerError::Failed(message)) => return Err(message),
            Err(WorkerError::Cancelled) => return Err("abgebrochen".into()),
        }
    }
    texformat::build(
        key,
        fixed,
        config,
        request.project_root.as_deref(),
        &request.extra_search_paths,
    )
}

/// Format bauen (falls nötig) und gegen den Normal-Lauf prüfen. Läuft im Hintergrund.
fn format_job(
    key: &str,
    dir: &std::path::Path,
    fixed: &str,
    request: CompileRequest,
    config: &BundleConfig,
) {
    if matches!(texformat::lookup(dir, key), Lookup::Missing) {
        if let Err(reason) = build_format(key, fixed, config, &request) {
            texformat::block(dir, key, &reason);
            return;
        }
    }
    if !matches!(texformat::lookup(dir, key), Lookup::Unverified(_)) {
        return;
    }
    let outcome = verify_format(&request, config);
    match outcome {
        Ok(()) => texformat::set_state(dir, key, "verified", ""),
        Err((reason, definite)) => {
            if definite || texformat::count_attempt(dir, key) >= 3 {
                texformat::set_state(dir, key, "blocked", &reason);
            }
        }
    }
}

/// Gleichheitsprüfung: derselbe Stand ohne und mit Format. `Err((Grund, endgültig))`.
fn verify_format(request: &CompileRequest, config: &BundleConfig) -> Result<(), (String, bool)> {
    let mut quiet = |_: &str| {};
    let exec = Exec::Worker(None);
    let plain = compile_inner(request.clone(), config, &mut quiet, FormatMode::Off, exec)
        .map_err(|failure| (format!("Referenzlauf: {}", failure.message), false))?;
    if plain
        .0
        .messages
        .iter()
        .any(|message| message.severity == "error")
    {
        return Err(("Referenzlauf mit Fehlern".into(), false));
    }
    let formatted = compile_inner(
        request.clone(),
        config,
        &mut quiet,
        FormatMode::Forced,
        exec,
    )
    .map_err(|failure| (format!("Lauf mit Format: {}", failure.message), false))?;
    if !formatted.1 {
        return Err(("Format wurde nicht geladen".into(), false));
    }
    if let Some(dir) = std::env::var_os("VISUTEX_FORMAT_DEBUG") {
        // Entwicklung: beide PDFs zum Vergleich ablegen
        let dir = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("normal.pdf"), &plain.0.pdf);
        let _ = std::fs::write(dir.join("format.pdf"), &formatted.0.pdf);
        let _ = std::fs::write(dir.join("normal.log"), &plain.0.log);
        let _ = std::fs::write(dir.join("format.log"), &formatted.0.log);
    }
    pdf_difference(plain.0.pdf, formatted.0.pdf).map_err(|reason| (reason, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_missing_files() {
        let log = "! LaTeX Error: File `siunitx.sty' not found.\nType X to quit\nFile `ok.sty' loaded\n! I can't find file `kapitel1'.\n\\def\\x{File `#1.#2' not found}\n";
        assert_eq!(
            missing_files(log),
            vec!["siunitx.sty".to_string(), "kapitel1".to_string()]
        );
    }

    #[test]
    fn aux_names_are_plain_file_names() {
        for good in [
            "dokument.aux",
            "dokument.toc",
            "kapitel1.aux",
            "dokument.BBL",
        ] {
            assert!(is_aux_name(good), "{good}");
        }
        for bad in [
            "../x.aux",
            "a/b.aux",
            "a\\b.aux",
            "C:x.aux",
            ".aux",
            "dokument.tex",
            "dokument",
            "",
        ] {
            assert!(!is_aux_name(bad), "{bad}");
        }
    }

    #[test]
    fn full_map_is_remembered_per_document() {
        let key: AuxKey = ("test-projekt-volle-karte".into(), 42);
        assert!(!needs_full_map(&key));
        remember_full_map(&key);
        remember_full_map(&key);
        assert!(needs_full_map(&key));
        assert!(!needs_full_map(&("test-projekt-volle-karte".into(), 43)));
    }

    #[test]
    fn map_problems_are_recognized() {
        assert!(map_problem(&[
            "Warning: xdvipdfmx: Could not locate a virtual/physical font named \"ptmr8r\".".into()
        ]));
        assert!(!map_problem(&["Note: Running xdvipdfmx ...".into()]));
    }
}
