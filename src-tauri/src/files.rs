//! Dateioperationen als eigene Rust-Commands (statt `@tauri-apps/plugin-fs`,
//! dessen Scope Speichern/Kopieren außerhalb des Dialogpfads blockierte).

use crate::core::export::EmbeddedAsset;
use crate::core::settings::is_safe_relative_path;
use base64::Engine;
use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileStamp {
    pub modified_ms: u64,
    pub size: u64,
}

pub fn stamp(path: &Path) -> Option<FileStamp> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified_ms = metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis() as u64;
    Some(FileStamp {
        modified_ms,
        size: metadata.len(),
    })
}

/// Größte Textdatei, die gelesen wird (LaTeX, BibTeX, CSV); größere sind kein Text für den Editor.
const MAX_TEXT_BYTES: u64 = 64 * 1024 * 1024;

pub fn read_text(path: &Path) -> Result<String, String> {
    let failed = |error: &dyn std::fmt::Display| {
        format!("„{}“ konnte nicht gelesen werden: {error}", path.display())
    };
    if let Ok(metadata) = std::fs::metadata(path) {
        if metadata.len() > MAX_TEXT_BYTES {
            return Err(failed(&format!(
                "Die Datei ist größer als {} MB.",
                MAX_TEXT_BYTES / (1024 * 1024)
            )));
        }
    }
    let bytes = std::fs::read(path).map_err(|error| failed(&error))?;
    // BOM UTF-8/UTF-16, gültiges UTF-8, sonst Windows-1252 (ältere LaTeX-Dateien).
    let (text, encoding) = crate::core::encoding::decode(&bytes);
    remember_encoding(path, encoding);
    // Windows-Zeilenenden (CRLF) im ganzen Programm als LF behandeln; beim Speichern stellt `write_text_atomic`
    // sie wieder her (sonst änderte jedes Speichern jede Zeile der Datei).
    let crlf = text.matches("\r\n").count();
    let only_lf = text.matches('\n').count() - crlf;
    let windows = crlf > 0 && crlf >= only_lf;
    remember_crlf(path, windows);
    Ok(if windows {
        text.replace("\r\n", "\n")
    } else {
        text
    })
}

/// Dateien mit überwiegend CRLF-Zeilenenden (Schlüssel wie bei der Kodierung).
static CRLF_FILES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn remember_crlf(path: &Path, crlf: bool) {
    let key = encoding_key(path);
    if let Ok(mut list) = CRLF_FILES.lock() {
        list.retain(|known| *known != key);
        if crlf {
            list.push(key);
            if list.len() > 256 {
                list.remove(0);
            }
        }
    }
}

fn remembered_crlf(path: &Path) -> bool {
    let key = encoding_key(path);
    CRLF_FILES
        .lock()
        .is_ok_and(|list| list.iter().any(|known| *known == key))
}

/// Schlüssel für den Kodierungs-Merker: kanonischer Pfad, `/` als Trenner, unter Windows ohne
/// Groß-/Kleinschreibung – damit andere Schreibweisen derselben Datei zusammenfallen.
fn encoding_key(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

/// Ursprüngliche Kodierung gelesener Dateien (nur Abweichungen von UTF-8), damit Speichern sie
/// beibehält (cp1252, UTF-16, UTF-8 mit BOM), solange jedes Zeichen darstellbar ist.
static ENCODINGS: std::sync::Mutex<Vec<(String, crate::core::encoding::Encoding)>> =
    std::sync::Mutex::new(Vec::new());
/// Dateien, die beim letzten Speichern auf UTF-8 wechseln mussten (für den Hinweis in der Oberfläche).
static ENCODING_NOTICES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn remember_encoding(path: &Path, encoding: crate::core::encoding::Encoding) {
    let key = encoding_key(path);
    if let Ok(mut list) = ENCODINGS.lock() {
        list.retain(|(known, _)| *known != key);
        if encoding != crate::core::encoding::Encoding::Utf8 {
            list.push((key, encoding));
            if list.len() > 256 {
                list.remove(0);
            }
        }
    }
}

fn remembered_encoding(path: &Path) -> Option<crate::core::encoding::Encoding> {
    let key = encoding_key(path);
    let list = ENCODINGS.lock().ok()?;
    list.iter()
        .find(|(known, _)| *known == key)
        .map(|(_, encoding)| *encoding)
}

/// Hat das letzte Speichern von `path` die ursprüngliche Kodierung verlassen müssen (Zeichen dort
/// nicht darstellbar → UTF-8)? Liefert es einmalig `true` (Hinweis „als UTF-8 gespeichert“).
pub fn take_encoding_notice(path: &Path) -> bool {
    let key = encoding_key(path);
    ENCODING_NOTICES.lock().is_ok_and(|mut list| {
        let before = list.len();
        list.retain(|known| *known != key);
        list.len() != before
    })
}

/// Schreibt atomar (temporäre Datei + Umbenennen), damit ein Absturz beim
/// Speichern keine halbe Datei hinterlässt. Die Zwischendatei hat einen eindeutigen Namen
/// (Prozess-Id + Zähler) und wird vor dem Umbenennen auf den Datenträger geschrieben (`sync_all`).
/// Textdateien werden in der beim Lesen erkannten Kodierung zurückgeschrieben; ist ein Zeichen
/// dort nicht darstellbar, wird UTF-8 gespeichert (`take_encoding_notice` meldet es).
pub fn write_text_atomic(path: &Path, content: &str) -> Result<(), String> {
    // ursprünglich CRLF: alle Zeilenenden so schreiben (auch neu hinzugekommene)
    let converted;
    let content = if remembered_crlf(path) {
        converted = content.replace("\r\n", "\n").replace('\n', "\r\n");
        converted.as_str()
    } else {
        content
    };
    if let Some(encoding) = remembered_encoding(path) {
        match crate::core::encoding::encode(content, encoding) {
            Some(bytes) => return write_bytes_atomic(path, &bytes),
            None => {
                remember_encoding(path, crate::core::encoding::Encoding::Utf8);
                if let Ok(mut notices) = ENCODING_NOTICES.lock() {
                    notices.push(encoding_key(path));
                }
            }
        }
    }
    write_bytes_atomic(path, content.as_bytes())
}

static TEMPORARY_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Eindeutiger Name für eine Zwischendatei neben `path`.
fn unique_temporary(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "datei".into());
    let counter = TEMPORARY_COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(
        ".{file_name}.{}-{counter}.visutex-tmp",
        std::process::id()
    ))
}

/// Räumt liegengebliebene eigene Zwischendateien (`.<Name>….visutex-tmp`, älter als 24 Stunden,
/// z. B. nach einem Absturz) in `dir` auf – höchstens einmal je Ordner und Programmstart.
fn cleanup_stale_temporaries(dir: &Path) {
    static DONE: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let Ok(mut done) = DONE.lock() else {
        return;
    };
    if done.iter().any(|known| known == dir) {
        return;
    }
    if done.len() > 512 {
        done.clear();
    }
    done.push(dir.to_path_buf());
    drop(done);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let limit = std::time::Duration::from_secs(24 * 3600);
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !(name.starts_with('.') && name.ends_with(".visutex-tmp")) {
            continue;
        }
        let old = entry
            .metadata()
            .ok()
            .filter(|metadata| metadata.is_file())
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > limit);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Schreibt `content` in `path` und zwingt es auf den Datenträger.
fn write_synced(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(content)?;
    file.sync_all()
}

/// Kopiert `from` nach `to` (überschreibend) und zwingt es auf den Datenträger. Die Quelle wird
/// zuerst geöffnet: fehlt sie, bleibt `to` unberührt.
fn copy_synced(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut source = std::fs::File::open(from)?;
    let mut target = std::fs::File::create(to)?;
    std::io::copy(&mut source, &mut target)?;
    target.sync_all()
}

/// Sichert unter Unix die Ordner-Änderung (Umbenennen) ab; anderswo ohne Wirkung.
fn sync_parent(path: &Path) {
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        if let Ok(directory) = std::fs::File::open(parent) {
            let _ = directory.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

pub fn write_bytes_atomic(path: &Path, content: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            format!(
                "Ordner „{}“ konnte nicht angelegt werden: {error}",
                parent.display()
            )
        })?;
        cleanup_stale_temporaries(parent);
    }
    let temporary = unique_temporary(path);
    let failed = |error: std::io::Error| {
        format!(
            "„{}“ konnte nicht gespeichert werden: {error}",
            path.display()
        )
    };
    if let Err(error) = write_synced(&temporary, content) {
        let _ = std::fs::remove_file(&temporary);
        return Err(failed(error));
    }
    replace_with(&temporary, path).map_err(|error| {
        // Die vollständige neue Fassung bleibt liegen, wenn das Original schon angetastet wurde.
        if !temporary_kept(&error) {
            let _ = std::fs::remove_file(&temporary);
        }
        failed(error)
    })
}

/// Fehlerart: Das Ziel konnte nicht ersetzt werden, die vollständige neue Datei (Zwischendatei)
/// bleibt aber erhalten und ist in der Meldung genannt.
#[derive(Debug)]
struct KeptTemporary(String);

impl std::fmt::Display for KeptTemporary {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for KeptTemporary {}

/// Wurde die Zwischendatei bewusst behalten (nicht löschen!)?
pub fn temporary_kept(error: &std::io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<KeptTemporary>())
}

/// Ziel für das Ersetzen: bei einem Symlink die Zieldatei dahinter (der Link bleibt erhalten).
fn resolve_target(path: &Path) -> PathBuf {
    if std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    }
    path.to_path_buf()
}

/// Rechte des bisherigen Ziels auf die Zwischendatei übertragen (Unix: z. B. 0600 bleibt 0600).
fn copy_permissions(target: &Path, temporary: &Path) {
    #[cfg(unix)]
    if let Ok(metadata) = std::fs::metadata(target) {
        let _ = std::fs::set_permissions(temporary, metadata.permissions());
    }
    #[cfg(not(unix))]
    let _ = (target, temporary);
}

/// Ersetzt `path` durch die fertige Zwischendatei `temporary`. Normalerweise ein Umbenennen;
/// lehnt das Dateisystem es ab (umgeleitete App-Daten in Paket-Umgebungen, manche Netz- und
/// Sync-Ordner: „anderes Laufwerk“, os error 17), wird stattdessen kopiert (`replace_by_copy`).
/// Rechte des bisherigen Ziels bleiben erhalten, ein Symlink bleibt ein Symlink.
pub fn replace_with(temporary: &Path, path: &Path) -> std::io::Result<()> {
    let target = resolve_target(path);
    copy_permissions(&target, temporary);
    if std::fs::rename(temporary, &target).is_ok() {
        sync_parent(&target);
        return Ok(());
    }
    replace_by_copy(temporary, &target)
}

/// Kopier-Rückfall: erst vollständig neben das Ziel schreiben (`sync_all`) und dann umbenennen,
/// damit das Original nur durch eine fertige Datei ersetzt wird. Scheitert auch das, wird
/// direkt in das Ziel kopiert (`sync_all`). Misslingt dieser letzte Schritt, bleibt die
/// Zwischendatei mit der vollständigen neuen Fassung liegen (`temporary_kept`).
pub fn replace_by_copy(temporary: &Path, path: &Path) -> std::io::Result<()> {
    let staged = unique_temporary(path);
    match copy_synced(temporary, &staged) {
        Ok(()) if std::fs::rename(&staged, path).is_ok() => {
            let _ = std::fs::remove_file(temporary);
            sync_parent(path);
            return Ok(());
        }
        _ => {
            let _ = std::fs::remove_file(&staged);
        }
    }
    if let Err(error) = copy_synced(temporary, path) {
        if temporary.is_file() {
            return Err(std::io::Error::other(KeptTemporary(format!(
                "{error}. Die vollständige neue Fassung liegt in „{}“.",
                temporary.display()
            ))));
        }
        return Err(error);
    }
    let _ = std::fs::remove_file(temporary);
    sync_parent(path);
    Ok(())
}

/// Schreibt eingebettete Bilder des Exports in den Projektordner (falls nicht vorhanden).
pub fn write_assets(root: &Path, assets: &[EmbeddedAsset]) -> Result<(), String> {
    for asset in assets {
        if !is_safe_relative_path(&asset.path) {
            continue;
        }
        let target = root.join(&asset.path);
        if target.is_file() {
            continue;
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(asset.base64.as_bytes())
            .map_err(|_| format!("Eingebettetes Bild „{}“ ist beschädigt.", asset.path))?;
        write_bytes_atomic(&target, &bytes)?;
    }
    Ok(())
}

/// Legt unter `base` einen **neuen** Ordner `name` an (bei Namensgleichheit `name-2`, `name-3` …);
/// ein vorhandener Ordner wird nie wiederverwendet (`create_dir` scheitert dann atomar).
pub fn create_unique_dir(base: &Path, name: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(base).map_err(|error| error.to_string())?;
    for attempt in 1..=10_000u32 {
        let candidate = if attempt == 1 {
            base.join(name)
        } else {
            base.join(format!("{name}-{attempt}"))
        };
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("Kein freier Ordnername gefunden.".into())
}

pub fn same_directory(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

/// Kopiert Projektdateien (relative Pfade) von `source` nach `target`.
/// Gleicher Inhalt wird übersprungen; abweichender Inhalt am Ziel ist ein Fehler.
/// Liefert die Dateien, die in der Quelle fehlen.
pub fn copy_project_files(
    source: &Path,
    target: &Path,
    files: &[String],
) -> Result<Vec<String>, String> {
    let mut missing = Vec::new();
    if same_directory(source, target) {
        return Ok(missing);
    }
    for file in files {
        if !is_safe_relative_path(file) {
            continue;
        }
        let Some(from) = find_resource(source, file, &[]) else {
            missing.push(file.clone());
            continue;
        };
        let relative = from
            .strip_prefix(source)
            .unwrap_or(Path::new(file))
            .to_path_buf();
        let to = target.join(&relative);
        let bytes = std::fs::read(&from).map_err(|error| {
            format!("„{}“ konnte nicht gelesen werden: {error}", from.display())
        })?;
        match std::fs::read(&to) {
            Ok(existing) if existing == bytes => continue,
            Ok(_) => {
                return Err(format!(
                    "Am Speicherort existiert bereits eine andere Datei „{}“. Bitte einen anderen Ordner wählen oder die Datei umbenennen.",
                    relative.display()
                ))
            }
            Err(_) => write_bytes_atomic(&to, &bytes)?,
        }
    }
    Ok(missing)
}

// ---------------------------------------------------------------- Ressourcen im LaTeX-Code

fn latex_group(source: &str, start: usize) -> Option<(&str, usize)> {
    if source.as_bytes().get(start) != Some(&b'{') {
        return None;
    }
    let mut depth = 1_u32;
    let mut escaped = false;
    for (offset, character) in source[start + 1..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match character {
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let end = start + 1 + offset;
                    return Some((&source[start + 1..end], end + 1));
                }
            }
            _ => {}
        }
    }
    None
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    pub command: String,
    pub path: String,
}

/// Lokale Dateien, auf die ein LaTeX-Dokument verweist (Bilder, Literatur,
/// eingebundene Dateien, eigene Pakete/Klassen im Projektordner).
pub fn referenced_resources(latex: &str) -> Vec<Resource> {
    let text = crate::core::preamble::strip_comments(latex);
    let mut resources: Vec<Resource> = Vec::new();
    for command in [
        "includegraphics",
        "bibliography",
        "addbibresource",
        "input",
        "include",
        "usepackage",
        "RequirePackage",
        "documentclass",
        "bibliographystyle",
    ] {
        let marker = format!("\\{command}");
        let mut offset = 0;
        while let Some(index) = text[offset..].find(&marker) {
            let start = offset + index + marker.len();
            offset = start;
            // Nur ganze Befehle (\input, nicht \inputencoding).
            if text[start..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
            {
                continue;
            }
            let mut position = start;
            let rest = &text[position..];
            let trimmed = rest.trim_start();
            position += rest.len() - trimmed.len();
            if trimmed.starts_with('*') {
                position += 1;
            }
            if text[position..].starts_with('[') {
                match text[position..].find(']') {
                    Some(end) => position += end + 1,
                    None => continue,
                }
            }
            let rest = &text[position..];
            position += rest.len() - rest.trim_start().len();
            let Some((argument, end)) = latex_group(&text, position) else {
                continue;
            };
            offset = end;
            let argument = argument
                .strip_prefix("\\detokenize{")
                .and_then(|value| value.strip_suffix('}'))
                .unwrap_or(argument);
            for name in argument.split(',') {
                let name = name.trim();
                if name.is_empty() || name.contains('\\') || name.contains('#') {
                    continue;
                }
                let resource = Resource {
                    command: command.into(),
                    path: name.to_string(),
                };
                if !resources.contains(&resource) {
                    resources.push(resource);
                }
            }
        }
    }
    resources
}

fn extensions_for(command: &str) -> &'static [&'static str] {
    match command {
        "includegraphics" => &[
            "pdf", "png", "jpg", "jpeg", "eps", "PDF", "PNG", "JPG", "JPEG", "EPS",
        ],
        "bibliography" => &["bib"],
        "input" | "include" => &["tex"],
        "usepackage" | "RequirePackage" => &["sty"],
        "documentclass" => &["cls"],
        "bibliographystyle" => &["bst"],
        _ => &[],
    }
}

/// Ordner aus `\graphicspath{{bilder/}{../abb/}}` (ohne Kommentare).
pub fn graphics_paths(latex: &str) -> Vec<String> {
    let text = crate::core::preamble::strip_comments(latex);
    let mut paths = Vec::new();
    let mut offset = 0;
    while let Some(found) = text[offset..].find("\\graphicspath") {
        let start = offset + found + "\\graphicspath".len();
        offset = start;
        let rest = text[start..].trim_start();
        let position = start + (text[start..].len() - rest.len());
        let Some((inner, end)) = latex_group(&text, position) else {
            continue;
        };
        offset = end;
        let mut cursor = 0;
        while let Some(open) = inner[cursor..].find('{') {
            let begin = cursor + open;
            let Some((path, path_end)) = latex_group(inner, begin) else {
                break;
            };
            let path = path.trim();
            if !path.is_empty() && !paths.iter().any(|known: &String| known == path) {
                paths.push(path.to_string());
            }
            cursor = path_end;
        }
    }
    paths
}

/// Bilddatei wie LaTeX/graphicx: direkt, mit Standardendungen und in den
/// Ordnern aus `\graphicspath` (relativ zum Projektordner).
pub fn resolve_graphic(root: &Path, path: &str, search: &[String]) -> Option<PathBuf> {
    let path = path.trim().trim_matches('"');
    if path.is_empty() {
        return None;
    }
    let extensions = extensions_for("includegraphics");
    if let Some(found) = find_resource(root, path, extensions) {
        return Some(found);
    }
    if Path::new(path).is_absolute() || crate::pathguard::is_network_or_device(path) {
        return None;
    }
    search.iter().find_map(|folder| {
        // Suchordner aus dem Dokument: Netz-/Gerätepfade nie anfassen
        if crate::pathguard::is_network_or_device(folder) {
            return None;
        }
        let folder = folder.replace('\\', "/");
        let folder = folder.trim_start_matches("./");
        find_resource(&root.join(folder), path, extensions)
    })
}

/// Sucht eine Projektdatei (mit typischen Endungen, falls keine angegeben). Netz- und
/// Gerätepfade aus dem Dokument werden abgelehnt, **ohne** das Dateisystem zu berühren
/// (`crate::pathguard`); absolute lokale Pfade bleiben erlaubt.
pub fn find_resource(root: &Path, path: &str, extensions: &[&str]) -> Option<PathBuf> {
    if crate::pathguard::is_network_or_device(path) {
        return None;
    }
    let candidate = Path::new(path);
    if candidate.is_absolute() {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    let direct = root.join(path);
    if direct.is_file() {
        return Some(direct);
    }
    extensions
        .iter()
        .map(|extension| root.join(format!("{path}.{extension}")))
        .find(|candidate| candidate.is_file())
}

/// Für das Kopieren beim Export: alle lokal vorhandenen Ressourcen als relative Pfade.
pub fn local_resource_files(latex: &str, root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let search = graphics_paths(latex);
    for resource in referenced_resources(latex) {
        if Path::new(&resource.path).is_absolute() || !is_safe_relative_path(&resource.path) {
            continue;
        }
        let found = if resource.command == "includegraphics" {
            resolve_graphic(root, &resource.path, &search)
        } else {
            find_resource(root, &resource.path, extensions_for(&resource.command))
        };
        if let Some(found) = found {
            if let Ok(relative) = found.strip_prefix(root) {
                let relative = relative.to_string_lossy().replace('\\', "/");
                if !files.contains(&relative) {
                    files.push(relative);
                }
            }
        }
    }
    files
}

/// Fehlende lokale Ressourcen (Pakete/Klassen nur, wenn sie wie Dateien aussehen).
pub fn missing_resources(latex: &str, root: &Path) -> Vec<Resource> {
    let search = graphics_paths(latex);
    referenced_resources(latex)
        .into_iter()
        .filter(|resource| {
            let looks_local = resource.path.contains('/') || resource.path.contains('.');
            let always_local = matches!(
                resource.command.as_str(),
                "includegraphics" | "bibliography" | "addbibresource" | "input" | "include"
            );
            let found = if resource.command == "includegraphics" {
                resolve_graphic(root, &resource.path, &search).is_some()
            } else {
                find_resource(root, &resource.path, extensions_for(&resource.command)).is_some()
            };
            (always_local || looks_local) && !found
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nachprüfung N4: derselbe Name zweimal ergibt zwei verschiedene, neue Ordner.
    #[test]
    fn unique_dir_never_reuses_an_existing_folder() {
        let base = std::env::temp_dir().join(format!("visutex-unique-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let first = create_unique_dir(&base, "projekt-1").expect("erster");
        std::fs::write(first.join("bild.png"), b"x").expect("schreiben");
        let second = create_unique_dir(&base, "projekt-1").expect("zweiter");
        assert_ne!(first, second);
        assert_eq!(second, base.join("projekt-1-2"));
        assert!(first.join("bild.png").exists());
        assert!(std::fs::read_dir(&second).expect("lesbar").next().is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Nachprüfung M3: Netzpfade aus dem Dokument (direkt, als Suchordner, bei `\input`) werden
    /// nicht gesucht; absolute lokale Pfade schon.
    #[test]
    fn network_paths_are_never_looked_up() {
        let base = std::env::temp_dir().join(format!("visutex-unc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("Ordner");
        std::fs::write(base.join("lokal.png"), b"x").expect("schreiben");
        let unc = r"\\visutex-test-host.invalid\freigabe\bild.png";
        assert_eq!(find_resource(&base, unc, &["png"]), None);
        assert_eq!(
            resolve_graphic(&base, "//visutex-test-host.invalid/x.png", &[]),
            None
        );
        assert_eq!(
            resolve_graphic(
                &base,
                "bild",
                &["//visutex-test-host.invalid/freigabe/".into()]
            ),
            None
        );
        let latex = "\\begin{document}\\input{//visutex-test-host.invalid/f/kapitel}\\includegraphics{//visutex-test-host.invalid/f/bild}\\end{document}";
        assert_eq!(missing_resources(latex, &base).len(), 2);
        let absolute = base.join("lokal.png");
        assert_eq!(
            find_resource(&base, &absolute.display().to_string(), &[]),
            Some(absolute)
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn finds_resources_and_missing_files() {
        let latex = "\\documentclass{scrreprt}\n\\usepackage[utf8]{inputenc}\n\\usepackage{eigenes/paket}\n% \\includegraphics{auskommentiert.png}\n\\begin{document}\\includegraphics[width=\\linewidth]{Abbildungen/logo}\\input{kapitel/einleitung}\\inputencoding{x}\\bibliography{literatur,mehr}\\end{document}";
        let resources: Vec<String> = referenced_resources(latex)
            .into_iter()
            .map(|resource| format!("{}:{}", resource.command, resource.path))
            .collect();
        assert_eq!(
            resources,
            vec![
                "includegraphics:Abbildungen/logo",
                "bibliography:literatur",
                "bibliography:mehr",
                "input:kapitel/einleitung",
                "usepackage:inputenc",
                "usepackage:eigenes/paket",
                "documentclass:scrreprt",
            ]
        );
        let root = std::env::temp_dir().join(format!("visutex-res-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Abbildungen")).unwrap();
        std::fs::write(root.join("Abbildungen/logo.png"), b"png").unwrap();
        std::fs::write(root.join("literatur.bib"), b"@misc{a,}").unwrap();
        let missing: Vec<String> = missing_resources(latex, &root)
            .into_iter()
            .map(|resource| resource.path)
            .collect();
        assert_eq!(missing, vec!["mehr", "kapitel/einleitung", "eigenes/paket"]);
        assert_eq!(
            local_resource_files(latex, &root),
            vec!["Abbildungen/logo.png", "literatur.bib"]
        );
        let target = root.join("kopie");
        let missing = copy_project_files(
            &root,
            &target,
            &["Abbildungen/logo.png".into(), "fehlt.png".into()],
        )
        .unwrap();
        assert_eq!(missing, vec!["fehlt.png"]);
        assert!(target.join("Abbildungen/logo.png").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("visutex-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_temporary_files() {
        let dir = temp_dir("atomic");
        let target = dir.join("a.tex");
        write_text_atomic(&target, "eins").unwrap();
        write_text_atomic(&target, "zwei").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "zwei");
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["a.tex"]);
        assert_ne!(unique_temporary(&target), unique_temporary(&target));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_fallback_replaces_target_and_removes_temporary() {
        let dir = temp_dir("copy");
        let target = dir.join("ziel.txt");
        std::fs::write(&target, "alt").unwrap();
        let temporary = dir.join("neu.tmp");
        std::fs::write(&temporary, "neu").unwrap();
        replace_by_copy(&temporary, &target).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "neu");
        assert!(!temporary.exists());
        let fresh = dir.join("frisch.txt");
        std::fs::write(&temporary, "x").unwrap();
        replace_by_copy(&temporary, &fresh).unwrap();
        assert_eq!(std::fs::read_to_string(&fresh).unwrap(), "x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_fallback_keeps_original_when_temporary_is_missing() {
        let dir = temp_dir("copy-missing");
        let target = dir.join("ziel.txt");
        std::fs::write(&target, "alt").unwrap();
        assert!(replace_by_copy(&dir.join("fehlt.tmp"), &target).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "alt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_keeps_original_encoding_when_possible() {
        let dir = temp_dir("keep-enc");
        let path = dir.join("alt.tex");
        std::fs::write(&path, [b'a', 0xE4, 0x80]).unwrap();
        let text = read_text(&path).unwrap();
        write_text_atomic(&path, &format!("{text}b")).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), [b'a', 0xE4, 0x80, b'b']);
        // nicht darstellbares Zeichen -> UTF-8
        write_text_atomic(&path, "a😀").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), "a😀".as_bytes());
        write_text_atomic(&path, "ä").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), "ä".as_bytes());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crlf_files_are_read_as_lf_and_written_back_as_crlf() {
        let dir = temp_dir("crlf");
        let path = dir.join("windows.tex");
        std::fs::write(&path, "a\r\nb\r\n\r\nc\r\n").unwrap();
        assert_eq!(read_text(&path).unwrap(), "a\nb\n\nc\n");
        // unverändert gespeichert: gleiche Bytes; neue Zeilen bekommen ebenfalls CRLF
        write_text_atomic(&path, "a\nb\n\nc\n").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"a\r\nb\r\n\r\nc\r\n");
        write_text_atomic(&path, "a\nb\nneu\nc\n").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"a\r\nb\r\nneu\r\nc\r\n");
        // LF-Dateien bleiben LF, auch wenn der Pfad vorher CRLF war
        std::fs::write(&path, "x\ny\n").unwrap();
        assert_eq!(read_text(&path).unwrap(), "x\ny\n");
        write_text_atomic(&path, "x\ny\nz\n").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"x\ny\nz\n");
        // überwiegend LF mit einzelnen CRLF-Zeilen: nichts wird angefasst
        std::fs::write(&path, "a\nb\nc\r\nd\n").unwrap();
        assert_eq!(read_text(&path).unwrap(), "a\nb\nc\r\nd\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_text_decodes_windows_1252_and_utf16() {
        let dir = temp_dir("cp1252");
        let path = dir.join("alt.tex");
        std::fs::write(&path, [0x80, b' ', 0x84, b'a', 0x93, b' ', 0xE4]).unwrap();
        assert_eq!(read_text(&path).unwrap(), "€ „a“ ä");
        std::fs::write(&path, [0xFF, 0xFE, b'a', 0, 0xAC, 0x20]).unwrap();
        assert_eq!(read_text(&path).unwrap(), "a€");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn encoding_is_kept_across_path_spellings_and_notice_is_reported() {
        let dir = temp_dir("enc-key");
        let path = dir.join("alt.tex");
        std::fs::write(&path, [b'a', 0xE4]).unwrap();
        read_text(&path).unwrap();
        // andere Schreibweise desselben Pfades (Umweg über „.“ und „..“)
        let other = dir.join("unter").join("..").join(".").join("alt.tex");
        std::fs::create_dir_all(dir.join("unter")).unwrap();
        write_text_atomic(&other, "aä").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), [b'a', 0xE4]);
        assert!(!take_encoding_notice(&path));
        // nicht darstellbar: UTF-8 und genau einmal gemeldet
        write_text_atomic(&path, "a😀").unwrap();
        assert!(take_encoding_notice(&other));
        assert!(!take_encoding_notice(&path));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_direct_copy_keeps_the_complete_temporary_file() {
        let dir = temp_dir("kept");
        // Ziel ist ein Ordner: Umbenennen und Kopieren scheitern, die neue Fassung darf nicht verloren gehen
        let target = dir.join("ziel");
        std::fs::create_dir_all(&target).unwrap();
        let temporary = dir.join("neu.tmp");
        std::fs::write(&temporary, "vollständig").unwrap();
        let error = replace_by_copy(&temporary, &target).unwrap_err();
        assert!(temporary_kept(&error), "{error}");
        assert!(error.to_string().contains("neu.tmp"));
        assert_eq!(std::fs::read_to_string(&temporary).unwrap(), "vollständig");
        let message = write_bytes_atomic(&target, b"x").unwrap_err();
        assert!(message.contains("ziel"), "{message}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_temporaries_are_cleaned_but_recent_and_foreign_files_stay() {
        let dir = temp_dir("stale");
        let old = dir.join(".a.tex.1-0.visutex-tmp");
        let recent = dir.join(".b.tex.1-1.visutex-tmp");
        let foreign = dir.join("a.tex");
        for path in [&old, &recent, &foreign] {
            std::fs::write(path, "x").unwrap();
        }
        let file = std::fs::OpenOptions::new().write(true).open(&old).unwrap();
        file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 86400))
            .unwrap();
        drop(file);
        write_text_atomic(&dir.join("c.tex"), "c").unwrap();
        assert!(!old.exists());
        assert!(recent.exists() && foreign.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_text_refuses_huge_files_with_a_clear_message() {
        let dir = temp_dir("huge");
        let path = dir.join("riesig.tex");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(MAX_TEXT_BYTES + 1).unwrap();
        drop(file);
        let message = read_text(&path).unwrap_err();
        assert!(message.contains("größer"), "{message}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn save_keeps_permissions_and_symlinks() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = temp_dir("unix");
        let real = dir.join("echt.tex");
        std::fs::write(&real, "alt").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.join("link.tex");
        symlink(&real, &link).unwrap();
        write_text_atomic(&link, "neu").unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "neu");
        let mode = std::fs::metadata(&real).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
