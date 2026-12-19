//! Dateizugriffe für verknüpfte Daten (`core::daten` liest rein, hier liegt das Dateisystem).
//!
//! - Verknüpft wird immer eine Datei **im Projektordner**; eine Datei von außerhalb wird nach
//!   `Daten/` kopiert. Ins Dokument kommt nur der relative Pfad.
//! - Woher eine Kopie stammt, steht ausschließlich lokal im Datenordner der App
//!   (`daten-quellen.json`) – nie im Dokument, in der Projektdatei oder im Verlauf.
//! - Pfade aus Dokumenten werden vor dem Lesen geprüft: relativ, und auch nach dem Auflösen von
//!   Verknüpfungen (Symlinks) noch im Projektordner.

use crate::core::daten::{self, DataLink, Extract, FileKind, NumberFormat, Sheet};
use crate::files;
use crate::images::sanitize_stem;
use crate::pathguard;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

pub const DATA_FOLDER: &str = "Daten";
const ORIGINS_FILE: &str = "daten-quellen.json";
const PREVIEW_ROWS: u32 = 50;
const PREVIEW_COLUMNS: u32 = 26;

/// Vorschau eines Blatts für den Dialog. `top`/`left`: erste belegte Zeile/Spalte (ab 0).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetPreview {
    pub name: String,
    pub top: u32,
    pub left: u32,
    pub rows: u32,
    pub columns: u32,
    pub preview: Vec<Vec<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inspection {
    pub sheets: Vec<SheetPreview>,
    pub warnings: Vec<String>,
    /// Ursprungsdatei außerhalb des Projekts bekannt und vorhanden
    pub has_origin: bool,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkStatus {
    /// `ok` | `changed` | `missing` | `error`
    pub state: &'static str,
    pub message: String,
    /// Ursprungsdatei außerhalb des Projekts ist neuer als die Kopie
    pub origin_newer: bool,
}

/// Aufgelöster, geprüfter Pfad einer Datendatei im Projekt. `None`: Datei fehlt.
fn resolve(root: &Path, relative: &str) -> Result<Option<PathBuf>, String> {
    let path = crate::images::resolve_in_project(root, relative)
        .filter(|_| !pathguard::is_network_or_device(relative))
        .ok_or_else(|| format!("„{relative}“ liegt nicht im Projektordner."))?;
    if !path.is_file() {
        return Ok(None);
    }
    if pathguard::relative_inside(root, &path).is_none() {
        return Err(format!("„{relative}“ liegt nicht im Projektordner."));
    }
    Ok(Some(path))
}

fn missing(relative: &str) -> String {
    format!("„{relative}“ fehlt – die Werte im Dokument bleiben erhalten.")
}

type FileKey = (PathBuf, u64, Option<SystemTime>);

/// Die zuletzt gelesene Datei (Pfad, Größe, Änderungszeit): Der Dialog liest bei jeder Eingabe,
/// die Statusprüfung je Verknüpfung – beides soll eine große Datei nur einmal verarbeiten.
#[derive(Default)]
pub struct DataCache {
    file: Mutex<Option<(FileKey, Arc<Vec<Sheet>>)>>,
    status: Mutex<HashMap<(FileKey, String), Result<String, String>>>,
}

fn file_key(path: &Path) -> FileKey {
    let length = std::fs::metadata(path).map(|data| data.len()).unwrap_or(0);
    (path.to_path_buf(), length, modified(path))
}

fn load(root: &Path, relative: &str, cache: &DataCache) -> Result<Arc<Vec<Sheet>>, String> {
    let kind = FileKind::from_path(relative)?;
    let path = resolve(root, relative)?.ok_or_else(|| missing(relative))?;
    let key = file_key(&path);
    // Sperre während des Lesens: gleichzeitige Anfragen verarbeiten die Datei nicht doppelt
    let mut last = cache
        .file
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((known, sheets)) = last.as_ref() {
        if *known == key {
            return Ok(sheets.clone());
        }
    }
    *last = None;
    let bytes = pathguard::read_limited(&path, daten::MAX_FILE)?;
    let sheets = Arc::new(daten::read(&bytes, kind)?);
    *last = Some((key, sheets.clone()));
    Ok(sheets)
}

fn preview(sheet: &Sheet, language: &str) -> SheetPreview {
    let ((top, left), (bottom, right)) = sheet.extent().unwrap_or(((0, 0), (0, 0)));
    let empty = sheet.cells.is_empty();
    let (rows, columns) = if empty {
        (0, 0)
    } else {
        (bottom - top + 1, right - left + 1)
    };
    let format = NumberFormat::default();
    let preview = (0..rows.min(PREVIEW_ROWS))
        .map(|row| {
            (0..columns.min(PREVIEW_COLUMNS))
                .map(|column| {
                    sheet
                        .cells
                        .get(&(top + row, left + column))
                        .map(|cell| daten::format_cell(cell, &format, language))
                        .unwrap_or_default()
                })
                .collect()
        })
        .collect();
    SheetPreview {
        name: sheet.name.clone(),
        top,
        left,
        rows,
        columns,
        preview,
    }
}

/// Blätter und Vorschau einer Datei im Projekt.
pub fn inspect(
    root: &Path,
    relative: &str,
    language: &str,
    store: &Path,
    cache: &DataCache,
) -> Result<Inspection, String> {
    let sheets = load(root, relative, cache)?;
    let mut warnings: Vec<String> = sheets
        .iter()
        .flat_map(|sheet| sheet.warnings.iter().cloned())
        .collect();
    warnings.dedup();
    Ok(Inspection {
        sheets: sheets
            .iter()
            .map(|sheet| preview(sheet, language))
            .collect(),
        warnings,
        has_origin: origin_of(store, root, relative).is_some_and(|origin| origin.is_file()),
    })
}

pub fn extract(
    root: &Path,
    link: &DataLink,
    language: &str,
    cache: &DataCache,
) -> Result<Extract, String> {
    let sheets = load(root, &link.file, cache)?;
    daten::extract(&sheets, link, language)
}

// ---------------------------------------------------------------- Ursprungsorte

fn origin_key(root: &Path, relative: &str) -> String {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    format!("{}\n{relative}", root.display())
}

/// Woher eine Kopie stammt und wie sie beim Übernehmen aussah.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Origin {
    source: String,
    /// SHA-256 der übernommenen Kopie: nur eine seither unveränderte Kopie wird ersetzt
    copy: String,
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn read_origins(store: &Path) -> BTreeMap<String, Origin> {
    std::fs::read_to_string(store.join(ORIGINS_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn origin_of(store: &Path, root: &Path, relative: &str) -> Option<PathBuf> {
    read_origins(store)
        .get(&origin_key(root, relative))
        .map(|origin| PathBuf::from(&origin.source))
}

fn remember_origin(store: &Path, root: &Path, relative: &str, origin: &Path, bytes: &[u8]) {
    let mut origins = read_origins(store);
    origins.insert(
        origin_key(root, relative),
        Origin {
            source: origin.display().to_string(),
            copy: digest(bytes),
        },
    );
    // nur Komfort: ein Fehler beim Merken verhindert das Verknüpfen nicht
    if let Ok(text) = serde_json::to_string_pretty(&origins) {
        let _ = files::write_bytes_atomic(&store.join(ORIGINS_FILE), text.as_bytes());
    }
}

fn read_source(source: &Path) -> Result<Vec<u8>, String> {
    let kind = FileKind::from_path(&source.to_string_lossy())?;
    let bytes = pathguard::read_limited(source, daten::MAX_FILE)?;
    // nur lesbare Dateien übernehmen
    daten::read(&bytes, kind)?;
    Ok(bytes)
}

/// Darf `relative` geschrieben werden? Weder die Datei noch ein Ordner davor darf über eine
/// Verknüpfung (Symlink) aus dem Projekt hinausführen.
fn writable_target(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let outside = || format!("„{relative}“ liegt nicht im Projektordner.");
    let target = crate::images::resolve_in_project(root, relative).ok_or_else(outside)?;
    if std::fs::symlink_metadata(&target).is_ok_and(|data| data.file_type().is_symlink()) {
        return Err(outside());
    }
    let folder = target.parent().ok_or_else(outside)?;
    std::fs::create_dir_all(folder).map_err(|_| outside())?;
    pathguard::relative_inside(root, folder).ok_or_else(outside)?;
    Ok(target)
}

/// Verknüpft `source`: liegt die Datei im Projekt, wird ihr relativer Pfad geliefert, sonst wird
/// sie nach `Daten/` kopiert. Eine vorhandene andere Datei wird nie überschrieben.
pub fn link_file(root: &Path, source: &Path, store: &Path) -> Result<String, String> {
    std::fs::create_dir_all(root)
        .map_err(|error| format!("Projektordner nicht verfügbar: {error}"))?;
    let bytes = read_source(source)?;
    if let Some(inside) = pathguard::relative_inside(root, source) {
        let relative = inside.to_string_lossy().replace('\\', "/");
        if crate::core::settings::is_safe_relative_path(&relative) {
            return Ok(relative);
        }
    }
    let stem = source
        .file_stem()
        .map(|stem| sanitize_stem(&stem.to_string_lossy()))
        .unwrap_or_else(|| "daten".into());
    let extension = source
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    // Dieselbe Quelldatei wurde schon einmal übernommen: ihre Kopie erneuern – aber nur, wenn
    // sie seither nicht geändert wurde.
    let origins = read_origins(store);
    let prefix = origin_key(root, "");
    for (key, origin) in &origins {
        let Some(relative) = key.strip_prefix(&prefix) else {
            continue;
        };
        if Path::new(&origin.source) != source || !relative.starts_with(DATA_FOLDER) {
            continue;
        }
        let Ok(target) = writable_target(root, relative) else {
            continue;
        };
        let untouched = match std::fs::read(&target) {
            Ok(existing) => digest(&existing) == origin.copy || existing == bytes,
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        };
        if untouched {
            files::write_bytes_atomic(&target, &bytes)?;
            remember_origin(store, root, relative, source, &bytes);
            return Ok(relative.to_string());
        }
    }
    for number in 1..1000 {
        let name = if number == 1 {
            format!("{stem}.{extension}")
        } else {
            format!("{stem}-{number}.{extension}")
        };
        let relative = format!("{DATA_FOLDER}/{name}");
        let path = root.join(&relative);
        if std::fs::symlink_metadata(&path).is_ok_and(|data| data.file_type().is_symlink()) {
            continue;
        }
        let target = writable_target(root, &relative)?;
        match std::fs::read(&target) {
            Ok(existing) if existing == bytes => {}
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                files::write_bytes_atomic(&target, &bytes)?;
            }
            Err(_) => continue,
        }
        remember_origin(store, root, &relative, source, &bytes);
        return Ok(relative);
    }
    Err("Kein freier Dateiname im Datenordner gefunden.".into())
}

/// Erneuert die Kopie im Projekt aus der gemerkten Ursprungsdatei.
pub fn refresh_from_original(root: &Path, relative: &str, store: &Path) -> Result<(), String> {
    let origin = origin_of(store, root, relative)
        .ok_or("Der Ursprungsort dieser Datei ist auf diesem Rechner nicht bekannt.")?;
    let target = writable_target(root, relative)?;
    let bytes = read_source(&origin)?;
    files::write_bytes_atomic(&target, &bytes)?;
    remember_origin(store, root, relative, &origin, &bytes);
    Ok(())
}

// ---------------------------------------------------------------- Status

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|data| data.modified())
        .ok()
}

fn status_of(
    root: &Path,
    link: &DataLink,
    language: &str,
    store: &Path,
    cache: &DataCache,
) -> LinkStatus {
    let result = |state, message: String, origin_newer| LinkStatus {
        state,
        message,
        origin_newer,
    };
    let path = match resolve(root, &link.file) {
        Ok(path) => path,
        Err(error) => return result("error", error, false),
    };
    let origin = origin_of(store, root, &link.file).filter(|origin| origin.is_file());
    let Some(path) = path else {
        return result("missing", missing(&link.file), origin.is_some());
    };
    let origin_newer = origin.is_some_and(
        |origin| matches!((modified(&origin), modified(&path)), (Some(a), Some(b)) if a > b),
    );
    // unveränderte Dateien werden beim Zurückkehren ins Fenster nicht erneut gelesen
    let key = (
        file_key(&path),
        format!(
            "{language}\n{}",
            serde_json::to_string(link).unwrap_or_default()
        ),
    );
    let cached = cache
        .status
        .lock()
        .ok()
        .and_then(|map| map.get(&key).cloned());
    let fingerprint = cached.unwrap_or_else(|| {
        let fresh = extract(root, link, language, cache).map(|extract| extract.fingerprint);
        if let Ok(mut map) = cache.status.lock() {
            if map.len() > 500 {
                map.clear();
            }
            map.insert(key, fresh.clone());
        }
        fresh
    });
    match fingerprint {
        Ok(fingerprint) if fingerprint == link.fingerprint => {
            result("ok", String::new(), origin_newer)
        }
        Ok(_) => result("changed", String::new(), origin_newer),
        Err(error) => result("error", error, origin_newer),
    }
}

/// Zustand jeder Verknüpfung (gleiche Reihenfolge wie `links`).
pub fn status(
    root: &Path,
    links: &[DataLink],
    language: &str,
    store: &Path,
    cache: &DataCache,
) -> Vec<LinkStatus> {
    // nach Datei geordnet prüfen (jede nur einmal lesen), Ergebnis in der Reihenfolge von `links`
    let mut order: Vec<usize> = (0..links.len()).collect();
    order.sort_by(|&a, &b| links[a].file.cmp(&links[b].file));
    let mut result: Vec<(usize, LinkStatus)> = order
        .into_iter()
        .map(|index| {
            (
                index,
                status_of(root, &links[index], language, store, cache),
            )
        })
        .collect();
    result.sort_by_key(|(index, _)| *index);
    result.into_iter().map(|(_, status)| status).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("visutex-daten-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("Testordner");
        path
    }

    #[test]
    fn links_refreshes_and_reports_changes() {
        let base = folder("ablauf");
        let (project, outside, store) =
            (base.join("projekt"), base.join("quelle"), base.join("app"));
        std::fs::create_dir_all(&outside).expect("Ordner");
        let source = outside.join("Messung März.csv");
        std::fs::write(&source, "a;1\nb;2\n").expect("schreiben");

        let relative = link_file(&project, &source, &store).expect("verknüpft");
        assert_eq!(relative, "Daten/Messung-Maerz.csv");
        let mut link = DataLink {
            file: relative.clone(),
            ..DataLink::default()
        };
        let cache = DataCache::default();
        link.fingerprint = extract(&project, &link, "ngerman", &cache)
            .expect("lesbar")
            .fingerprint;
        let state = |link: &DataLink| {
            status(
                &project,
                std::slice::from_ref(link),
                "ngerman",
                &store,
                &cache,
            )
            .remove(0)
        };
        assert_eq!(state(&link).state, "ok");

        // Kopie ändert sich
        std::fs::write(project.join(&relative), "a;1\nb;3000\n").expect("schreiben");
        assert_eq!(state(&link).state, "changed");
        // aus dem Original erneuern
        std::fs::write(&source, "a;1\nb;2\n").expect("schreiben");
        refresh_from_original(&project, &relative, &store).expect("erneuert");
        assert_eq!(state(&link).state, "ok");
        // dieselbe Quelle erneut verknüpfen: keine zweite Kopie
        std::fs::write(&source, "a;9\n").expect("schreiben");
        assert_eq!(
            link_file(&project, &source, &store).expect("erneut"),
            relative
        );

        std::fs::remove_file(project.join(&relative)).expect("löschen");
        assert_eq!(state(&link).state, "missing");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn never_overwrites_and_stays_inside_the_project() {
        let base = folder("grenzen");
        let (project, outside, store) =
            (base.join("projekt"), base.join("quelle"), base.join("app"));
        std::fs::create_dir_all(project.join(DATA_FOLDER)).expect("Ordner");
        std::fs::create_dir_all(&outside).expect("Ordner");
        std::fs::write(project.join("Daten/x.csv"), "alt").expect("schreiben");
        std::fs::write(outside.join("x.csv"), "neu").expect("schreiben");
        assert_eq!(
            link_file(&project, &outside.join("x.csv"), &store).expect("verknüpft"),
            "Daten/x-2.csv"
        );
        assert_eq!(
            std::fs::read_to_string(project.join("Daten/x.csv")).expect("lesen"),
            "alt"
        );
        // Datei im Projekt bleibt, wo sie ist
        assert_eq!(
            link_file(&project, &project.join("Daten/x.csv"), &store).expect("innen"),
            "Daten/x.csv"
        );
        for bad in ["../quelle/x.csv", "/etc/hostname.csv", "//server/x.csv"] {
            let link = DataLink {
                file: bad.into(),
                ..DataLink::default()
            };
            assert!(
                extract(&project, &link, "ngerman", &DataCache::default()).is_err(),
                "{bad}"
            );
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                outside.join("x.csv"),
                project.join("Daten/nach-draussen.csv"),
            )
            .expect("Symlink");
            let link = DataLink {
                file: "Daten/nach-draussen.csv".into(),
                ..DataLink::default()
            };
            assert!(extract(&project, &link, "ngerman", &DataCache::default()).is_err());
        }
        assert!(link_file(&project, &outside.join("fehlt.csv"), &store).is_err());

        // von Hand geänderte Kopie bleibt: erneutes Verknüpfen legt eine zweite an
        std::fs::write(project.join("Daten/x-2.csv"), "von Hand").expect("schreiben");
        std::fs::write(outside.join("x.csv"), "neuer").expect("schreiben");
        assert_eq!(
            link_file(&project, &outside.join("x.csv"), &store).expect("erneut"),
            "Daten/x-3.csv"
        );
        assert_eq!(
            std::fs::read_to_string(project.join("Daten/x-2.csv")).expect("lesen"),
            "von Hand"
        );
        // Verknüpfungen nach außen werden nie beschrieben
        #[cfg(unix)]
        {
            std::fs::remove_file(project.join("Daten/x-3.csv")).expect("löschen");
            std::os::unix::fs::symlink(outside.join("ziel.csv"), project.join("Daten/x-3.csv"))
                .expect("Symlink");
            std::fs::write(outside.join("x.csv"), "noch neuer").expect("schreiben");
            assert_eq!(
                link_file(&project, &outside.join("x.csv"), &store).expect("ausweichen"),
                "Daten/x-4.csv"
            );
            assert!(!outside.join("ziel.csv").exists());
            let evil = base.join("boese");
            std::fs::create_dir_all(&evil).expect("Ordner");
            std::os::unix::fs::symlink(&outside, evil.join(DATA_FOLDER)).expect("Symlink");
            assert!(link_file(&evil, &outside.join("x.csv"), &store).is_err());
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
