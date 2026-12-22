//! Update-Suche über die GitHub-Releases (auch Vorabversionen wie `v0.2.0-alpha.2`).
//!
//! Gesucht wird die höchste Version (semantisch verglichen, `alpha < beta < rc < final`).
//! Installiert wird die zur Installationsart passende Datei des Releases:
//! - einzelne EXE bzw. eigene Einrichtung: Windows `…_windows_x64.exe` (ersatzweise die
//!   portable ZIP), Linux die `.AppImage` – die laufende EXE wird ersetzt (Windows: alte
//!   Datei beiseitelegen) und die App neu gestartet;
//! - Setup.exe (NSIS): neue Setup.exe still mit `/UPDATE`;
//! - MSI: neues MSI mit `msiexec /passive` – Windows fragt per UAC nach Administratorrechten,
//!   das MSI ersetzt die Installation im gemerkten Ordner (gleiche Version erlaubt).
//!
//! Nur deb/rpm (Paketverwaltung) bekommen den Link zur Release-Seite.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// GitHub-Repository der Releases.
pub const REPOSITORY: &str = "Lama072004/VisuTEX";

/// Version dieses Programms; Release-Builds der CI setzen `VISUTEX_VERSION` auf den Tag
/// (z. B. `0.2.0-alpha.2`), sonst gilt die Version aus `Cargo.toml`.
pub fn current_version() -> &'static str {
    option_env!("VISUTEX_VERSION")
        .filter(|version| !version.trim().is_empty())
        .unwrap_or(env!("CARGO_PKG_VERSION"))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// Prüfsumme laut GitHub (`sha256:…`), leer bei älteren Releases
    #[serde(default)]
    pub digest: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub newer: bool,
    pub prerelease: bool,
    pub page: String,
    /// Release-Text (gekürzt)
    pub notes: String,
    /// Passende Datei zum automatischen Aktualisieren (sonst nur Link)
    pub asset: Option<UpdateAsset>,
}

// ------------------------------------------------------------------ Versionen

#[derive(Debug, PartialEq, Eq)]
struct Version {
    numbers: Vec<u64>,
    /// leer = endgültige Version
    pre: Vec<String>,
}

fn parse_version(text: &str) -> Option<Version> {
    let text = text.trim().trim_start_matches(['v', 'V']);
    let text = text.split('+').next()?;
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, pre),
        None => (text, ""),
    };
    let numbers = core
        .split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    if numbers.is_empty() {
        return None;
    }
    let pre = if pre.is_empty() {
        Vec::new()
    } else {
        pre.split('.').map(str::to_lowercase).collect()
    };
    Some(Version { numbers, pre })
}

fn compare_identifiers(left: &str, right: &str) -> Ordering {
    match (left.parse::<u64>(), right.parse::<u64>()) {
        (Ok(a), Ok(b)) => a.cmp(&b),
        (Ok(_), Err(_)) => Ordering::Less,
        (Err(_), Ok(_)) => Ordering::Greater,
        (Err(_), Err(_)) => left.cmp(right),
    }
}

fn compare(left: &Version, right: &Version) -> Ordering {
    let length = left.numbers.len().max(right.numbers.len());
    for index in 0..length {
        let a = left.numbers.get(index).copied().unwrap_or(0);
        let b = right.numbers.get(index).copied().unwrap_or(0);
        if a != b {
            return a.cmp(&b);
        }
    }
    match (left.pre.is_empty(), right.pre.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            for (a, b) in left.pre.iter().zip(&right.pre) {
                let order = compare_identifiers(a, b);
                if order != Ordering::Equal {
                    return order;
                }
            }
            left.pre.len().cmp(&right.pre.len())
        }
    }
}

/// Ist `candidate` neuer als `current`?
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(candidate), Some(current)) => compare(&candidate, &current) == Ordering::Greater,
        _ => false,
    }
}

// ------------------------------------------------------------------ GitHub

fn client(timeout: u64) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        // Jede Weiterleitung muss wieder auf einen erlaubten Host zeigen (höchstens 5 Schritte).
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                attempt.error("Zu viele Weiterleitungen.")
            } else if allowed_redirect(attempt.url().as_str()) {
                attempt.follow()
            } else {
                attempt.error("Weiterleitung auf eine nicht erlaubte Adresse.")
            }
        }))
        .timeout(Duration::from_secs(timeout))
        .connect_timeout(Duration::from_secs(8))
        .user_agent(format!("VisuTeX/{}", current_version()))
        .build()
        .map_err(|error| format!("HTTP-Client konnte nicht erstellt werden: {error}"))
}

/// Passende Datei für dieses System.
fn pick_asset(assets: &[serde_json::Value], kind: &str) -> Option<UpdateAsset> {
    let list: Vec<UpdateAsset> = assets
        .iter()
        .filter_map(|asset| {
            Some(UpdateAsset {
                name: asset.get("name")?.as_str()?.to_string(),
                url: asset.get("browser_download_url")?.as_str()?.to_string(),
                size: asset
                    .get("size")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0),
                digest: asset
                    .get("digest")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            })
        })
        .collect();
    let find = |predicate: &dyn Fn(&str) -> bool| {
        list.iter()
            .find(|asset| predicate(&asset.name.to_lowercase()))
            .cloned()
    };
    match kind {
        // Über Setup.exe installiert: neue Setup.exe still ausführen (Eintrag unter „Apps“ stimmt)
        "nsis" => find(&|name| name.ends_with("-setup.exe")),
        // MSI: neues MSI installieren (Administratorrechte über die UAC-Abfrage von Windows)
        "msi" => find(&|name| name.ends_with(".msi")),
        "appimage" => find(&|name| name.ends_with(".appimage")),
        // deb/rpm (Paketverwaltung): Datei laden und an die Softwareverwaltung übergeben
        "deb" => find(&|name| name.ends_with(".deb")),
        "rpm" => find(&|name| name.ends_with(".rpm")),
        // Paket unbekannter Art (z. B. Arch): nur Hinweis + Release-Seite
        "package" => None,
        _ if cfg!(windows) => find(&|name| name.ends_with("_windows_x64.exe"))
            .or_else(|| find(&|name| name.ends_with("-portable.zip"))),
        _ => None,
    }
}

/// Ist dies eine Testversion mit lokalem Update-Feed (Feature `update-testfeed`)?
pub const TESTFEED_BUILD: bool = cfg!(feature = "update-testfeed");

/// Testmodus (Debug-Builds und Builds mit dem Feature `update-testfeed`):
/// `VISUTEX_UPDATE_FEED=<URL>` ersetzt die GitHub-Abfrage durch eine lokale Releases-Liste
/// (gleiches JSON-Format), Downloads dürfen dann von `127.0.0.1` kommen.
fn test_feed() -> Option<String> {
    if !(cfg!(debug_assertions) || TESTFEED_BUILD) {
        return None;
    }
    std::env::var("VISUTEX_UPDATE_FEED")
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// Erlaubte Download-Adresse: nur Dateien aus den Releases dieses Repositorys bei GitHub (oder
/// im Testmodus vom lokalen Feed). Host exakt, kein Benutzername, kein fremder Port.
fn allowed_download(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if parsed.username() != "" || parsed.password().is_some() {
        return false;
    }
    let host = parsed.host_str().unwrap_or("").to_lowercase();
    let prefix = format!("/{}/releases/download/", REPOSITORY.to_lowercase());
    if parsed.scheme() == "https" && parsed.port().is_none() {
        return (host == "github.com" && parsed.path().to_lowercase().starts_with(&prefix))
            || is_github_storage_host(&host);
    }
    test_feed().is_some() && parsed.scheme() == "http" && host == "127.0.0.1"
}

/// Speicher-Hosts, auf die GitHub Release-Dateien weiterleitet.
fn is_github_storage_host(host: &str) -> bool {
    matches!(
        host,
        "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
            | "github-releases.githubusercontent.com"
    )
}

/// Erlaubtes Ziel einer Weiterleitung: wie ein Download, zusätzlich die GitHub-API.
fn allowed_redirect(url: &str) -> bool {
    allowed_download(url)
        || reqwest::Url::parse(url).is_ok_and(|parsed| {
            parsed.scheme() == "https"
                && parsed.host_str().is_some_and(|host| {
                    host.eq_ignore_ascii_case("api.github.com")
                        || host.eq_ignore_ascii_case("github.com")
                })
        })
}

/// Zuletzt geprüfte Datei des neuesten Releases: `update_install` nimmt nur noch deren Namen
/// von der Oberfläche entgegen und holt URL, Größe und Prüfsumme von hier.
static CHECKED: std::sync::Mutex<Option<UpdateAsset>> = std::sync::Mutex::new(None);

/// Datei laut letzter Update-Prüfung (nach Name).
pub fn checked_asset(name: &str) -> Result<UpdateAsset, String> {
    CHECKED
        .lock()
        .ok()
        .and_then(|asset| asset.clone())
        .filter(|asset| asset.name == name)
        .ok_or_else(|| "Update-Datei unbekannt – bitte erneut nach Updates suchen.".to_string())
}

/// Fragt die Releases ab und liefert die neueste Version.
pub fn check() -> Result<UpdateInfo, String> {
    let feed = test_feed().unwrap_or_else(|| {
        format!("https://api.github.com/repos/{REPOSITORY}/releases?per_page=30")
    });
    let response = client(20)?
        .get(feed)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|_| "GitHub ist nicht erreichbar – keine Internetverbindung?".to_string())?;
    let status = response.status();
    let text = response
        .text()
        .map_err(|error| format!("Antwort von GitHub unlesbar: {error}"))?;
    if !status.is_success() {
        return Err(format!("GitHub antwortet mit Fehler {status}."));
    }
    let releases: Vec<serde_json::Value> = serde_json::from_str(&text)
        .map_err(|error| format!("Antwort von GitHub unlesbar: {error}"))?;
    let newest = releases
        .iter()
        .filter(|release| {
            !release
                .get("draft")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
        })
        .filter_map(|release| {
            let tag = release.get("tag_name")?.as_str()?;
            Some((parse_version(tag)?, release))
        })
        .max_by(|(left, _), (right, _)| compare(left, right))
        .map(|(_, release)| release);
    let current = current_version().to_string();
    let Some(release) = newest else {
        return Ok(UpdateInfo {
            current: current.clone(),
            latest: current,
            newer: false,
            prerelease: false,
            page: format!("https://github.com/{REPOSITORY}/releases"),
            notes: String::new(),
            asset: None,
        });
    };
    let tag = release
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let latest = tag.trim_start_matches(['v', 'V']).to_string();
    let notes: String = release
        .get("body")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .chars()
        .take(2000)
        .collect();
    let asset = release
        .get("assets")
        .and_then(serde_json::Value::as_array)
        .and_then(|assets| pick_asset(assets, crate::setup::install_kind()));
    if let Ok(mut checked) = CHECKED.lock() {
        *checked = asset.clone();
    }
    Ok(UpdateInfo {
        newer: is_newer(&latest, &current),
        current,
        latest,
        prerelease: release
            .get("prerelease")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        page: release
            .get("html_url")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string(),
        notes,
        asset,
    })
}

/// Lädt `asset` nach `download` und prüft Größe und SHA-256; bei Abweichung wird die Datei gelöscht.
fn download_verified(
    asset: &UpdateAsset,
    download: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    if !allowed_download(&asset.url) {
        return Err("Unerwartete Download-Adresse.".into());
    }
    let mut response = client(1800)?
        .get(&asset.url)
        .send()
        .map_err(|error| format!("Download fehlgeschlagen: {error}"))?;
    if !allowed_download(response.url().as_str()) {
        return Err("Unerwartete Download-Adresse.".into());
    }
    if !response.status().is_success() {
        return Err(format!("Download fehlgeschlagen ({}).", response.status()));
    }
    let total = response.content_length().unwrap_or(asset.size);
    let mut file = std::fs::File::create(download).map_err(|error| error.to_string())?;
    let mut buffer = vec![0u8; 1 << 16];
    let mut loaded = 0u64;
    loop {
        let read = response
            .read(&mut buffer)
            .map_err(|error| format!("Download abgebrochen: {error}"))?;
        if read == 0 {
            break;
        }
        std::io::Write::write_all(&mut file, &buffer[..read]).map_err(|error| error.to_string())?;
        loaded += read as u64;
        progress(loaded, total);
    }
    file.sync_all().map_err(|error| error.to_string())?;
    drop(file);
    if asset.size > 0 && loaded != asset.size {
        let _ = std::fs::remove_file(download);
        return Err("Download unvollständig – bitte erneut versuchen.".into());
    }
    // Prüfsumme über die fertige Datei auf der Platte (nicht über den Strom): geprüft wird, was
    // später ausgeführt/installiert wird.
    let actual = file_sha256(download)?;
    if !digest_matches(&asset.digest, &actual) {
        let _ = std::fs::remove_file(download);
        return Err(
            "Prüfsumme der heruntergeladenen Datei stimmt nicht – Update abgebrochen.".into(),
        );
    }
    Ok(())
}

/// SHA-256 einer Datei (hex).
fn file_sha256(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut hasher = <sha2::Sha256 as sha2::Digest>::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        sha2::Digest::update(&mut hasher, &buffer[..read]);
    }
    Ok(hex(&sha2::Digest::finalize(hasher)))
}

/// Nur eine Installation/ein Paket-Download gleichzeitig (mehrere Fenster, Doppelklick).
static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Sperre gegen parallele Updates; wird beim Verlassen freigegeben.
struct BusyGuard;

impl BusyGuard {
    fn acquire() -> Result<Self, String> {
        BUSY.compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
        )
        .map(|_| BusyGuard)
        .map_err(|_| "Ein Update wird bereits geladen.".to_string())
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// Eindeutiger Name der Download-Datei im Arbeitsordner (Prozess-Id + Zähler).
fn unique_download(work_dir: &Path) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let counter = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    work_dir.join(format!("update-{}-{counter}.download", std::process::id()))
}

/// Dateinamen der Installationsprogramme im Arbeitsordner.
const SETUP_FILE: &str = "VisuTeX-Setup.exe";
const MSI_FILE: &str = "VisuTeX-Update.msi";
/// Aus dem ZIP der portablen Version geholte Programmdatei.
const EXTRACTED_FILE: &str = "update.exe";
/// So lange bleiben sie liegen: ein gerade gestartetes Installationsprogramm braucht seine Datei noch.
const LEFTOVER_AGE: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Löscht beim Start Installationsprogramme und abgebrochene Downloads früherer Updates (je
/// mehrere hundert MB). Das Protokoll `update-msi.log` und Pakete (`.deb`/`.rpm`) bleiben.
pub fn remove_leftovers(work_dir: &Path) {
    remove_leftovers_older_than(work_dir, LEFTOVER_AGE);
}

fn remove_leftovers_older_than(work_dir: &Path, age: std::time::Duration) {
    let Ok(entries) = std::fs::read_dir(work_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = matches!(name.as_str(), SETUP_FILE | MSI_FILE | EXTRACTED_FILE)
            || (name.starts_with("update-") && name.ends_with(".download"));
        let old = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|elapsed| elapsed >= age);
        if ours && old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Ergebnis des Downloads eines deb/rpm-Pakets.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageDownload {
    pub path: String,
    /// Befehl zum Kopieren (`sudo apt install ./…` bzw. `sudo dnf install ./…`)
    pub command: String,
}

/// Ablageordner für Pakete: Download-Ordner des Nutzers, sonst `fallback`.
fn download_folder(fallback: &Path) -> PathBuf {
    #[cfg(not(windows))]
    if let Ok(output) = std::process::Command::new("xdg-user-dir")
        .arg("DOWNLOAD")
        .output()
    {
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let folder = PathBuf::from(&text);
        // `xdg-user-dir` liefert ohne Konfiguration das Home-Verzeichnis – dann lieber der Rückfall.
        if !text.is_empty() && folder.is_dir() && home.as_deref() != Some(folder.as_path()) {
            return folder;
        }
    }
    fallback.to_path_buf()
}

/// Freier Dateiname in `folder`: `name`, sonst `name-2.ext`, `name-3.ext` … (nie überschreiben).
fn free_name(folder: &Path, name: &str) -> PathBuf {
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) => (stem, format!(".{extension}")),
        None => (name, String::new()),
    };
    let mut candidate = folder.join(name);
    let mut counter = 2;
    while candidate.exists() {
        candidate = folder.join(format!("{stem}-{counter}{extension}"));
        counter += 1;
    }
    candidate
}

/// Zuletzt heruntergeladenes Paket: nur dieses darf `update_open_package` öffnen.
static LAST_PACKAGE: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

pub fn last_package() -> Option<PathBuf> {
    LAST_PACKAGE
        .lock()
        .ok()?
        .clone()
        .filter(|path| path.is_file())
}

/// Befehl für die Paketverwaltung (Dateiname im Befehl in Anführungszeichen, falls nötig).
fn install_command(path: &Path) -> String {
    let file = path.display().to_string();
    let quoted = if file
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+~".contains(c))
    {
        file
    } else {
        format!("'{}'", file.replace('\'', "'\\''"))
    };
    let tool = if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("rpm"))
    {
        "dnf"
    } else {
        "apt"
    };
    format!("sudo {tool} install {quoted}")
}

/// deb/rpm: Datei laden, prüfen und im Download-Ordner ablegen (ohne etwas zu installieren oder zu
/// überschreiben). Die Oberfläche übergibt sie danach der Softwareverwaltung (`xdg-open`) oder zeigt
/// den Befehl zum Kopieren.
pub fn download_package(
    asset: &UpdateAsset,
    work_dir: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PackageDownload, String> {
    let lower = asset.name.to_lowercase();
    if !(lower.ends_with(".deb") || lower.ends_with(".rpm")) || asset.name.contains(['/', '\\']) {
        return Err("Keine Paketdatei.".into());
    }
    let _busy = BusyGuard::acquire()?;
    std::fs::create_dir_all(work_dir).map_err(|error| error.to_string())?;
    let download = unique_download(work_dir);
    download_verified(asset, &download, progress)?;
    let target = free_name(&download_folder(work_dir), &asset.name);
    crate::files::replace_with(&download, &target)
        .map_err(|error| format!("Paket konnte nicht abgelegt werden: {error}"))?;
    if let Ok(mut last) = LAST_PACKAGE.lock() {
        *last = Some(target.clone());
    }
    Ok(PackageDownload {
        command: install_command(&target),
        path: target.display().to_string(),
    })
}

/// Lädt die neue Version herunter, ersetzt die laufende Programmdatei und liefert ihren Pfad
/// (zum Neustart). Bei einer Setup.exe bzw. einem MSI (über das Installationsprogramm
/// installiert) läuft dieses nach dem Beenden und startet VisuTeX neu – dann `None`.
/// `progress(geladen, gesamt)` wird während des Downloads aufgerufen.
pub fn install(
    asset: &UpdateAsset,
    work_dir: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Option<PathBuf>, String> {
    let lower = asset.name.to_lowercase();
    if lower.ends_with(".deb") || lower.ends_with(".rpm") {
        return Err("deb/rpm werden über die Paketverwaltung installiert.".into());
    }
    let exe = crate::setup::current_exe().ok_or("Programmdatei nicht gefunden.")?;
    let _busy = BusyGuard::acquire()?;
    std::fs::create_dir_all(work_dir).map_err(|error| error.to_string())?;
    let download = unique_download(work_dir);
    download_verified(asset, &download, progress)?;
    if lower.ends_with("-setup.exe") || lower.ends_with(".msi") {
        let installer = work_dir.join(if lower.ends_with(".msi") {
            MSI_FILE
        } else {
            SETUP_FILE
        });
        let _ = std::fs::remove_file(&installer);
        crate::files::replace_with(&download, &installer).map_err(|error| error.to_string())?;
        run_installer_after_exit(&installer, &exe)?;
        return Ok(None);
    }
    // ZIP (portable Version): Programmdatei herausholen
    let new_file = if asset.name.to_lowercase().ends_with(".zip") {
        let extracted = work_dir.join(EXTRACTED_FILE);
        extract_exe(&download, &extracted)?;
        let _ = std::fs::remove_file(&download);
        extracted
    } else {
        download
    };
    let staged = exe.with_extension("neu");
    std::fs::copy(&new_file, &staged)
        .map_err(|error| format!("Update konnte nicht abgelegt werden: {error}"))?;
    let _ = std::fs::remove_file(&new_file);
    crate::setup::replace_file(&staged, &exe)?;
    Ok(Some(exe))
}

/// PowerShell-Skript, das nach dem Beenden von VisuTeX das Installationsprogramm ausführt und
/// VisuTeX danach neu startet, sofern es nicht schon läuft.
///
/// - Setup.exe: still (`/S`; `/UPDATE`: bestehende Installation aktualisieren). Nicht `/P`
///   (passiv): dabei zeigt der Installer trotzdem die Sprachauswahl (`displayLanguageSelector`)
///   und das Update bliebe dort stehen – im echten Durchlauf so beobachtet.
/// - MSI: `msiexec /i … /passive` (nur Fortschrittsbalken) mit `-Verb RunAs`, damit Windows
///   die UAC-Abfrage sofort zeigt; Protokoll `update-msi.log` daneben. Lehnt der Nutzer die
///   Abfrage ab, startet die bisherige Version wieder. Der Neustart läuft ohne Adminrechte.
#[cfg_attr(not(windows), allow(dead_code))]
fn installer_script(installer: &Path, exe: &Path) -> String {
    let quote = |path: &Path| format!("'{}'", path.display().to_string().replace('\'', "''"));
    let process = exe
        .file_stem()
        .map(|stem| stem.to_string_lossy().replace('\'', "''"))
        .unwrap_or_else(|| "visutex".into());
    let run = if installer
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("msi"))
    {
        let log = installer.with_file_name("update-msi.log");
        let arguments = format!(
            "/i \"{}\" /passive /norestart /l*v \"{}\"",
            installer.display(),
            log.display()
        )
        .replace('\'', "''");
        format!(
            "try {{ Start-Process -FilePath 'msiexec.exe' -ArgumentList '{arguments}' -Verb RunAs -Wait }} catch {{ }}"
        )
    } else {
        format!(
            "Start-Process -FilePath {} -ArgumentList '/S','/UPDATE' -Wait",
            quote(installer)
        )
    };
    format!(
        "Start-Sleep -Seconds 2; {run}; Start-Sleep -Seconds 1; \
         if (-not (Get-Process -Name '{process}' -ErrorAction SilentlyContinue)) {{ Start-Process -FilePath {} -ArgumentList '{}' }}",
        quote(exe),
        crate::launch::RESTART_FLAG
    )
}

#[cfg(windows)]
fn run_installer_after_exit(installer: &Path, exe: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let script = installer_script(installer, exe);
    std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &script,
        ])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Installationsprogramm konnte nicht gestartet werden: {error}"))
}

#[cfg(not(windows))]
fn run_installer_after_exit(_installer: &Path, _exe: &Path) -> Result<(), String> {
    Err("Setup.exe und MSI gibt es nur unter Windows.".into())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// GitHub-Prüfsumme (`sha256:<hex>`) vergleichen; ohne Angabe (ältere Releases) nur die Größe,
/// ein anderes Verfahren gilt als nicht bestanden.
fn digest_matches(expected: &str, actual_sha256: &str) -> bool {
    match expected.trim().split_once(':') {
        Some((algorithm, value)) if algorithm.eq_ignore_ascii_case("sha256") => {
            value.trim().eq_ignore_ascii_case(actual_sha256)
        }
        Some(_) => false, // unbekanntes Verfahren: nicht prüfbar = nicht bestanden
        None => expected.trim().is_empty() || expected.trim().eq_ignore_ascii_case(actual_sha256),
    }
}

fn extract_exe(zip_path: &Path, target: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|error| error.to_string())?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|error| format!("Update-Archiv beschädigt: {error}"))?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| error.to_string())?;
        let name = entry.name().replace('\\', "/").to_lowercase();
        if name.ends_with("/visutex.exe") || name == "visutex.exe" {
            let mut output = std::fs::File::create(target).map_err(|error| error.to_string())?;
            std::io::copy(&mut entry, &mut output).map_err(|error| error.to_string())?;
            return Ok(());
        }
    }
    Err("Im Update-Archiv wurde keine VisuTeX.exe gefunden.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_including_prereleases() {
        assert!(is_newer("v0.2.0-alpha.2", "0.2.0-alpha.1"));
        assert!(is_newer("0.2.0-beta.1", "0.2.0-alpha.9"));
        assert!(is_newer("0.2.0-rc.1", "0.2.0-beta.3"));
        assert!(is_newer("0.2.0", "0.2.0-rc.1"));
        assert!(is_newer("0.3.0-alpha.1", "0.2.0"));
        assert!(is_newer("0.2.10", "0.2.9"));
        assert!(!is_newer("0.2.0-alpha.1", "0.2.0"));
        assert!(!is_newer("v0.2.0", "0.2.0"));
        assert!(!is_newer("kein-tag", "0.2.0"));
    }

    #[test]
    fn picks_matching_asset() {
        let assets: Vec<serde_json::Value> = serde_json::from_str(
            r#"[
                {"name": "VisuTeX_0.2.0_x64-setup.exe", "browser_download_url": "https://github.com/a", "size": 1},
                {"name": "VisuTeX_0.2.0_windows_x64.exe", "browser_download_url": "https://github.com/b", "size": 2},
                {"name": "VisuTeX_0.2.0_x64-portable.zip", "browser_download_url": "https://github.com/c", "size": 3},
                {"name": "VisuTeX_0.2.0_amd64.AppImage", "browser_download_url": "https://github.com/d", "size": 4},
                {"name": "VisuTeX_0.2.0_x64_en-US.msi", "browser_download_url": "https://github.com/e", "size": 5},
                {"name": "VisuTeX_0.2.0_amd64.deb", "browser_download_url": "https://github.com/f", "size": 6}
            ]"#,
        )
        .unwrap();
        let asset = pick_asset(&assets, "exe");
        if cfg!(windows) {
            assert_eq!(asset.unwrap().name, "VisuTeX_0.2.0_windows_x64.exe");
        }
        assert_eq!(
            pick_asset(&assets, "nsis").unwrap().name,
            "VisuTeX_0.2.0_x64-setup.exe"
        );
        assert_eq!(
            pick_asset(&assets, "appimage").unwrap().name,
            "VisuTeX_0.2.0_amd64.AppImage"
        );
        assert_eq!(
            pick_asset(&assets, "msi").unwrap().name,
            "VisuTeX_0.2.0_x64_en-US.msi"
        );
        assert_eq!(
            pick_asset(&assets, "deb").unwrap().name,
            "VisuTeX_0.2.0_amd64.deb"
        );
        assert!(pick_asset(&assets, "rpm").is_none(), "keine rpm im Release");
        assert!(pick_asset(&assets, "package").is_none());
    }

    #[test]
    fn download_urls_are_restricted_to_the_repository() {
        let good = "https://github.com/Lama072004/VisuTEX/releases/download/v0.2.0/a.deb";
        assert!(allowed_download(good));
        assert!(allowed_download(
            &good.replace("Lama072004/VisuTEX", "lama072004/visutex")
        ));
        assert!(allowed_download(
            "https://objects.githubusercontent.com/x/y?z=1"
        ));
        assert!(allowed_download(
            "https://release-assets.githubusercontent.com/x"
        ));
        for bad in [
            "https://github.com/fremder/VisuTEX/releases/download/v1/a.deb",
            "https://github.com/Lama072004/VisuTEX/raw/main/a.deb",
            "https://github.com.evil.example/Lama072004/VisuTEX/releases/download/a",
            "https://evil.example/https://github.com/Lama072004/VisuTEX/releases/download/a",
            "https://user@github.com/Lama072004/VisuTEX/releases/download/a",
            "https://github.com:8443/Lama072004/VisuTEX/releases/download/a",
            "http://github.com/Lama072004/VisuTEX/releases/download/a",
            "https://objects.githubusercontent.com.evil.example/x",
            "ftp://github.com/Lama072004/VisuTEX/releases/download/a",
            "kein url",
            "",
        ] {
            assert!(!allowed_download(bad), "{bad}");
        }
        // lokaler Feed nur im Testmodus (Debug-Build der Tests: erlaubt, aber nur mit gesetzter Variable)
        if test_feed().is_none() {
            assert!(!allowed_download("http://127.0.0.1:8080/a.exe"));
        }
        // Weiterleitungen: GitHub-API und Speicher ja, fremde Hosts nein
        assert!(allowed_redirect(
            "https://api.github.com/repositories/1/releases"
        ));
        assert!(allowed_redirect("https://objects.githubusercontent.com/a"));
        assert!(!allowed_redirect("https://example.org/a"));
        assert!(!allowed_redirect("http://api.github.com/a"));
    }

    #[test]
    fn redirect_to_foreign_host_is_rejected() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buffer = [0u8; 1024];
                let _ = stream.read(&mut buffer);
                let _ = stream.write_all(
                    b"HTTP/1.1 302 Found\r\nLocation: https://example.org/boese.exe\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        // 127.0.0.1 ist ohne Testmodus nicht erlaubt -> schon die erste Adresse scheitert;
        // die Weiterleitungs-Richtlinie wird direkt geprüft.
        let result = client(5)
            .unwrap()
            .get(format!("http://127.0.0.1:{port}/a"))
            .send();
        let _ = server.join();
        assert!(
            result.is_err(),
            "Weiterleitung auf fremden Host muss scheitern"
        );
    }

    #[test]
    fn removes_old_installers_but_keeps_log_and_packages() {
        let dir = std::env::temp_dir().join(format!("visutex-reste-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ours = [SETUP_FILE, MSI_FILE, EXTRACTED_FILE, "update-12-0.download"];
        let kept = ["update-msi.log", "visutex_0.2.2_amd64.deb"];
        for name in ours.iter().chain(&kept) {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        // frisch: das Installationsprogramm läuft womöglich noch
        remove_leftovers(&dir);
        assert!(ours.iter().all(|name| dir.join(name).exists()));
        remove_leftovers_older_than(&dir, std::time::Duration::ZERO);
        assert!(ours.iter().all(|name| !dir.join(name).exists()));
        assert!(kept.iter().all(|name| dir.join(name).exists()));
        remove_leftovers(&dir.join("fehlt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn free_name_never_overwrites_and_command_is_quoted() {
        let dir = std::env::temp_dir().join(format!("visutex-pkg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_name(&dir, "a.deb"), dir.join("a.deb"));
        std::fs::write(dir.join("a.deb"), b"1").unwrap();
        assert_eq!(free_name(&dir, "a.deb"), dir.join("a-2.deb"));
        std::fs::write(dir.join("a-2.deb"), b"2").unwrap();
        assert_eq!(free_name(&dir, "a.deb"), dir.join("a-3.deb"));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            install_command(Path::new("/home/u/Downloads/visutex_0.2.0_amd64.deb")),
            "sudo apt install /home/u/Downloads/visutex_0.2.0_amd64.deb"
        );
        assert_eq!(
            install_command(Path::new("/home/o'x/a b.rpm")),
            "sudo dnf install '/home/o'\\''x/a b.rpm'"
        );
    }

    #[test]
    fn installer_scripts_update_and_restart() {
        let exe = Path::new(r"D:\Program Files\VisuTEX\visutex.exe");
        let msi = installer_script(
            Path::new(r"C:\Users\O'Brien\AppData\Local\update\VisuTeX-Update.msi"),
            exe,
        );
        assert!(msi.contains("'msiexec.exe'"));
        assert!(msi.contains("/passive /norestart"));
        assert!(msi.contains("-Verb RunAs -Wait"));
        // Pfad mit Leerzeichen bzw. Apostroph korrekt eingebettet
        assert!(msi.contains(r#"/i "C:\Users\O''Brien\AppData\Local\update\VisuTeX-Update.msi""#));
        // Neustart mit `--neustart` (die alte Instanz ist dann schon beendet)
        assert!(msi.contains(
            "Start-Process -FilePath 'D:\\Program Files\\VisuTEX\\visutex.exe' -ArgumentList '--neustart'"
        ));
        let setup = installer_script(Path::new(r"C:\temp\VisuTeX-Setup.exe"), exe);
        assert!(setup.contains("'/S','/UPDATE'"));
        assert!(!setup.contains("RunAs"));
        // Beide Skripte sind gültiges PowerShell
        #[cfg(windows)]
        for script in [msi, setup] {
            let output = std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "$errors = $null; [System.Management.Automation.Language.Parser]::ParseInput($env:VISUTEX_SKRIPT, [ref]$null, [ref]$errors) | Out-Null; $errors.Count",
                ])
                .env("VISUTEX_SKRIPT", &script)
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).trim(),
                "0",
                "{script}"
            );
        }
    }

    #[test]
    fn checks_github_digest() {
        let sha = hex(&<sha2::Sha256 as sha2::Digest>::digest(b"abc"));
        assert_eq!(
            sha,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(digest_matches(&format!("sha256:{sha}"), &sha));
        assert!(digest_matches(
            &format!("SHA256:{}", sha.to_uppercase()),
            &sha
        ));
        assert!(!digest_matches("sha256:00", &sha));
        assert!(digest_matches("", &sha));
        assert!(!digest_matches(
            "md5:d41d8cd98f00b204e9800998ecf8427e",
            &sha
        ));
        assert!(!digest_matches("sha512:abc", &sha));
    }

    #[test]
    fn extracts_exe_from_portable_zip() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("visutex-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("portable.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        writer
            .start_file("VisuTeX-portable\\licenses\\LICENSE.txt", options)
            .unwrap();
        writer.write_all(b"Lizenz").unwrap();
        // Windows PowerShell 5.1 (Compress-Archive) speichert Pfade mit „\“
        writer
            .start_file("VisuTeX-portable\\VisuTeX.exe", options)
            .unwrap();
        writer.write_all(b"programm").unwrap();
        writer.finish().unwrap();
        let target = dir.join("VisuTeX.neu");
        extract_exe(&archive, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"programm");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
