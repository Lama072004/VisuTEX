//! Vorkompilierte Präambel als TeX-Format (R3-3).
//!
//! Der feste Teil der Präambel (siehe `core::preamble_split`) wird einmal je „Stand“ zu einem
//! Format übersetzt; spätere Läufe laden es in ≈ 0,2 s statt die Pakete (fontspec, babel, tikz,
//! hyperref …) jedes Mal neu einzulesen (≈ 2–3,5 s). Die Hülle `resources/vtx-format.tex` umgeht
//! die Sperre „Format mit nativen Schriften“ (Schrift-Trick, Einzelheiten dort).
//!
//! **Nie ein falsches PDF:** Ein Format gilt erst als „geprüft“ (`verified`), nachdem derselbe
//! Stand einmal normal und einmal mit Format gesetzt wurde und alle Seiten gleich sind (R3-5,
//! `compile.rs`). Abweichung, Baufehler oder Ladefehler → Format gesperrt (`blocked`), danach
//! läuft alles wie bisher.
//!
//! Ablage: `<Formatordner>/vtx/vtx-<Schlüssel>.fmt` und `.json` (Zustand, Abhängigkeiten,
//! TFM-Schriften). Höchstens [`MAX_FORMATS`] Formate bzw. [`MAX_BYTES`]; die ältesten werden
//! zuerst gelöscht, Schreiben ist atomar, gelöscht werden nur eigene `vtx-*`-Dateien.
//!
//! Der Schlüssel enthält alles, was das Format beeinflusst: festen Präambeltext, Bundle-Digest,
//! Tectonic-Formatversion, App-Version, Hülle, Suchpfade und die Namen/Größen/Zeiten lokaler
//! Stil-/Klassendateien. Dazu kommt der Inhalt aller beim Bau gelesenen **lokalen** Dateien
//! (aus dem TeX-Protokoll), der bei jeder Benutzung neu geprüft wird.

use crate::texbundle::{open_bundle, BundleConfig, FontTracker, OverlayBundle};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tectonic_bridge_core::{SecuritySettings, SecurityStance};
use tectonic_errors::Error as TexError;
use tectonic_status_base::{MessageKind, StatusBackend};

/// Hülle (TeX), in die der feste Präambelteil eingesetzt wird.
pub const FORMAT_HULL: &str = include_str!("../resources/vtx-format.tex");
static HULL_OVERRIDE: Mutex<Option<String>> = Mutex::new(None);

/// Nur für Tests: verfälschte Hülle einsetzen (prüft, dass die Gleichheitsprüfung sie sperrt).
pub fn set_hull_override(hull: Option<String>) {
    *HULL_OVERRIDE.lock().unwrap_or_else(|p| p.into_inner()) = hull;
}

fn hull() -> String {
    HULL_OVERRIDE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
        .unwrap_or_else(|| FORMAT_HULL.to_string())
}

/// Bei Änderungen am Verfahren erhöhen (verwirft alle Formate).
/// 2: Ersatzschrift = dieselbe Familie/Serie/Form in T1 (vorher immer ec-lmr12).
/// 3: Mathematik-Schriften werden im Lauf neu bestimmt (`\glb@currsize` geleert).
pub const HULL_VERSION: u32 = 3;
pub const MAX_FORMATS: usize = 3;
pub const MAX_BYTES: u64 = 150 * 1024 * 1024;
const MAX_HASHED_FILE: u64 = 16 * 1024 * 1024;
/// Dateiendungen lokaler Stildateien, deren Namen/Größen/Zeiten im Schlüssel stehen.
const STYLE_EXTENSIONS: &[&str] = &["sty", "cls", "def", "cfg", "clo", "fd"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Dep {
    pub path: String,
    pub hash: String,
}

/// Zustand eines Formats (Datei `vtx-<Schlüssel>.json`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FormatMeta {
    pub key: String,
    /// `unverified` | `verified` | `blocked`
    pub state: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub deps: Vec<Dep>,
    #[serde(default)]
    pub tfms: Vec<String>,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub built_at: u64,
    #[serde(default)]
    pub build_secs: f32,
    /// Fehlgeschlagene Prüfversuche (nach 3 gesperrt)
    #[serde(default)]
    pub attempts: u32,
}

/// Ein benutzbares Format.
#[derive(Debug, Clone)]
pub struct ReadyFormat {
    /// Name, unter dem die Engine das Format anfragt
    pub engine_name: String,
    pub path: PathBuf,
    pub tfms: BTreeSet<String>,
    pub meta: FormatMeta,
}

#[derive(Debug, Clone)]
pub enum Lookup {
    Missing,
    /// Gebaut, aber noch nicht gegen den Normal-Lauf geprüft.
    Unverified(ReadyFormat),
    Verified(ReadyFormat),
    Blocked(String),
}

pub fn format_dir(format_cache: &Path) -> PathBuf {
    format_cache.join("vtx")
}

pub fn engine_name(key: &str) -> String {
    format!("vtx-{key}.fmt")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

// ---------------------------------------------------------------- Bundle-Digest

static DIGESTS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// Digest des Bundles (Teil des Formatschlüssels); je Bundle-Datei einmal gelesen.
pub fn bundle_digest(config: &BundleConfig) -> Result<String, String> {
    let identity = match config.embedded_zip.as_deref().filter(|path| path.is_file()) {
        Some(path) => {
            let meta = std::fs::metadata(path).ok();
            format!(
                "{}|{}|{}|{}",
                path.display(),
                meta.as_ref().map_or(0, |meta| meta.len()),
                meta.as_ref()
                    .and_then(|meta| meta.modified().ok())
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |duration| duration.as_secs()),
                config.allow_online
            )
        }
        None => format!("online|{}", config.package_cache_dir().display()),
    };
    {
        let cache = DIGESTS.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(known) = cache.as_ref().and_then(|map| map.get(&identity)) {
            return Ok(known.clone());
        }
    }
    let (mut bundle, _) = open_bundle(config)?;
    let digest = bundle
        .get_digest()
        .map(|digest| digest.to_string())
        .map_err(|error| format!("Bundle-Digest nicht lesbar: {error:#}"))?;
    DIGESTS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(identity, digest.clone());
    Ok(digest)
}

// ---------------------------------------------------------------- Schlüssel

/// Namen, Größen und Zeiten lokaler Stil-/Klassendateien (oberste Ebene) – eine neue lokale
/// `tikz.sty` o. Ä. würde die Bundle-Datei überdecken.
fn local_signature(root: Option<&Path>, search_paths: &[PathBuf]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let dirs = root
        .into_iter()
        .chain(search_paths.iter().map(PathBuf::as_path));
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_style = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| STYLE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()));
            if !is_style {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |duration| duration.as_secs());
            parts.push(format!(
                "{}|{}|{}",
                path.file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default(),
                meta.len(),
                modified
            ));
        }
    }
    parts.sort();
    parts.join("\n")
}

/// Schlüssel eines Formats (32 Hexzeichen).
pub fn format_key(
    fixed: &str,
    digest: &str,
    root: Option<&Path>,
    search_paths: &[PathBuf],
) -> String {
    let mut hasher = Sha256::new();
    let mut part = |label: &str, text: &str| {
        hasher.update(label.as_bytes());
        hasher.update((text.len() as u64).to_le_bytes());
        hasher.update(text.as_bytes());
    };
    part("hull-version", &HULL_VERSION.to_string());
    part("hull", &hull());
    part("serial", &tectonic::FORMAT_SERIAL.to_string());
    part("app", env!("CARGO_PKG_VERSION"));
    part("digest", digest);
    part("fixed", fixed);
    for path in search_paths {
        part("search", &path.to_string_lossy());
    }
    part("local", &local_signature(root, search_paths));
    hex(&hasher.finalize()[..16])
}

// ---------------------------------------------------------------- Ablage

fn meta_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("vtx-{key}.json"))
}

fn fmt_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("vtx-{key}.fmt"))
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = path.with_file_name(format!("{name}.tmp{}", std::process::id()));
    std::fs::write(&temporary, data)
        .map_err(|error| format!("Format nicht geschrieben: {error}"))?;
    std::fs::rename(&temporary, path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!("Format nicht abgelegt: {error}")
    })
}

pub fn read_meta(dir: &Path, key: &str) -> Option<FormatMeta> {
    let text = std::fs::read_to_string(meta_path(dir, key)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_meta(dir: &Path, meta: &FormatMeta) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let text = serde_json::to_vec_pretty(meta).map_err(|error| error.to_string())?;
    write_atomic(&meta_path(dir, &meta.key), &text)
}

/// Zustand ändern (z. B. nach der Gleichheitsprüfung).
pub fn set_state(dir: &Path, key: &str, state: &str, reason: &str) {
    if let Some(mut meta) = read_meta(dir, key) {
        meta.state = state.to_string();
        meta.reason = reason.to_string();
        let _ = write_meta(dir, &meta);
    }
}

pub fn count_attempt(dir: &Path, key: &str) -> u32 {
    match read_meta(dir, key) {
        Some(mut meta) => {
            meta.attempts += 1;
            let attempts = meta.attempts;
            let _ = write_meta(dir, &meta);
            attempts
        }
        None => 0,
    }
}

pub fn remove_format(dir: &Path, key: &str) {
    let _ = std::fs::remove_file(fmt_path(dir, key));
    let _ = std::fs::remove_file(meta_path(dir, key));
}

fn file_hash(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    if meta.len() > MAX_HASHED_FILE {
        return Some(format!("gross:{}", meta.len()));
    }
    let data = std::fs::read(path).ok()?;
    Some(hex(&Sha256::digest(&data)))
}

fn deps_current(deps: &[Dep]) -> bool {
    deps.iter()
        .all(|dep| file_hash(Path::new(&dep.path)).as_deref() == Some(dep.hash.as_str()))
}

/// Format zum Schlüssel suchen. Veraltete Formate (geänderte lokale Datei, fehlende `.fmt`)
/// werden entfernt und gelten als nicht vorhanden.
pub fn lookup(dir: &Path, key: &str) -> Lookup {
    let Some(meta) = read_meta(dir, key) else {
        return Lookup::Missing;
    };
    if meta.state == "blocked" {
        return Lookup::Blocked(meta.reason);
    }
    let path = fmt_path(dir, key);
    let size_ok =
        std::fs::metadata(&path).is_ok_and(|file| file.len() == meta.size && meta.size > 0);
    if !size_ok || !deps_current(&meta.deps) {
        remove_format(dir, key);
        return Lookup::Missing;
    }
    let ready = ReadyFormat {
        engine_name: engine_name(key),
        path,
        tfms: meta.tfms.iter().cloned().collect(),
        meta: meta.clone(),
    };
    if meta.state == "verified" {
        Lookup::Verified(ready)
    } else {
        Lookup::Unverified(ready)
    }
}

/// Gesperrten Schlüssel merken, auch wenn gar kein Format entstanden ist.
pub fn block(dir: &Path, key: &str, reason: &str) {
    let meta = FormatMeta {
        key: key.to_string(),
        state: "blocked".into(),
        reason: reason.to_string(),
        built_at: now_secs(),
        ..FormatMeta::default()
    };
    let _ = write_meta(dir, &meta);
    let _ = std::fs::remove_file(fmt_path(dir, key));
    prune(dir);
}

/// Älteste Formate löschen, bis Anzahl und Größe stimmen; liegen gebliebene Zwischendateien
/// (> 1 Tag) entfernen. Nur eigene `vtx-*`-Dateien werden angefasst.
pub fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut formats: Vec<(std::time::SystemTime, String, u64)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("vtx-") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        if name.contains(".tmp") {
            let old = modified
                .elapsed()
                .is_ok_and(|age| age > std::time::Duration::from_secs(24 * 3600));
            if old {
                let _ = std::fs::remove_file(entry.path());
            }
            continue;
        }
        if let Some(key) = name
            .strip_prefix("vtx-")
            .and_then(|rest| rest.strip_suffix(".json"))
        {
            let fmt_size = std::fs::metadata(fmt_path(dir, key)).map_or(0, |file| file.len());
            formats.push((modified, key.to_string(), fmt_size));
        }
    }
    formats.sort(); // älteste zuerst
    let mut total: u64 = formats.iter().map(|(_, _, size)| *size).sum();
    while formats.len() > MAX_FORMATS || (total > MAX_BYTES && formats.len() > 1) {
        let (_, key, size) = formats.remove(0);
        remove_format(dir, &key);
        total = total.saturating_sub(size);
    }
}

// ---------------------------------------------------------------- Abhängigkeiten aus dem Protokoll

/// Dateinamen, die das TeX-Protokoll in Klammern nennt: `(datei.sty`.
fn logged_files(log: &str) -> BTreeSet<String> {
    // Zeilen mit genau 79 Zeichen sind umbrochen und gehören zur nächsten Zeile.
    let mut joined = String::with_capacity(log.len());
    for line in log.split('\n') {
        let line = line.trim_end_matches('\r');
        joined.push_str(line);
        if line.chars().count() != 79 {
            joined.push('\n');
        }
    }
    let mut names = BTreeSet::new();
    let mut rest = joined.as_str();
    while let Some(at) = rest.find('(') {
        rest = &rest[at + 1..];
        let end = rest
            .find(|c: char| c.is_whitespace() || c == ')' || c == '(' || c == '{')
            .unwrap_or(rest.len());
        let token = &rest[..end];
        if token.len() > 2 && token.len() < 400 && !token.contains(['\\', '<', '>', '=', ',']) {
            names.insert(token.to_string());
        }
    }
    names
}

/// Lokale (nicht aus dem Bundle stammende) Dateien, die der Bau gelesen hat, samt Prüfsumme.
fn local_dependencies(
    log: &str,
    fixed: &str,
    root: Option<&Path>,
    search_paths: &[PathBuf],
) -> Vec<Dep> {
    let mut candidates = logged_files(log);
    // Wörter des festen Teils, die wie lokale Dateien aussehen (Namen in \usepackage, \input …)
    for word in fixed.split(|c: char| !(c.is_ascii_alphanumeric() || "._-/".contains(c))) {
        if word.len() > 1 {
            for suffix in ["", ".sty", ".cls", ".tex", ".def", ".cfg", ".clo"] {
                candidates.insert(format!("{word}{suffix}"));
            }
        }
    }
    let mut dirs: Vec<&Path> = Vec::new();
    dirs.extend(root);
    dirs.extend(search_paths.iter().map(PathBuf::as_path));
    let mut deps: Vec<Dep> = Vec::new();
    for name in candidates {
        let name = name.trim_start_matches("./");
        let path = Path::new(name);
        let mut found: Vec<PathBuf> = Vec::new();
        if path.is_absolute() {
            found.push(path.to_path_buf());
        } else if !name.contains("..") {
            for dir in &dirs {
                found.push(dir.join(path));
            }
        }
        for candidate in found {
            if let Some(hash) = file_hash(&candidate) {
                let dep = Dep {
                    path: candidate.to_string_lossy().into_owned(),
                    hash,
                };
                if !deps.contains(&dep) {
                    deps.push(dep);
                }
                break;
            }
        }
    }
    deps.sort_by(|a, b| a.path.cmp(&b.path));
    deps
}

// ---------------------------------------------------------------- Bau

struct BuildStatus {
    messages: Vec<String>,
}

impl StatusBackend for BuildStatus {
    fn report(&mut self, kind: MessageKind, args: std::fmt::Arguments, error: Option<&TexError>) {
        let mut text = format!("{kind:?}: {args}");
        if let Some(error) = error {
            text.push_str(&format!(" ({error:#})"));
        }
        self.messages.push(text);
    }

    fn dump_error_logs(&mut self, output: &[u8]) {
        self.messages
            .push(String::from_utf8_lossy(output).into_owned());
    }
}

/// Quelltext, den die Engine zum Format-Bau liest.
pub fn format_source(fixed: &str) -> String {
    hull().replacen("@@FIXED@@", fixed, 1)
}

/// Letzte Zeilen des Protokolls für Fehlermeldungen.
fn log_tail(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    lines[lines.len().saturating_sub(12)..].join("\n")
}

/// Baut das Format zu `key` (hält die Engine-Sperre) und legt es ab (Zustand `unverified`).
/// Gibt die Bauzeit in Sekunden zurück.
pub fn build(
    key: &str,
    fixed: &str,
    config: &BundleConfig,
    root: Option<&Path>,
    search_paths: &[PathBuf],
) -> Result<f32, String> {
    let _guard = crate::compile::ENGINE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    crate::fonts::configure_fontconfig();
    let started = std::time::Instant::now();
    let (bundle, format_cache) = open_bundle(config)?;
    let dir = format_dir(&format_cache);
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("Formatordner nicht angelegt: {error}"))?;
    let tracker = FontTracker::default();
    let bundle: Box<dyn tectonic_bundles::Bundle> =
        Box::new(OverlayBundle::new(bundle, HashMap::new()).with_fonts(tracker.clone()));
    let source = format_source(fixed);
    let mut status = BuildStatus {
        messages: Vec::new(),
    };
    let mut builder = tectonic::driver::ProcessingSessionBuilder::new_with_security(
        SecuritySettings::new(SecurityStance::MaybeAllowInsecures),
    );
    builder
        .bundle(bundle)
        .primary_input_buffer(source.as_bytes())
        .tex_input_name(&format!("{}.tex", crate::compile::MAIN_NAME))
        .format_name("latex")
        .format_cache_path(format_cache)
        .keep_logs(true)
        .keep_intermediates(false)
        .synctex(false)
        .print_stdout(false)
        .output_format(tectonic::driver::OutputFormat::Format)
        .pass(tectonic::driver::PassSetting::Tex)
        .shell_escape_disabled()
        .do_not_write_output_files();
    if let Some(root) = root {
        builder.filesystem_root(root);
    }
    builder.unstables(tectonic::unstable_opts::UnstableOptions {
        extra_search_paths: search_paths.to_vec(),
        continue_on_errors: false,
        ..Default::default()
    });
    let mut session = builder
        .create(&mut status)
        .map_err(|error| format!("Formatbau nicht gestartet: {error:#}"))?;
    let result = session.run(&mut status);
    let files = session.into_file_data();
    let log = files
        .get(&format!("{}.log", crate::compile::MAIN_NAME))
        .map(|file| String::from_utf8_lossy(&file.data).into_owned())
        .unwrap_or_default();
    if let Err(error) = result {
        return Err(format!(
            "Formatbau fehlgeschlagen: {error:#}\n{}",
            log_tail(&log)
        ));
    }
    let data = files
        .get(&format!("{}.fmt", crate::compile::MAIN_NAME))
        .map(|file| file.data.clone())
        .filter(|data| !data.is_empty())
        .ok_or_else(|| format!("Der Formatbau lieferte keine Datei.\n{}", log_tail(&log)))?;
    let deps = local_dependencies(&log, fixed, root, search_paths);
    let tfms: Vec<String> = tracker
        .seen
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .cloned()
        .collect();
    write_atomic(&fmt_path(&dir, key), &data)?;
    let secs = started.elapsed().as_secs_f32();
    write_meta(
        &dir,
        &FormatMeta {
            key: key.to_string(),
            state: "unverified".into(),
            reason: String::new(),
            deps,
            tfms,
            size: data.len() as u64,
            built_at: now_secs(),
            build_secs: secs,
            attempts: 0,
        },
    )?;
    prune(&dir);
    Ok(secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_contains_fixed_part_once() {
        let source = format_source("\\usepackage{amsmath}\n");
        assert!(source.contains("\\usepackage{amsmath}\n"));
        assert!(!source.contains("@@FIXED@@"));
        assert!(source.trim_end().ends_with("\\dump"));
    }

    #[test]
    fn key_depends_on_every_input() {
        let dir = std::env::temp_dir().join(format!("visutex-fmt-key-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let base = format_key("a\n", "d1", Some(&dir), &[]);
        assert_eq!(base, format_key("a\n", "d1", Some(&dir), &[]));
        assert_ne!(base, format_key("b\n", "d1", Some(&dir), &[]));
        assert_ne!(base, format_key("a\n", "d2", Some(&dir), &[]));
        assert_ne!(
            base,
            format_key("a\n", "d1", Some(&dir), &[PathBuf::from("/x")])
        );
        // neue lokale Stildatei ändert den Schlüssel, eine .tex-Datei nicht
        std::fs::write(dir.join("kapitel.tex"), "x").unwrap();
        assert_eq!(base, format_key("a\n", "d1", Some(&dir), &[]));
        std::fs::write(dir.join("tikz.sty"), "x").unwrap();
        assert_ne!(base, format_key("a\n", "d1", Some(&dir), &[]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lookup_discards_stale_formats_and_prunes_old_ones() {
        let dir =
            std::env::temp_dir().join(format!("visutex-fmt-store-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let local = dir.join("lokal.sty");
        std::fs::write(&local, "eins").unwrap();
        let make = |key: &str, state: &str| {
            std::fs::write(fmt_path(&dir, key), b"FMT").unwrap();
            write_meta(
                &dir,
                &FormatMeta {
                    key: key.into(),
                    state: state.into(),
                    deps: vec![Dep {
                        path: local.to_string_lossy().into_owned(),
                        hash: file_hash(&local).unwrap(),
                    }],
                    tfms: vec!["cmr10".into()],
                    size: 3,
                    ..FormatMeta::default()
                },
            )
            .unwrap();
        };
        assert!(matches!(lookup(&dir, "k1"), Lookup::Missing));
        make("k1", "unverified");
        assert!(matches!(lookup(&dir, "k1"), Lookup::Unverified(_)));
        set_state(&dir, "k1", "verified", "");
        match lookup(&dir, "k1") {
            Lookup::Verified(ready) => assert!(ready.tfms.contains("cmr10")),
            other => panic!("{other:?}"),
        }
        // lokale Datei geändert → Format verworfen
        std::fs::write(&local, "zwei").unwrap();
        assert!(matches!(lookup(&dir, "k1"), Lookup::Missing));
        assert!(!fmt_path(&dir, "k1").exists());
        // Sperre bleibt bestehen
        block(&dir, "k2", "Seite 3 weicht ab");
        assert!(
            matches!(lookup(&dir, "k2"), Lookup::Blocked(reason) if reason.contains("Seite 3"))
        );
        // Aufräumen: höchstens MAX_FORMATS, fremde Dateien bleiben
        std::fs::write(dir.join("fremd.fmt"), b"x").unwrap();
        for index in 0..5 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            make(&format!("n{index}"), "unverified");
        }
        prune(&dir);
        let count = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
            .count();
        assert!(count <= MAX_FORMATS, "{count}");
        assert!(dir.join("fremd.fmt").exists());
        assert!(matches!(lookup(&dir, "n4"), Lookup::Unverified(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn logged_files_handle_wrapped_lines() {
        let line = format!("(/{}", "a".repeat(77));
        assert_eq!(line.chars().count(), 79);
        let log = format!("This is XeTeX\n(./kopf.sty\n{line}\nrest.sty)\n(article.cls");
        let files = logged_files(&log);
        assert!(files.contains("./kopf.sty"));
        assert!(files.contains("article.cls"));
        assert!(files.iter().any(|f| f.ends_with("rest.sty")));
    }
}
