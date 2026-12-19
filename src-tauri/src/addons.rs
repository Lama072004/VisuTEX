//! Add-on-Verwaltung: Installieren (Add-on-Datei `.vtxaddon`, ZIP oder Ordner), Erstellen,
//! Aktivieren, Entfernen und Exportieren. Ablage: `<App-Daten>/addons/<id>/addon.json`.
//! Mitgelieferte Beispiel-Add-ons liegen in den App-Ressourcen (`addons/`).
//! Anleitung für Add-on-Ersteller: `docs/ADDONS.md`.

use crate::core::addon::{
    check_svg_icon, current_arch, current_os, is_svg_icon, is_valid_id, parse_manifest, substitute,
    validate, AddonManifest, CommandSpec, SettingSpec, Substitutions, MAX_ICON_BYTES,
};
use crate::core::settings::is_safe_relative_path;
use crate::files::write_text_atomic;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

pub const MANIFEST: &str = "addon.json";
/// Dateityp der Add-on-Pakete (ZIP mit `addon.json`). Ein Doppelklick auf die Datei startet
/// VisuTeX und bietet die Installation an – wie Add-in-Dateien bei Office.
pub const PACKAGE_EXTENSION: &str = "vtxaddon";
const STATE_FILE: &str = "addons-state.json";
const MAX_ZIP_SIZE: u64 = 200 * 1024 * 1024;
/// Ordner der Add-on-Daten neben dem Add-on-Ordner: `<App-Daten>/addons-data/<id>/`.
const DATA_FOLDER: &str = "addons-data";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledAddon {
    pub manifest: AddonManifest,
    pub enabled: bool,
    pub builtin: bool,
    pub path: String,
    /// Das Add-on bringt Programmcode mit (`run` im Manifest)
    pub has_code: bool,
    /// Der Code darf laufen. Code-Add-ons sind nach der Installation aus (`enabled` gilt nur für
    /// die deklarativen Teile: Bausteine, Vorlagen, TeX-Dateien).
    pub code_enabled: bool,
    /// Entwicklermodus (Protokollmitschnitt, absolute `command`-Pfade, kein automatischer Neustart)
    pub dev_mode: bool,
    /// Über `VISUTEX_ADDON_DEV` aus einem fremden Ordner geladen (nie löschen)
    pub from_env: bool,
    /// SVG-Symbole: Pfad im Add-on → data:-URL (fehlerhafte Dateien fehlen hier)
    pub icons: BTreeMap<String, String>,
}

/// SVG-Symboldatei prüfen und als data:-URL liefern (Anzeige in der Oberfläche).
pub fn icon_data_url(path: &Path) -> Result<String, String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let bytes = std::fs::read(path)
        .map_err(|error| format!("Das Symbol „{name}“ konnte nicht gelesen werden: {error}"))?;
    icon_data_url_from_bytes(&name, &bytes)
}

/// Geprüftes SVG-Symbol als data:-URL (Bytes aus Datei oder ZIP).
fn icon_data_url_from_bytes(name: &str, bytes: &[u8]) -> Result<String, String> {
    use base64::Engine;
    check_svg_icon(name, bytes)?;
    Ok(format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// SVG-Symbole eines Add-ons laden (fehlerhafte werden ausgelassen).
fn load_icons(root: &Path, manifest: &AddonManifest) -> BTreeMap<String, String> {
    manifest
        .icon_files()
        .into_iter()
        .filter_map(|file| {
            let url = icon_data_url(&root.join(&file)).ok()?;
            Some((file, url))
        })
        .collect()
}

/// Ist `path` eine Add-on-Datei (`.vtxaddon`)?
pub fn is_package(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(PACKAGE_EXTENSION))
}

/// Inhalt eines Add-ons vor der Installation (Sicherheitsabfrage in der Oberfläche).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonPreview {
    pub manifest: AddonManifest,
    pub icons: BTreeMap<String, String>,
    /// Anzahl der Dateien im Add-on (einschließlich `addon.json`)
    pub file_count: usize,
    /// Größe aller Dateien in Bytes (entpackt)
    pub size: u64,
    /// Bereits installierte Version mit derselben ID (wird ersetzt)
    pub installed_version: Option<String>,
    /// Die installierte Fassung ist mitgeliefert (das neue Add-on hat dann Vorrang)
    pub installed_builtin: bool,
    /// Liegt bereits im Add-on-Ordner (Entwicklung: nur prüfen, nicht kopieren)
    pub in_place: bool,
    /// Nur bei Add-ons mit Programmcode: was ausgeführt würde (Warnung im Installationsdialog)
    pub code: Option<CodePreview>,
}

/// Benötigte Laufzeit (`requires`) mit Ergebnis der PATH-Suche (nur Dateisystem-Nachsehen,
/// es wird nichts gestartet).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequirementPreview {
    pub name: String,
    pub command: String,
    pub hint: String,
    pub found: bool,
}

/// Unterschiede zur installierten Fassung bei einem Update (Warnung erneut zeigen).
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeChanges {
    /// Die installierte Fassung hatte Code
    pub previous_had_code: bool,
    pub command_changed: bool,
    pub new_commands: Vec<String>,
    pub new_events: Vec<String>,
}

/// Was ein Code-Add-on ausführen würde – gelesen aus dem Manifest und der Dateiliste; beim
/// Prüfen wird nichts ausgeführt und nichts entpackt.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodePreview {
    pub api_version: String,
    /// `onActivate` oder `onCommand`
    pub start: String,
    /// `addon` oder `data`
    pub cwd: String,
    /// Plattformen, für die das Add-on einen Start mitbringt (Schlüssel aus `run`)
    pub platforms: Vec<String>,
    /// Läuft das Add-on auf diesem Rechner?
    pub this_platform: bool,
    /// Startbefehl dieser Plattform im Klartext (leer, wenn sie nicht unterstützt wird)
    pub command: String,
    pub requires: Vec<RequirementPreview>,
    pub commands: Vec<CommandSpec>,
    pub events: Vec<String>,
    pub settings: Vec<SettingSpec>,
    /// Dateien im Add-on mit Ausführungsrecht (aus dem ZIP bzw. Ordner) und die Startdateien
    pub executables: Vec<String>,
    /// Nur bei Update einer installierten Fassung
    pub changes: Option<CodeChanges>,
}

/// Add-on im Add-on-Ordner, das nicht geladen werden kann (Hinweis für Ersteller).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonProblem {
    pub folder: String,
    pub error: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AddonState {
    disabled: BTreeSet<String>,
    /// Mitgelieferte Add-ons sind standardmäßig aus und werden hier eingeschaltet.
    enabled: BTreeSet<String>,
    /// Code-Add-ons laufen nur, wenn sie hier stehen (nach der Installation: nie).
    code_enabled: BTreeSet<String>,
    /// Entwicklermodus je Code-Add-on (Plan R1 A.5.4).
    dev_mode: BTreeSet<String>,
}

pub struct AddonDirs {
    /// Vom Nutzer installierte Add-ons (App-Datenordner).
    pub user: PathBuf,
    /// Mitgelieferte Add-ons (Ressourcen, schreibgeschützt).
    pub builtin: Option<PathBuf>,
}

impl AddonDirs {
    fn state_path(&self) -> PathBuf {
        self.user.join(STATE_FILE)
    }

    fn state(&self) -> AddonState {
        std::fs::read_to_string(self.state_path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn save_state(&self, state: &AddonState) -> Result<(), String> {
        let text = serde_json::to_string_pretty(state).map_err(|error| error.to_string())?;
        write_text_atomic(&self.state_path(), &text)
    }

    fn scan(dir: &Path, builtin: bool, state: &AddonState, result: &mut Vec<InstalledAddon>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut folders: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.join(MANIFEST).is_file())
            .collect();
        folders.sort();
        for folder in folders {
            // Nur vollständige Add-ons laden; fehlerhafte nennt `problems()` mit Ursache
            let Ok(manifest) = read_manifest(&folder) else {
                continue;
            };
            if check_files_exist(&folder, &manifest).is_err() {
                continue;
            }
            if result.iter().any(|known| known.manifest.id == manifest.id) {
                continue; // Nutzer-Add-on mit gleicher ID hat Vorrang.
            }
            result.push(InstalledAddon {
                enabled: if builtin {
                    state.enabled.contains(&manifest.id)
                } else {
                    !state.disabled.contains(&manifest.id)
                },
                icons: load_icons(&folder, &manifest),
                has_code: manifest.has_code(),
                code_enabled: manifest.has_code() && state.code_enabled.contains(&manifest.id),
                dev_mode: manifest.has_code() && state.dev_mode.contains(&manifest.id),
                manifest,
                builtin,
                from_env: false,
                path: folder.display().to_string(),
            });
        }
    }

    /// Entwicklung: das Add-on aus dem Ordner, den der Nutzer selbst in `VISUTEX_ADDON_DEV` nennt. Es läuft
    /// im Entwicklermodus und hat Vorrang vor einem installierten Add-on gleicher ID.
    fn load_dev(folder: &Path, state: &AddonState, result: &mut Vec<InstalledAddon>) {
        let Ok(folder) = std::fs::canonicalize(folder) else {
            return;
        };
        let Ok(manifest) = read_manifest(&folder) else {
            return;
        };
        if check_files_exist(&folder, &manifest).is_err() {
            return;
        }
        let enabled = !state.disabled.contains(&manifest.id);
        result.push(InstalledAddon {
            enabled,
            icons: load_icons(&folder, &manifest),
            has_code: manifest.has_code(),
            code_enabled: enabled && manifest.has_code(),
            dev_mode: manifest.has_code(),
            manifest,
            builtin: false,
            from_env: true,
            path: folder.display().to_string(),
        });
    }

    pub fn list(&self) -> Vec<InstalledAddon> {
        let dev = std::env::var_os("VISUTEX_ADDON_DEV")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        self.list_with(dev.as_deref())
    }

    fn list_with(&self, dev: Option<&Path>) -> Vec<InstalledAddon> {
        let state = self.state();
        let mut result = Vec::new();
        if let Some(folder) = dev {
            Self::load_dev(folder, &state, &mut result);
        }
        Self::scan(&self.user, false, &state, &mut result);
        if let Some(builtin) = &self.builtin {
            Self::scan(builtin, true, &state, &mut result);
        }
        result
    }

    pub fn enabled(&self) -> Vec<InstalledAddon> {
        self.list()
            .into_iter()
            .filter(|addon| addon.enabled)
            .collect()
    }

    pub fn find(&self, id: &str) -> Result<InstalledAddon, String> {
        self.list()
            .into_iter()
            .find(|addon| addon.manifest.id == id)
            .ok_or_else(|| format!("Add-on „{id}“ ist nicht installiert."))
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        self.find(id)?;
        let mut state = self.state();
        if enabled {
            state.disabled.remove(id);
            state.enabled.insert(id.to_string());
        } else {
            state.disabled.insert(id.to_string());
            state.enabled.remove(id);
        }
        self.save_state(&state)
    }

    /// Code des Add-ons erlauben bzw. sperren (Schalter „Aktiv“ in der Verwaltung). Code-Add-ons
    /// sind nach der Installation aus; die deklarativen Teile folgen `set_enabled`.
    pub fn set_code_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        let addon = self.find(id)?;
        if !addon.has_code {
            return Err(format!(
                "Das Add-on „{}“ enthält keinen Programmcode.",
                addon.manifest.name
            ));
        }
        if enabled
            && addon
                .manifest
                .resolve_run(&current_os(), &current_arch())
                .is_none()
        {
            return Err("Nicht für diese Plattform verfügbar.".into());
        }
        let mut state = self.state();
        if enabled {
            state.code_enabled.insert(id.to_string());
        } else {
            state.code_enabled.remove(id);
        }
        self.save_state(&state)
    }

    /// Entwicklermodus eines Code-Add-ons ein-/ausschalten (nur gespeichert; wirksam beim nächsten Start).
    pub fn set_dev_mode(&self, id: &str, enabled: bool) -> Result<(), String> {
        let addon = self.find(id)?;
        if !addon.has_code {
            return Err(format!(
                "Das Add-on „{}“ enthält keinen Programmcode.",
                addon.manifest.name
            ));
        }
        let mut state = self.state();
        let changed = if enabled {
            state.dev_mode.insert(id.to_string())
        } else {
            state.dev_mode.remove(id)
        };
        if changed {
            self.save_state(&state)?;
        }
        Ok(())
    }

    /// Ordner mit den Einstellungen und Daten eines Add-ons: `<App-Daten>/addons-data/<id>/`.
    /// Er liegt neben, nicht im Add-on-Ordner und bleibt bei Updates erhalten.
    pub fn data_dir(&self, id: &str) -> Result<PathBuf, String> {
        if !is_valid_id(id) {
            return Err("Ungültige Add-on-ID.".into());
        }
        let root = match self.user.parent() {
            Some(parent) => parent.join(DATA_FOLDER),
            None => self.user.join(format!(".{DATA_FOLDER}")),
        };
        Ok(root.join(id))
    }

    /// Entfernt das Add-on; Einstellungen und Daten (`addons-data/<id>/`) nur mit `delete_data`
    /// (Vorgabe der Oberfläche: nein). Gelöscht wird nie etwas außerhalb dieser beiden Ordner.
    pub fn remove_with_data(&self, id: &str, delete_data: bool) -> Result<(), String> {
        let addon = self.find(id)?;
        if addon.builtin {
            return Err("Mitgelieferte Add-ons können nur deaktiviert werden.".into());
        }
        if addon.from_env {
            return Err("Dieses Add-on wird über VISUTEX_ADDON_DEV geladen. VisuTeX löscht seinen Ordner nie.".into());
        }
        let path = PathBuf::from(&addon.path);
        if !path.starts_with(&self.user) {
            return Err("Add-on liegt außerhalb des Add-on-Ordners.".into());
        }
        stop_before_remove(id);
        // Erst beiseite (versteckt) umbenennen, dann löschen: scheitert das Löschen halb, ist das
        // Add-on trotzdem vollständig weg statt halb vorhanden; scheitert das Umbenennen, bleibt alles.
        let trash = hidden_sibling(&path, "entfernt");
        let _ = std::fs::remove_dir_all(&trash);
        match rename_retrying(&path, &trash) {
            Ok(()) => {
                let _ = std::fs::remove_dir_all(&trash);
            }
            // Kein Umbenennen möglich (umgeleiteter Profilordner): direkt löschen wie bisher
            Err(error) if is_cross_device(&error) => std::fs::remove_dir_all(&path)
                .map_err(|error| format!("Add-on konnte nicht entfernt werden: {error}"))?,
            Err(error) => return Err(format!("Add-on konnte nicht entfernt werden: {error}")),
        }
        let mut state = self.state();
        let had_code = state.code_enabled.remove(id);
        if state.dev_mode.remove(id) || had_code {
            self.save_state(&state)?;
        }
        if delete_data {
            let data = self.data_dir(id)?;
            if data.is_dir() {
                std::fs::remove_dir_all(&data).map_err(|error| {
                    format!("Die Daten des Add-ons konnten nicht gelöscht werden: {error}")
                })?;
            }
        }
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.remove_with_data(id, false)
    }

    /// Vor dem Ersetzen eines vorhandenen Add-ons: laufenden Code beenden (Windows sperrt eine
    /// laufende EXE). Ein neues Add-on (kein Zielordner) startet nie von selbst – ein Rest in
    /// der Zustandsliste (z. B. nach manuellem Löschen des Ordners) wird entfernt.
    fn before_replace(&self, id: &str, target: &Path) -> Result<(), String> {
        if target.exists() {
            stop_before_update(id);
            return Ok(());
        }
        let mut state = self.state();
        if state.code_enabled.remove(id) {
            self.save_state(&state)?;
        }
        Ok(())
    }

    /// Präambelzeilen aller aktivierten Add-ons.
    pub fn preamble(&self) -> Vec<String> {
        self.enabled()
            .into_iter()
            .flat_map(|addon| addon.manifest.preamble)
            .collect()
    }

    /// Ordner mit TeX-Dateien aktivierter Add-ons (Tectonic-Suchpfade).
    pub fn search_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = Vec::new();
        for addon in self.enabled() {
            let root = PathBuf::from(&addon.path);
            for file in &addon.manifest.tex_files {
                if let Some(parent) = root.join(file).parent() {
                    let parent = parent.to_path_buf();
                    if parent.is_dir() && !paths.contains(&parent) {
                        paths.push(parent);
                    }
                }
            }
        }
        paths
    }

    /// TeX-Dateien aktivierter Add-ons (für den .tex-Export: werden mitkopiert).
    pub fn tex_files(&self) -> Vec<PathBuf> {
        self.enabled()
            .into_iter()
            .flat_map(|addon| {
                let root = PathBuf::from(&addon.path);
                addon
                    .manifest
                    .tex_files
                    .into_iter()
                    .map(move |file| root.join(file))
            })
            .filter(|path| path.is_file())
            .collect()
    }

    fn target_for(&self, id: &str) -> PathBuf {
        self.user.join(id)
    }

    /// Liegt `folder` im Add-on-Ordner des Nutzers (dort entwickelte Add-ons)?
    fn is_in_user_dir(&self, folder: &Path) -> bool {
        let canonical = |path: &Path| std::fs::canonicalize(path).unwrap_or(path.to_path_buf());
        canonical(folder).starts_with(canonical(&self.user))
    }

    /// Ordner, Datei `addon.json` oder Add-on-Datei/ZIP installieren.
    pub fn install(&self, path: &Path) -> Result<AddonManifest, String> {
        match addon_folder(path) {
            Some(folder) => self.install_folder(&folder),
            None => self.install_zip(path),
        }
    }

    /// Prüft ein Add-on (Datei, ZIP oder Ordner) vollständig, ohne es zu installieren. Ein ZIP
    /// wird dabei nur gelesen, nicht entpackt; es wird nichts ausgeführt.
    pub fn inspect(&self, path: &Path) -> Result<AddonPreview, String> {
        let (manifest, files, icons, in_place) = match addon_folder(path) {
            Some(folder) => {
                let manifest = read_manifest(&folder)?;
                check_files_exist(&folder, &manifest)?;
                let files = folder_files(&folder)?;
                let icons = load_icons(&folder, &manifest);
                let in_place = self.is_in_user_dir(&folder);
                (manifest, files, icons, in_place)
            }
            None => {
                let (manifest, files, icons) = inspect_zip(path)?;
                (manifest, files, icons, false)
            }
        };
        let installed = self.find(&manifest.id).ok();
        let (file_count, size) = file_stats(&files);
        let code = code_preview(&manifest, &files, installed.as_ref());
        Ok(AddonPreview {
            icons,
            file_count,
            size,
            installed_version: installed
                .as_ref()
                .map(|addon| addon.manifest.version.clone()),
            installed_builtin: installed.as_ref().is_some_and(|addon| addon.builtin),
            in_place,
            code,
            manifest,
        })
    }

    /// Ordner im Add-on-Ordner, die nicht geladen werden können – mit Ursache.
    pub fn problems(&self) -> Vec<AddonProblem> {
        let Ok(entries) = std::fs::read_dir(&self.user) else {
            return Vec::new();
        };
        let mut folders: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir() && !is_hidden(path))
            .collect();
        folders.sort();
        folders
            .into_iter()
            .filter_map(|folder| {
                let error = if folder.join(MANIFEST).is_file() {
                    read_manifest(&folder)
                        .and_then(|manifest| check_files_exist(&folder, &manifest))
                        .err()?
                } else {
                    "Der Ordner enthält keine addon.json.".to_string()
                };
                Some(AddonProblem {
                    folder: folder.display().to_string(),
                    error,
                })
            })
            .collect()
    }

    /// Installiert aus einem Ordner mit `addon.json`.
    pub fn install_folder(&self, source: &Path) -> Result<AddonManifest, String> {
        let _install = lock_install();
        let manifest = read_manifest(source)?;
        check_files_exist(source, &manifest)?;
        // Schon im Add-on-Ordner (dort entwickelt): nur prüfen – nie sich selbst überschreiben
        if self.is_in_user_dir(source) {
            return Ok(manifest);
        }
        let target = self.target_for(&manifest.id);
        self.before_replace(&manifest.id, &target)?;
        replace_dir(&target, || copy_dir(source, &target, false))?;
        apply_command_permissions(&target, &manifest);
        Ok(manifest)
    }

    /// Installiert aus einer Add-on-Datei (`.vtxaddon`) bzw. ZIP-Datei (Manifest im Wurzelordner
    /// oder in genau einem Unterordner). Entpackt wird in einen Zwischenordner; erst wenn alles
    /// geprüft ist, ersetzt er eine vorhandene Version.
    pub fn install_zip(&self, zip_path: &Path) -> Result<AddonManifest, String> {
        let _install = lock_install();
        std::fs::create_dir_all(&self.user)
            .map_err(|error| format!("Add-on-Ordner konnte nicht angelegt werden: {error}"))?;
        // Eindeutiger Zwischenordner: auch bei zwei Installationen derselben App-Instanz (Review 2, N8)
        static STAGING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let staging = self.user.join(format!(
            ".installation-{}-{}",
            std::process::id(),
            STAGING.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let manifest = unpack_zip(zip_path, &staging)?;
        let result = check_files_exist(&staging, &manifest).and_then(|_| {
            let target = self.target_for(&manifest.id);
            self.before_replace(&manifest.id, &target)?;
            // Umbenennen; wo das Dateisystem es ablehnt, kopieren (Zwischenordner wird danach entfernt)
            replace_dir(&target, || {
                std::fs::rename(&staging, &target)
                    .or_else(|_| copy_dir(&staging, &target, true))
                    .map_err(|error| format!("Add-on konnte nicht installiert werden: {error}"))
            })
        });
        let _ = std::fs::remove_dir_all(&staging);
        result.map(|_| manifest)
    }

    /// Räumt beim Start liegengebliebene versteckte Ordner auf (Absturz oder Stromausfall mitten in
    /// Installieren/Aktualisieren/Entfernen; Review 2, M3): `.installation-*` und `.entfernt-*` werden
    /// gelöscht; `.alt-<pid>-<id>` (die vorige Version) kommt zurück, wenn `<id>` fehlt bzw. unvollständig ist
    /// (keine `addon.json`), sonst wird sie gelöscht. Nur einmal beim Start aufrufen (kein anderer Vorgang
    /// legt dann gerade solche Ordner an). Gibt die wiederhergestellten IDs zurück.
    pub fn recover_leftovers(&self) -> Vec<String> {
        let mut restored = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.user) else {
            return restored;
        };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if name.starts_with(".installation-") || name.starts_with(".entfernt-") {
                let _ = std::fs::remove_dir_all(&path);
            } else if let Some(rest) = name.strip_prefix(".alt-") {
                let id = rest.split_once('-').map(|(_, id)| id).unwrap_or_default();
                if !is_valid_id(id) {
                    continue;
                }
                let target = self.target_for(id);
                if target.join(MANIFEST).is_file() {
                    let _ = std::fs::remove_dir_all(&path);
                } else {
                    let _ = std::fs::remove_dir_all(&target);
                    let back = std::fs::rename(&path, &target).is_ok()
                        || (copy_dir(&path, &target, true).is_ok()
                            && std::fs::remove_dir_all(&path).is_ok());
                    if back {
                        restored.push(id.to_string());
                    }
                }
            }
        }
        restored
    }

    /// Erstellt bzw. aktualisiert ein eigenes Add-on (Add-on-Editor).
    /// `new_files`: (Quelldatei, Zielpfad relativ zum Add-on) – werden kopiert.
    pub fn save_custom(
        &self,
        manifest: AddonManifest,
        new_files: &[(PathBuf, String)],
    ) -> Result<AddonManifest, String> {
        if let Ok(existing) = self.find(&manifest.id) {
            if existing.builtin {
                return Err("Mitgelieferte Add-ons können nicht überschrieben werden – bitte eine andere ID wählen.".into());
            }
        }
        // Erst alles prüfen, dann schreiben – ein abgelehntes Add-on hinterlässt keinen Ordner
        validate(manifest.clone())?;
        for (source, relative) in new_files {
            let relative = relative.replace('\\', "/");
            if !is_safe_relative_path(&relative) {
                return Err(format!("Unzulässiger Zielpfad „{relative}“."));
            }
            if is_svg_icon(&relative) {
                icon_data_url(source)?;
            }
        }
        let target = self.target_for(&manifest.id);
        let existed = target.exists();
        let result = self.write_custom(manifest, new_files, &target);
        if result.is_err() && !existed {
            let _ = std::fs::remove_dir_all(&target);
        }
        result
    }

    fn write_custom(
        &self,
        manifest: AddonManifest,
        new_files: &[(PathBuf, String)],
        target: &Path,
    ) -> Result<AddonManifest, String> {
        let mut manifest = manifest;
        std::fs::create_dir_all(target)
            .map_err(|error| format!("Add-on-Ordner konnte nicht angelegt werden: {error}"))?;
        for (source, relative) in new_files {
            let relative = relative.replace('\\', "/");
            let destination = target.join(&relative);
            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            std::fs::copy(source, &destination).map_err(|error| {
                format!(
                    "„{}“ konnte nicht kopiert werden: {error}",
                    source.display()
                )
            })?;
            // SVG-Symbole werden über `icon` angesprochen, nicht als TeX-Datei
            if !is_svg_icon(&relative) && !manifest.tex_files.contains(&relative) {
                manifest.tex_files.push(relative);
            }
        }
        let manifest = validate(manifest)?;
        check_files_exist(target, &manifest)?;
        let text = serde_json::to_string_pretty(&manifest).map_err(|error| error.to_string())?;
        write_text_atomic(&target.join(MANIFEST), &text)?;
        Ok(manifest)
    }

    /// Exportiert ein Add-on als Add-on-Datei (`.vtxaddon`, ZIP-Format) zum Weitergeben.
    pub fn export_zip(&self, id: &str, target: &Path) -> Result<(), String> {
        let addon = self.find(id)?;
        let root = PathBuf::from(&addon.path);
        let file = std::fs::File::create(target)
            .map_err(|error| format!("ZIP-Datei konnte nicht erstellt werden: {error}"))?;
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let start_files = command_files(&addon.manifest);
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            let entries = std::fs::read_dir(&dir).map_err(|error| error.to_string())?;
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                if is_hidden(&path) {
                    continue;
                }
                let meta = std::fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
                if meta.file_type().is_symlink() {
                    continue; // Verknüpfungen gehören nicht in eine Add-on-Datei
                }
                if meta.is_dir() {
                    stack.push(path);
                    continue;
                }
                let relative = path
                    .strip_prefix(&root)
                    .map_err(|error| error.to_string())?
                    .to_string_lossy()
                    .replace('\\', "/");
                // Ausführungsrecht mit speichern (nur 0o755/0o644, nie Setuid …); unter Windows
                // gibt es keine Unix-Rechte – dort gelten die Startdateien als ausführbar.
                let mode = match file_mode(&meta) {
                    Some(mode) => safe_unix_mode(mode),
                    None if start_files.contains(&relative) => 0o755,
                    None => 0o644,
                };
                writer
                    .start_file(format!("{id}/{relative}"), options.unix_permissions(mode))
                    .map_err(|error| error.to_string())?;
                let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
                writer
                    .write_all(&bytes)
                    .map_err(|error| error.to_string())?;
            }
        }
        writer.finish().map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Projektvorlage eines Add-ons (Inhalt der `.visutex`-Datei).
    pub fn template(&self, addon_id: &str, template_id: &str) -> Result<String, String> {
        let addon = self.find(addon_id)?;
        let template = addon
            .manifest
            .templates
            .iter()
            .find(|template| template.id == template_id)
            .ok_or_else(|| format!("Vorlage „{template_id}“ nicht gefunden."))?;
        std::fs::read_to_string(PathBuf::from(&addon.path).join(&template.file))
            .map_err(|error| format!("Vorlage konnte nicht gelesen werden: {error}"))
    }
}

/// Ordner eines Add-ons, falls `path` ein Ordner oder dessen `addon.json` ist (sonst Datei/ZIP).
fn addon_folder(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        Some(path.to_path_buf())
    } else if path.file_name().is_some_and(|name| name == MANIFEST) {
        path.parent().map(Path::to_path_buf)
    } else {
        None
    }
}

fn read_manifest(folder: &Path) -> Result<AddonManifest, String> {
    let text = std::fs::read_to_string(folder.join(MANIFEST))
        .map_err(|_| "Im gewählten Ordner fehlt die Datei addon.json.".to_string())?;
    parse_manifest(&text)
}

/// Versteckte Dateien und Ordner (`.git`, `.DS_Store` …) gehören nicht ins Add-on.
fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

/// Datei eines Add-ons (Ordner oder ZIP) für Vorschau und Statistik.
#[derive(Clone, Debug)]
struct FileInfo {
    /// Pfad relativ zum Add-on mit `/`
    relative: String,
    size: u64,
    /// Unix-Rechte (nur wo vorhanden: ZIP mit Unix-Rechten, Ordner unter Unix)
    mode: Option<u32>,
}

fn is_hidden_relative(relative: &str) -> bool {
    relative.split('/').any(|part| part.starts_with('.'))
}

/// Anzahl und Gesamtgröße der Dateien (ohne versteckte).
fn file_stats(files: &[FileInfo]) -> (usize, u64) {
    files
        .iter()
        .filter(|file| !is_hidden_relative(&file.relative))
        .fold((0, 0), |(count, size), file| (count + 1, size + file.size))
}

/// Dateien eines Ordners (ohne versteckte). Verknüpfungen (Symlinks) sind nicht erlaubt.
fn folder_files(root: &Path) -> Result<Vec<FileInfo>, String> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|error| error.to_string())?;
        for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
            if is_hidden(&path) {
                continue;
            }
            let meta = std::fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
            let relative = path
                .strip_prefix(root)
                .map_err(|error| error.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "Das Add-on enthält eine Verknüpfung („{relative}“) – das ist nicht erlaubt."
                ));
            }
            if meta.is_dir() {
                stack.push(path);
            } else {
                files.push(FileInfo {
                    relative,
                    size: meta.len(),
                    mode: file_mode(&meta),
                });
            }
        }
    }
    Ok(files)
}

/// Unix-Rechte einer Datei (nur unter Unix).
#[cfg(unix)]
fn file_mode(meta: &std::fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(meta.permissions().mode())
}

#[cfg(not(unix))]
fn file_mode(_meta: &std::fs::Metadata) -> Option<u32> {
    None
}

/// Rechte, die aus einem ZIP oder Ordner übernommen werden: nur das Ausführungsbit, maskiert
/// auf `0o755` bzw. `0o644` – nie Setuid, Setgid, Sticky oder Schreibrechte für andere.
pub fn safe_unix_mode(mode: u32) -> u32 {
    if mode & 0o111 != 0 {
        0o755
    } else {
        0o644
    }
}

/// Lehnt Verknüpfungen, Geräte-/Pipe-Einträge und Setuid/Setgid/Sticky im ZIP ab.
fn check_zip_mode(name: &str, mode: u32) -> Result<(), String> {
    match mode & 0o170000 {
        0 | 0o100000 | 0o040000 => {}
        0o120000 => {
            return Err(format!(
                "Die Add-on-Datei enthält eine Verknüpfung („{name}“) – das ist nicht erlaubt."
            ))
        }
        _ => {
            return Err(format!(
                "Die Add-on-Datei enthält einen unzulässigen Eintrag („{name}“)."
            ))
        }
    }
    if mode & 0o7000 != 0 {
        return Err(format!(
            "Die Add-on-Datei enthält „{name}“ mit Setuid-, Setgid- oder Sticky-Recht – das ist nicht erlaubt."
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|error| format!("Dateirechte konnten nicht gesetzt werden: {error}"))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<(), String> {
    Ok(())
}

/// Startdateien aus `run.*.command` (Pfade im Add-on; mit und ohne `.exe`).
fn command_files(manifest: &AddonManifest) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    if let Some(run) = &manifest.run {
        for platform in run.platforms.values() {
            if !platform.command.replace("${exe}", "").contains('/') {
                continue; // Programmname aus PATH
            }
            for candidate in [
                platform.command.replace("${exe}", ""),
                platform.command.replace("${exe}", ".exe"),
            ] {
                if !files.contains(&candidate) {
                    files.push(candidate);
                }
            }
        }
    }
    files
}

/// Startdateien im entpackten Add-on auf `0o755` setzen (ZIP-Werkzeuge unter Windows speichern
/// keine Unix-Rechte). Unter Windows ohne Wirkung.
fn apply_command_permissions(root: &Path, manifest: &AddonManifest) {
    for relative in command_files(manifest) {
        let path = root.join(&relative);
        if path.is_file() {
            let _ = set_mode(&path, 0o755);
        }
    }
}

/// Hook (AD-4): laufenden Code eines Add-ons beenden, bevor seine Dateien ersetzt werden
/// (Windows sperrt eine laufende EXE). Kehrt erst nach dem Prozessende zurück; der Neustart folgt
/// nach der Installation (`addon_runtime::app::after_install`). Ohne Laufzeit (Unit-Tests) wirkungslos.
/// Versteckter Nachbarordner (`.<art>-<pid>-<name>`) – wird von der Add-on-Liste übergangen.
fn hidden_sibling(path: &Path, kind: &str) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!(".{kind}-{}-{name}", std::process::id()))
}

/// Lehnt das Dateisystem das Umbenennen grundsätzlich ab (anderes Laufwerk; so auch umgeleitete bzw.
/// virtualisierte Profilordner, die selbst innerhalb eines Ordners kein Umbenennen erlauben)?
fn is_cross_device(error: &std::io::Error) -> bool {
    match error.raw_os_error() {
        Some(17) => cfg!(windows), // ERROR_NOT_SAME_DEVICE
        Some(18) => cfg!(unix),    // EXDEV
        _ => false,
    }
}

/// Umbenennen mit kurzen Wiederholungen: unter Windows halten gerade beendete Add-on-Prozesse
/// (Job-Objekt) ihre Dateien noch einige Millisekunden offen. „Anderes Laufwerk“ wird nicht wiederholt.
fn rename_retrying(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last = None;
    for attempt in 0..30 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound || is_cross_device(&error) =>
            {
                return Err(error)
            }
            Err(error) => {
                last = Some(error);
                if attempt < 29 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("Umbenennen fehlgeschlagen")))
}

/// Höchstens eine Installation zugleich (Zwischenordner, Ersetzen eines Add-ons; Review 2, N8).
fn lock_install() -> std::sync::MutexGuard<'static, ()> {
    static INSTALL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    INSTALL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Wie wurde die alte Version beiseite gelegt?
enum Backup {
    None,
    Renamed,
    Copied,
}

/// Ersetzt den Ordner `target` ohne Zwischenzustand: die alte Version wird beiseite gelegt
/// (`.alt-<pid>-<id>`, umbenannt bzw. – wo das Dateisystem kein Umbenennen erlaubt – kopiert), `put`
/// legt die neue an; danach wird die alte gelöscht. Scheitert `put`, kommt die alte Version zurück
/// (Plan R1 A.5.1/D.3 Punkt 4).
fn replace_dir(target: &Path, put: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let backup = hidden_sibling(target, "alt");
    let _ = std::fs::remove_dir_all(&backup);
    let failed = |error: &dyn std::fmt::Display| {
        format!("Vorhandene Version konnte nicht ersetzt werden: {error}")
    };
    let kept = if !target.exists() {
        Backup::None
    } else {
        match rename_retrying(target, &backup) {
            Ok(()) => Backup::Renamed,
            Err(error) if is_cross_device(&error) => {
                copy_dir(target, &backup, true).map_err(|error| {
                    let _ = std::fs::remove_dir_all(&backup);
                    failed(&error)
                })?;
                if let Err(error) = std::fs::remove_dir_all(target) {
                    // Teilweise gelöscht: aus der Kopie wiederherstellen; die Kopie nur löschen, wenn das
                    // gelang – sonst bleibt sie für `recover_leftovers` liegen (Review 2, M3)
                    if copy_dir(&backup, target, true).is_ok() {
                        let _ = std::fs::remove_dir_all(&backup);
                    }
                    return Err(failed(&error));
                }
                Backup::Copied
            }
            Err(error) => return Err(failed(&error)),
        }
    };
    match put() {
        Ok(()) => {
            let _ = std::fs::remove_dir_all(&backup);
            Ok(())
        }
        Err(error) => {
            let _ = std::fs::remove_dir_all(target);
            match kept {
                Backup::None => {}
                Backup::Renamed => {
                    // Mit Wiederholungen (Windows hält Dateien kurz offen); gelingt es nicht, aus der
                    // Sicherung kopieren. Die Sicherung bleibt, bis die alte Version wirklich zurück ist.
                    if rename_retrying(&backup, target).is_err()
                        && copy_dir(&backup, target, true).is_ok()
                    {
                        let _ = std::fs::remove_dir_all(&backup);
                    }
                }
                Backup::Copied => {
                    if copy_dir(&backup, target, true).is_ok() {
                        let _ = std::fs::remove_dir_all(&backup);
                    }
                }
            }
            Err(error)
        }
    }
}

pub fn stop_before_update(id: &str) {
    crate::addon_runtime::app::stop_for_update(id);
}

/// Hook (AD-4): wie [`stop_before_update`], vor dem Entfernen eines Add-ons (Prozess beenden und
/// aus dem Supervisor entfernen).
pub fn stop_before_remove(id: &str) {
    crate::addon_runtime::app::stop_for_remove(id);
}

/// Gibt es das Programm? Dieselbe Suche wie beim Start (`resolve_program`: `PATH`, unter Windows
/// nur `.exe`/`.com`, `.bat`/`.cmd` gelten als nicht startbar) – nur ein Dateisystem-Nachsehen, es
/// wird nichts gestartet.
fn program_in_path(name: &str) -> bool {
    // Nur bloße Programmnamen (ein Pfad wäre relativ zum noch nicht entpackten Add-on).
    !name.contains(['/', '\\'])
        && crate::addon_runtime::process::resolve_program(name, Path::new(""), false).is_ok()
}

/// Startbefehl im Klartext für die Anzeige im Installationsdialog.
fn display_command(command: &str, args: &[String]) -> String {
    let values = Substitutions::for_current("<Add-on-Ordner>", "<Daten-Ordner>");
    let program = substitute(command, &values);
    let program = if program.contains('/') {
        format!("<Add-on-Ordner>/{program}")
    } else {
        program
    };
    std::iter::once(program)
        .chain(args.iter().map(|arg| {
            let arg = substitute(arg, &values);
            if arg.contains(char::is_whitespace) {
                format!("\"{arg}\"")
            } else {
                arg
            }
        }))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Vorschau des Codes eines Add-ons (nur bei `run`) samt Unterschieden zur installierten Fassung.
fn code_preview(
    manifest: &AddonManifest,
    files: &[FileInfo],
    installed: Option<&InstalledAddon>,
) -> Option<CodePreview> {
    let run = manifest.run.as_ref()?;
    let (os, arch) = (current_os(), current_arch());
    let platform = run.resolve(&os, &arch);
    let command = platform
        .map(|platform| display_command(&platform.command, &platform.args))
        .unwrap_or_default();
    let requires = manifest
        .requires
        .iter()
        .map(|requirement| {
            let specific = if os == "windows" {
                &requirement.windows_command
            } else {
                &requirement.linux_command
            };
            let program = if specific.is_empty() {
                &requirement.command
            } else {
                specific
            };
            RequirementPreview {
                name: requirement.name.clone(),
                command: program.clone(),
                hint: requirement.hint.clone(),
                found: program_in_path(program),
            }
        })
        .collect();
    let mut executables: Vec<String> = files
        .iter()
        .filter(|file| file.mode.is_some_and(|mode| mode & 0o111 != 0))
        .map(|file| file.relative.clone())
        .collect();
    for start in command_files(manifest) {
        if files.iter().any(|file| file.relative == start) {
            executables.push(start);
        }
    }
    executables.sort();
    executables.dedup();
    let changes = installed.map(|installed| {
        let previous = &installed.manifest;
        let previous_command = previous
            .resolve_run(&os, &arch)
            .map(|run| (run.command.clone(), run.args.clone()));
        let new_command = platform.map(|run| (run.command.clone(), run.args.clone()));
        CodeChanges {
            previous_had_code: previous.has_code(),
            command_changed: previous_command != new_command,
            new_commands: manifest
                .commands
                .iter()
                .filter(|command| !previous.commands.iter().any(|old| old.id == command.id))
                .map(|command| command.id.clone())
                .collect(),
            new_events: manifest
                .events
                .iter()
                .filter(|event| !previous.events.contains(event))
                .cloned()
                .collect(),
        }
    });
    Some(CodePreview {
        api_version: manifest.api_version.clone(),
        start: run.start.clone(),
        cwd: run.cwd.clone(),
        platforms: run.platforms.keys().cloned().collect(),
        this_platform: platform.is_some(),
        command,
        requires,
        commands: manifest.commands.clone(),
        events: manifest.events.clone(),
        settings: manifest.settings.clone(),
        executables,
        changes,
    })
}

/// Inhalt einer Add-on-Datei nach der Prüfung: Dateiliste (Index im ZIP) und Manifest.
struct ZipIndex {
    manifest: AddonManifest,
    files: Vec<(usize, FileInfo)>,
}

/// Liest Manifest und Dateiliste eines ZIP, ohne etwas zu entpacken, und lehnt gefährliche
/// Einträge ab: Pfade mit `..`, absolute oder mit `\`, Verknüpfungen, Setuid/Setgid/Sticky.
fn index_zip(archive: &mut zip::ZipArchive<std::fs::File>) -> Result<ZipIndex, String> {
    let names: Vec<String> = archive.file_names().map(str::to_string).collect();
    let manifest_name = names
        .iter()
        .filter(|name| name.rsplit('/').next() == Some(MANIFEST))
        .min_by_key(|name| name.matches('/').count())
        .cloned()
        .ok_or("Die Add-on-Datei enthält keine addon.json.")?;
    if manifest_name.matches('/').count() > 1 {
        return Err(
            "addon.json muss im Wurzelordner der Add-on-Datei oder in genau einem Unterordner liegen."
                .into(),
        );
    }
    let prefix = manifest_name.trim_end_matches(MANIFEST).to_string();
    let mut manifest_text = String::new();
    archive
        .by_name(&manifest_name)
        .map_err(|error| error.to_string())?
        .read_to_string(&mut manifest_text)
        .map_err(|_| "addon.json ist keine UTF-8-Textdatei.".to_string())?;
    let manifest = parse_manifest(&manifest_text)?;
    let mut files = Vec::new();
    let mut total = 0_u64;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|error| error.to_string())?;
        let Some(name) = entry.name().strip_prefix(&prefix).map(str::to_string) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let unsafe_path = name.contains('\\')
            || name.contains('\0')
            || Path::new(&name)
                .components()
                .any(|component| !matches!(component, Component::Normal(_)));
        if unsafe_path {
            return Err(format!("Unzulässiger Pfad in der Add-on-Datei: {name}"));
        }
        let mode = entry.unix_mode();
        if let Some(mode) = mode {
            check_zip_mode(&name, mode)?;
        }
        if entry.is_dir() {
            continue;
        }
        total += entry.size();
        if total > MAX_ZIP_SIZE {
            return Err("Das Add-on ist zu groß (maximal 200 MB).".into());
        }
        files.push((
            index,
            FileInfo {
                relative: name,
                size: entry.size(),
                mode,
            },
        ));
    }
    Ok(ZipIndex { manifest, files })
}

fn open_zip(zip_path: &Path) -> Result<zip::ZipArchive<std::fs::File>, String> {
    let file = std::fs::File::open(zip_path)
        .map_err(|error| format!("Add-on-Datei konnte nicht geöffnet werden: {error}"))?;
    zip::ZipArchive::new(file)
        .map_err(|_| "Keine gültige Add-on-Datei (.vtxaddon bzw. ZIP erwartet).".to_string())
}

/// Add-on-Datei lesen und vollständig prüfen (Manifest, Dateien, Symbole), ohne zu entpacken.
fn inspect_zip(
    zip_path: &Path,
) -> Result<(AddonManifest, Vec<FileInfo>, BTreeMap<String, String>), String> {
    let mut archive = open_zip(zip_path)?;
    let index = index_zip(&mut archive)?;
    let names: BTreeSet<&str> = index
        .files
        .iter()
        .map(|(_, file)| file.relative.as_str())
        .collect();
    let mut read = |name: &str| -> Option<Vec<u8>> {
        let (position, _) = index.files.iter().find(|(_, file)| file.relative == name)?;
        let entry = archive.by_index(*position).ok()?;
        let mut bytes = Vec::new();
        entry
            .take(MAX_ICON_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        Some(bytes)
    };
    check_manifest_files(&index.manifest, &|file| names.contains(file), &mut read)?;
    let icons = index
        .manifest
        .icon_files()
        .into_iter()
        .filter_map(|file| {
            let bytes = read(&file)?;
            let url = icon_data_url_from_bytes(&file, &bytes).ok()?;
            Some((file, url))
        })
        .collect();
    let files = index.files.iter().map(|(_, file)| file.clone()).collect();
    Ok((index.manifest, files, icons))
}

/// Add-on-Datei bzw. ZIP nach `staging` entpacken (vorher geleert) und das Manifest prüfen.
/// Bei einem Fehler bleibt kein Zwischenordner zurück.
fn unpack_zip(zip_path: &Path, staging: &Path) -> Result<AddonManifest, String> {
    let _ = std::fs::remove_dir_all(staging);
    let result = unpack_zip_into(zip_path, staging);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(staging);
    }
    result
}

fn unpack_zip_into(zip_path: &Path, staging: &Path) -> Result<AddonManifest, String> {
    let mut archive = open_zip(zip_path)?;
    let index = index_zip(&mut archive)?;
    for (position, file) in &index.files {
        let mut entry = archive
            .by_index(*position)
            .map_err(|error| error.to_string())?;
        let target = staging.join(&file.relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let mut output = std::fs::File::create(&target).map_err(|error| error.to_string())?;
        // Nie mehr als die angegebene Größe schreiben (gefälschte Größe im Zentralverzeichnis →
        // „ZIP-Bombe“): ein Byte darüber zeigt die Abweichung.
        let written = std::io::copy(&mut (&mut entry).take(file.size + 1), &mut output)
            .map_err(|error| error.to_string())?;
        drop(output);
        if written > file.size {
            return Err(format!(
                "Die Add-on-Datei ist beschädigt („{}“ ist größer als angegeben).",
                file.relative
            ));
        }
        // Nur das Ausführungsbit übernehmen (Maske 0o755), nie Setuid/Setgid/Sticky
        set_mode(&target, safe_unix_mode(file.mode.unwrap_or(0o644)))?;
    }
    apply_command_permissions(staging, &index.manifest);
    Ok(index.manifest)
}

fn check_files_exist(root: &Path, manifest: &AddonManifest) -> Result<(), String> {
    check_manifest_files(manifest, &|file| root.join(file).is_file(), &mut |file| {
        std::fs::read(root.join(file)).ok()
    })
}

/// Prüft, dass alle im Manifest genannten Dateien vorhanden sind (TeX-Dateien, Vorlagen,
/// Symbole – SVG geprüft – und die Startdateien von Code-Add-ons).
fn check_manifest_files(
    manifest: &AddonManifest,
    has: &dyn Fn(&str) -> bool,
    read: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<(), String> {
    if !is_valid_id(&manifest.id) {
        return Err("Ungültige Add-on-ID.".into());
    }
    for file in manifest
        .tex_files
        .iter()
        .chain(manifest.templates.iter().map(|template| &template.file))
    {
        if !has(file) {
            return Err(format!("Im Add-on fehlt die Datei „{file}“."));
        }
    }
    for file in manifest.icon_files() {
        let bytes = read(&file).ok_or_else(|| format!("Im Add-on fehlt das Symbol „{file}“."))?;
        check_svg_icon(&file, &bytes)?;
    }
    if let Some(run) = &manifest.run {
        for (key, platform) in &run.platforms {
            let plain = platform.command.replace("${exe}", "");
            if plain.contains('/')
                && !has(&plain)
                && !has(&platform.command.replace("${exe}", ".exe"))
            {
                return Err(format!(
                    "Im Add-on fehlt die Startdatei „{plain}“ (run.{key})."
                ));
            }
        }
    }
    Ok(())
}

/// Ordner kopieren (ohne versteckte Dateien). Verknüpfungen werden abgelehnt; von den
/// Unix-Rechten bleibt nur das Ausführungsbit (`0o755`/`0o644`).
///
/// `include_hidden`: auch versteckte Dateien und Ordner (Sicherungskopie einer vorhandenen Version und
/// Rückfall beim Umbenennen eines entpackten Pakets – dort darf nichts verloren gehen).
fn copy_dir(source: &Path, target: &Path, include_hidden: bool) -> Result<(), String> {
    std::fs::create_dir_all(target).map_err(|error| error.to_string())?;
    for entry in std::fs::read_dir(source).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if !include_hidden && is_hidden(&path) {
            continue;
        }
        let meta = std::fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "Das Add-on enthält eine Verknüpfung („{}“) – das ist nicht erlaubt.",
                entry.file_name().to_string_lossy()
            ));
        }
        let destination = target.join(entry.file_name());
        if meta.is_dir() {
            copy_dir(&path, &destination, include_hidden)?;
        } else {
            std::fs::copy(&path, &destination).map_err(|error| error.to_string())?;
            if let Some(mode) = file_mode(&meta) {
                set_mode(&destination, safe_unix_mode(mode))?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- Tauri-Befehle
// (hier statt in lib.rs; dort nur im invoke_handler eingetragen)

/// Code eines Add-ons erlauben bzw. sperren (Schalter „Aktiv“ der Add-on-Verwaltung).
#[tauri::command]
pub async fn addons_set_code_enabled(
    app: tauri::AppHandle,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    let dirs = crate::addon_dirs(&app)?;
    crate::blocking(move || {
        dirs.set_code_enabled(&id, enabled)?;
        // Prozess starten bzw. beenden (AD-4); Startfehler stehen im Zustand („addon-status“).
        crate::addon_runtime::app::sync(&dirs, &id);
        Ok(())
    })
    .await
}

/// Entwicklermodus eines Code-Add-ons schalten; läuft es, startet es neu (Plan R1 A.5.4).
#[tauri::command]
pub async fn addons_set_dev_mode(
    app: tauri::AppHandle,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    let dirs = crate::addon_dirs(&app)?;
    crate::blocking(move || {
        dirs.set_dev_mode(&id, enabled)?;
        crate::addon_runtime::app::apply_definition(&dirs, &id);
        Ok(())
    })
    .await
}

/// Daten-Ordner des Add-ons (`addons-data/<id>/`) im Dateimanager öffnen; wird bei Bedarf angelegt.
#[tauri::command]
pub async fn addons_open_data_folder(app: tauri::AppHandle, id: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let dirs = crate::addon_dirs(&app)?;
    let addon = dirs.find(&id)?;
    let data = dirs.data_dir(&addon.manifest.id)?;
    std::fs::create_dir_all(&data)
        .map_err(|error| format!("Daten-Ordner konnte nicht angelegt werden: {error}"))?;
    app.opener()
        .open_path(data.display().to_string(), None::<&str>)
        .map_err(|error| format!("Daten-Ordner konnte nicht geöffnet werden: {error}"))
}

/// Ordner der Protokolldateien (`addons/<id>.log`, im Entwicklermodus auch `.trace.jsonl`) öffnen.
#[tauri::command]
pub async fn addons_open_log_folder(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let dir = crate::addon_runtime::app::log_folder(&app)
        .ok_or_else(|| "Der Protokollordner ist nicht verfügbar.".to_string())?;
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("Protokollordner konnte nicht angelegt werden: {error}"))?;
    app.opener()
        .open_path(dir.display().to_string(), None::<&str>)
        .map_err(|error| format!("Protokollordner konnte nicht geöffnet werden: {error}"))
}

/// Add-on entfernen; `delete_data`: auch `addons-data/<id>/` löschen (Vorgabe der Oberfläche: nein).
#[tauri::command]
pub async fn addons_remove_with_data(
    app: tauri::AppHandle,
    id: String,
    delete_data: bool,
) -> Result<(), String> {
    let dirs = crate::addon_dirs(&app)?;
    crate::blocking(move || {
        let result = dirs.remove_with_data(&id, delete_data);
        if result.is_err() {
            // Entfernen gescheitert (nach dem Beenden): wieder angleichen.
            crate::addon_runtime::app::sync(&dirs, &id);
        }
        result
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_dir_swaps_and_restores_the_old_version_on_failure() {
        let base = std::env::temp_dir().join(format!("visutex-replace-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let target = base.join("meins");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("alt.txt"), "alt").unwrap();
        // Scheitert das Neue → alte Version unverändert zurück, kein Rest
        let error = replace_dir(&target, || {
            std::fs::create_dir_all(&target).unwrap();
            std::fs::write(target.join("halb.txt"), "halb").unwrap();
            Err("kaputt".into())
        })
        .unwrap_err();
        assert_eq!(error, "kaputt");
        assert_eq!(
            std::fs::read_to_string(target.join("alt.txt")).unwrap(),
            "alt"
        );
        assert!(!target.join("halb.txt").exists());
        // Gelingt es → nur noch die neue Version, kein versteckter Rest
        replace_dir(&target, || {
            std::fs::create_dir_all(&target).map_err(|error| error.to_string())?;
            std::fs::write(target.join("neu.txt"), "neu").map_err(|error| error.to_string())
        })
        .unwrap();
        assert!(target.join("neu.txt").is_file());
        assert!(!target.join("alt.txt").exists());
        let rest: Vec<_> = std::fs::read_dir(&base)
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert_eq!(rest.len(), 1, "nur der Zielordner bleibt");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn leftovers_of_an_interrupted_update_are_restored_or_removed_at_start() {
        let base = std::env::temp_dir().join(format!("visutex-leftovers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let user = base.join("addons");
        let write = |relative: &str| {
            let path = user.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "{}").unwrap();
        };
        // a: Update abgebrochen, neue Version fehlt → die alte kommt zurück (mit versteckter Datei)
        write(".alt-4711-a/addon.json");
        write(".alt-4711-a/.versteckt");
        // b: neue Version vollständig da → die alte wird gelöscht
        write(".alt-4711-b/addon.json");
        write("b/addon.json");
        // c: halb kopierte neue Version ohne addon.json → alte zurück
        write(".alt-4711-c/addon.json");
        write("c/tex/halb.sty");
        // Zwischen- und Papierkorbordner, normale Add-ons und Dateien bleiben unberührt
        write(".installation-4711-0/x");
        write(".entfernt-4711-d/addon.json");
        write("e/addon.json");
        let dirs = AddonDirs {
            user: user.clone(),
            builtin: None,
        };
        let mut restored = dirs.recover_leftovers();
        restored.sort();
        assert_eq!(restored, ["a", "c"]);
        assert!(user.join("a").join("addon.json").is_file());
        assert!(user.join("a").join(".versteckt").is_file());
        assert!(user.join("c").join("addon.json").is_file());
        assert!(!user.join("c").join("tex").exists());
        assert!(user.join("b").join("addon.json").is_file());
        assert!(user.join("e").join("addon.json").is_file());
        let names: Vec<String> = std::fs::read_dir(&user)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|name| !name.starts_with('.')), "{names:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn copy_dir_keeps_hidden_files_only_when_asked() {
        let base = std::env::temp_dir().join(format!("visutex-copy-hidden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let source = base.join("q");
        std::fs::create_dir_all(source.join(".git")).unwrap();
        std::fs::write(source.join(".git").join("x"), "x").unwrap();
        std::fs::write(source.join(".env"), "x").unwrap();
        std::fs::write(source.join("a.txt"), "a").unwrap();
        copy_dir(&source, &base.join("ohne"), false).unwrap();
        assert!(base.join("ohne").join("a.txt").is_file());
        assert!(!base.join("ohne").join(".env").exists());
        copy_dir(&source, &base.join("mit"), true).unwrap();
        assert!(base.join("mit").join(".env").is_file());
        assert!(base.join("mit").join(".git").join("x").is_file());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn installs_lists_disables_exports_and_removes() {
        let base = std::env::temp_dir().join(format!("visutex-addons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let source = base.join("quelle");
        std::fs::create_dir_all(source.join("tex")).unwrap();
        std::fs::write(source.join("tex/mein.sty"), "\\ProvidesPackage{mein}").unwrap();
        std::fs::create_dir_all(source.join("icons")).unwrap();
        std::fs::write(
            source.join("icons/test.svg"),
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 12h20" stroke="currentColor"/></svg>"#,
        )
        .unwrap();
        std::fs::write(
            source.join(MANIFEST),
            r#"{ "id": "test", "name": "Test", "icon": "icons/test.svg", "texFiles": ["tex/mein.sty"], "preamble": ["\\usepackage{mein}"] }"#,
        )
        .unwrap();
        let dirs = AddonDirs {
            user: base.join("addons"),
            builtin: None,
        };
        dirs.install_folder(&source).unwrap();
        assert_eq!(dirs.list().len(), 1);
        assert!(dirs.list()[0].icons["icons/test.svg"].starts_with("data:image/svg+xml;base64,"));
        assert_eq!(dirs.preamble(), vec!["\\usepackage{mein}".to_string()]);
        assert_eq!(
            dirs.search_paths(),
            vec![dirs.user.join("test").join("tex")]
        );
        dirs.set_enabled("test", false).unwrap();
        assert!(dirs.preamble().is_empty());
        // Add-on-Datei: Export → Vorschau (ohne Installation) → Installation
        std::fs::create_dir_all(source.join(".git")).unwrap();
        std::fs::write(dirs.user.join("test").join(".notiz"), "versteckt").unwrap();
        let package = base.join("test-1.0.0.vtxaddon");
        assert!(is_package(&package));
        dirs.export_zip("test", &package).unwrap();
        let preview = dirs.inspect(&package).unwrap();
        assert_eq!(preview.manifest.id, "test");
        assert_eq!(preview.installed_version.as_deref(), Some("1.0.0"));
        assert_eq!(
            preview.file_count, 3,
            "addon.json, .sty, .svg – ohne versteckte Datei"
        );
        assert!(!preview.in_place);
        assert_eq!(preview.icons.len(), 1);
        dirs.remove("test").unwrap();
        assert!(dirs.list().is_empty());
        assert_eq!(dirs.inspect(&package).unwrap().installed_version, None);
        dirs.install(&package).unwrap();
        assert_eq!(
            dirs.list()[0].manifest.tex_files,
            vec!["tex/mein.sty".to_string()]
        );
        // im Add-on-Ordner entwickelt: nur prüfen, nie sich selbst überschreiben
        let installed = dirs.user.join("test");
        assert!(dirs.inspect(&installed).unwrap().in_place);
        dirs.install(&installed.join(MANIFEST)).unwrap();
        assert!(installed.join("tex/mein.sty").is_file());
        assert!(dirs.problems().is_empty());
        // fehlerhafte Ordner meldet die Verwaltung mit Ursache
        std::fs::create_dir_all(dirs.user.join("kaputt")).unwrap();
        std::fs::write(dirs.user.join("kaputt").join(MANIFEST), "{ kein json").unwrap();
        let problems = dirs.problems();
        assert_eq!(problems.len(), 1);
        assert!(
            problems[0].error.contains("ungültig"),
            "{}",
            problems[0].error
        );
        // fehlt eine Datei, wird das Add-on nicht geladen (sonst bräche das Kompilieren)
        std::fs::write(
            dirs.user.join("kaputt").join(MANIFEST),
            r#"{ "id": "kaputt", "texFiles": ["fehlt.sty"] }"#,
        )
        .unwrap();
        assert!(dirs.problems()[0].error.contains("fehlt"));
        assert!(dirs.find("kaputt").is_err());
        // keine Add-on-Datei
        std::fs::write(base.join("falsch.vtxaddon"), "kein zip").unwrap();
        assert!(dirs
            .inspect(&base.join("falsch.vtxaddon"))
            .unwrap_err()
            .contains("Keine gültige Add-on-Datei"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn refuses_addons_with_unsafe_icons() {
        let base = std::env::temp_dir().join(format!("visutex-addon-icon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let source = base.join("quelle");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("böse.svg"),
            "<svg><script>alert(1)</script></svg>",
        )
        .unwrap();
        std::fs::write(
            source.join(MANIFEST),
            r#"{ "id": "boese", "icon": "böse.svg" }"#,
        )
        .unwrap();
        let dirs = AddonDirs {
            user: base.join("addons"),
            builtin: None,
        };
        assert!(dirs
            .install_folder(&source)
            .unwrap_err()
            .contains("Unzulässiges"));
        std::fs::write(
            source.join(MANIFEST),
            r#"{ "id": "boese", "icon": "fehlt.svg" }"#,
        )
        .unwrap();
        assert!(dirs.install_folder(&source).unwrap_err().contains("fehlt"));

        // Add-on-Editor: unsicheres Symbol wird abgelehnt, ohne einen Ordner anzulegen
        let manifest = parse_manifest(r#"{ "id": "boese", "icon": "icons/boese.svg" }"#).unwrap();
        let files = [(source.join("böse.svg"), "icons/boese.svg".to_string())];
        assert!(dirs.save_custom(manifest, &files).is_err());
        assert!(!dirs.user.join("boese").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Mitgelieferte Add-ons und das Beispiel aus `docs/ADDONS.md` sind gültig – samt Symbolen.
    #[test]
    fn bundled_and_example_addons_install() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let base =
            std::env::temp_dir().join(format!("visutex-addon-beispiel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dirs = AddonDirs {
            user: base.join("addons"),
            builtin: None,
        };
        let example = manifest_dir.join("../docs/addon-beispiel/hinweisboxen");
        let mut folders = vec![example];
        for entry in std::fs::read_dir(manifest_dir.join("resources/addons")).unwrap() {
            folders.push(entry.unwrap().path());
        }
        for folder in &folders {
            let manifest = dirs
                .install_folder(folder)
                .unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
            let installed = dirs.find(&manifest.id).unwrap();
            assert_eq!(installed.icons.len(), manifest.icon_files().len());
            for template in &manifest.templates {
                let text = dirs.template(&manifest.id, &template.id).unwrap();
                crate::core::project::parse_project(&text).unwrap();
            }
        }
        let example = dirs.find("hinweisboxen").unwrap();
        assert_eq!(example.icons.len(), 3);
        assert!(dirs
            .preamble()
            .contains(&"\\usepackage{hinweisboxen}".to_string()));
        assert!(dirs.search_paths().iter().any(|path| path.ends_with("tex")));
        let _ = std::fs::remove_dir_all(&base);
    }

    // ------------------------------------------------------------ Add-ons mit Code (AD-5)

    const CODE_MANIFEST: &str = r#"{ "id": "code", "name": "Code", "version": "1.0.0", "apiVersion": "1.0",
        "run": { "default": { "command": "bin/main${exe}", "args": ["--data", "${dataDir}"] }, "start": "onActivate" },
        "requires": [ { "command": "gibt-es-sicher-nicht-xyz", "name": "Fehlt" } ],
        "commands": [ { "id": "zaehlen", "title": "Zählen" } ],
        "events": [ "documentSaved" ] }"#;

    fn temp_base(name: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("visutex-ad5-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        base
    }

    fn dirs_in(base: &Path) -> AddonDirs {
        AddonDirs {
            user: base.join("addons"),
            builtin: None,
        }
    }

    #[test]
    fn dev_folder_is_listed_first_in_dev_mode_and_never_removed() {
        let base = temp_base("entwicklung");
        let dirs = dirs_in(&base);
        let source = base.join("quelle");
        std::fs::create_dir_all(source.join("bin")).unwrap();
        std::fs::write(source.join(MANIFEST), CODE_MANIFEST).unwrap();
        std::fs::write(source.join("bin/main"), "x").unwrap();
        std::fs::write(source.join("bin/main.exe"), "x").unwrap();
        assert!(dirs.list_with(None).is_empty());
        let listed = dirs.list_with(Some(&source));
        assert_eq!(listed.len(), 1);
        assert!(listed[0].from_env && listed[0].dev_mode && listed[0].code_enabled);
        // Ungültiger Ordner: nichts, kein Absturz
        assert!(dirs.list_with(Some(&base.join("fehlt"))).is_empty());
        assert!(source.join(MANIFEST).is_file());
    }

    #[test]
    fn dev_mode_is_stored_per_code_addon_and_removed_with_it() {
        let base = temp_base("devmodus");
        let dirs = dirs_in(&base);
        let source = base.join("quelle");
        std::fs::create_dir_all(source.join("bin")).unwrap();
        std::fs::write(source.join(MANIFEST), CODE_MANIFEST).unwrap();
        std::fs::write(source.join("bin/main"), "x").unwrap();
        std::fs::write(source.join("bin/main.exe"), "x").unwrap();
        dirs.install_folder(&source).unwrap();
        assert!(!dirs.find("code").unwrap().dev_mode, "Vorgabe: aus");
        dirs.set_dev_mode("code", true).unwrap();
        assert!(dirs.find("code").unwrap().dev_mode);
        dirs.set_dev_mode("code", true).unwrap();
        dirs.set_dev_mode("code", false).unwrap();
        assert!(!dirs.find("code").unwrap().dev_mode);
        assert!(dirs.set_dev_mode("gibt-es-nicht", true).is_err());
        dirs.set_dev_mode("code", true).unwrap();
        dirs.remove("code").unwrap();
        assert!(
            !dirs.state().dev_mode.contains("code"),
            "weg mit dem Add-on"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// ZIP mit (Name, Inhalt, Unix-Rechte) schreiben.
    fn make_zip(path: &Path, entries: &[(&str, &[u8], u32)]) {
        let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, data, mode) in entries {
            let options = zip::write::SimpleFileOptions::default().unix_permissions(*mode);
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }

    /// Unix-Rechte eines Eintrags im Zentralverzeichnis eines ZIP setzen (die ZIP-Bibliothek
    /// schneidet beim Schreiben auf `0o777` ab; Setuid und Symlink brauchen wir roh).
    fn patch_zip_mode(path: &Path, name: &str, mode: u32) {
        let mut bytes = std::fs::read(path).unwrap();
        let mut found = false;
        let mut index = 0;
        while index + 46 <= bytes.len() {
            if bytes[index..index + 4] == [0x50, 0x4b, 0x01, 0x02] {
                let name_len = u16::from_le_bytes([bytes[index + 28], bytes[index + 29]]) as usize;
                if &bytes[index + 46..index + 46 + name_len] == name.as_bytes() {
                    bytes[index + 5] = 3; // erstellt unter Unix
                    bytes[index + 38..index + 42].copy_from_slice(&(mode << 16).to_le_bytes());
                    found = true;
                }
            }
            index += 1;
        }
        assert!(found, "Eintrag {name} nicht gefunden");
        std::fs::write(path, bytes).unwrap();
    }

    fn code_zip(path: &Path) {
        make_zip(
            path,
            &[
                ("code/addon.json", CODE_MANIFEST.as_bytes(), 0o644),
                ("code/bin/main", b"#!/bin/sh\n", 0o755),
                ("code/bin/main.exe", b"MZ", 0o644),
                ("code/lies.txt", b"text", 0o666),
                ("code/tool.sh", b"#!/bin/sh\n", 0o777),
            ],
        );
    }

    #[test]
    fn unix_mode_mask_allows_only_the_execute_bit() {
        assert_eq!(safe_unix_mode(0o755), 0o755);
        assert_eq!(safe_unix_mode(0o4755), 0o755, "Setuid fällt weg");
        assert_eq!(safe_unix_mode(0o2777), 0o755, "Setgid fällt weg");
        assert_eq!(safe_unix_mode(0o1777), 0o755, "Sticky fällt weg");
        assert_eq!(safe_unix_mode(0o700), 0o755);
        assert_eq!(safe_unix_mode(0o666), 0o644, "kein Schreibrecht für andere");
        assert_eq!(safe_unix_mode(0o600), 0o644);
        assert!(check_zip_mode("a", 0o100755).is_ok());
        assert!(check_zip_mode("a", 0o100644).is_ok());
        assert!(check_zip_mode("a", 0o104755)
            .unwrap_err()
            .contains("Setuid"));
        assert!(check_zip_mode("a", 0o102755)
            .unwrap_err()
            .contains("Setgid"));
        assert!(check_zip_mode("a", 0o101755)
            .unwrap_err()
            .contains("Sticky"));
        assert!(check_zip_mode("a", 0o120777)
            .unwrap_err()
            .contains("Verknüpfung"));
        assert!(check_zip_mode("a", 0o060644)
            .unwrap_err()
            .contains("unzulässig"));
    }

    #[test]
    fn preview_reads_the_zip_without_unpacking_and_describes_the_code() {
        let base = temp_base("vorschau");
        let dirs = dirs_in(&base);
        let package = base.join("code.vtxaddon");
        code_zip(&package);
        let preview = dirs.inspect(&package).unwrap();
        // nichts wurde entpackt oder installiert
        assert!(!dirs.user.exists() || std::fs::read_dir(&dirs.user).unwrap().next().is_none());
        let code = preview.code.expect("Code-Vorschau");
        assert_eq!(code.api_version, "1.0");
        assert_eq!(code.start, "onActivate");
        assert_eq!(code.platforms, vec!["default".to_string()]);
        assert!(code.this_platform);
        assert!(
            code.command.starts_with("<Add-on-Ordner>/bin/main"),
            "{}",
            code.command
        );
        assert!(code.command.contains("<Daten-Ordner>"));
        assert_eq!(code.requires.len(), 1);
        assert!(!code.requires[0].found);
        assert_eq!(code.commands[0].id, "zaehlen");
        assert_eq!(code.events, vec!["documentSaved".to_string()]);
        // Ausführungsrecht laut ZIP: bin/main und tool.sh (0o777), nicht lies.txt (0o666)
        assert!(code.executables.contains(&"bin/main".to_string()));
        assert!(code.executables.contains(&"tool.sh".to_string()));
        assert!(!code.executables.contains(&"lies.txt".to_string()));
        assert!(code.changes.is_none());
        assert_eq!(preview.file_count, 5);
        // ohne Code: keine Code-Vorschau
        let plain = base.join("plain.vtxaddon");
        make_zip(
            &plain,
            &[(
                "addon.json",
                br#"{ "id": "plain", "name": "Plain" }"#,
                0o644,
            )],
        );
        assert!(dirs.inspect(&plain).unwrap().code.is_none());
        // Startdatei fehlt: abgelehnt
        let broken = base.join("kaputt.vtxaddon");
        make_zip(&broken, &[("addon.json", CODE_MANIFEST.as_bytes(), 0o644)]);
        assert!(dirs.inspect(&broken).unwrap_err().contains("Startdatei"));
        let _ = std::fs::remove_dir_all(&base);
    }

    type ZipEntry<'a> = (&'a str, &'a [u8], u32);

    #[test]
    fn zip_with_dangerous_entries_is_refused_by_preview_and_install() {
        let base = temp_base("boese");
        let dirs = dirs_in(&base);
        let good: Vec<ZipEntry> = vec![
            ("addon.json", CODE_MANIFEST.as_bytes(), 0o644),
            ("bin/main", b"x", 0o755),
            ("bin/main.exe", b"x", 0o644),
        ];
        let assert_refused = |name: &str, extra: ZipEntry, patch: Option<u32>, needle: &str| {
            let package = base.join(format!("{name}.vtxaddon"));
            let mut entries = good.clone();
            entries.push(extra);
            make_zip(&package, &entries);
            if let Some(mode) = patch {
                patch_zip_mode(&package, extra.0, mode);
            }
            for error in [
                dirs.inspect(&package).unwrap_err(),
                dirs.install(&package).unwrap_err(),
            ] {
                assert!(error.contains(needle), "{name}: {error}");
            }
            assert!(
                !dirs.user.join("code").exists(),
                "{name}: es darf nichts installiert sein"
            );
            let leftovers = std::fs::read_dir(&dirs.user)
                .map(|entries| entries.count())
                .unwrap_or(0);
            assert_eq!(leftovers, 0, "{name}: Zwischenordner übrig");
        };
        assert_refused(
            "zip-slip",
            ("../evil.txt", b"x", 0o644),
            None,
            "Unzulässiger Pfad",
        );
        assert_refused(
            "zip-slip2",
            ("bin/../../evil.txt", b"x", 0o644),
            None,
            "Unzulässiger Pfad",
        );
        assert_refused(
            "absolut",
            ("/etc/evil", b"x", 0o644),
            None,
            "Unzulässiger Pfad",
        );
        assert_refused(
            "backslash",
            ("a\\..\\evil", b"x", 0o644),
            None,
            "Unzulässiger Pfad",
        );
        assert_refused(
            "symlink",
            ("link", b"/etc/passwd", 0o644),
            Some(0o120777),
            "Verknüpfung",
        );
        assert_refused("setuid", ("su", b"x", 0o644), Some(0o104755), "Setuid");
        assert_refused("setgid", ("sg", b"x", 0o644), Some(0o102755), "Setgid");
        assert_refused("sticky", ("st", b"x", 0o644), Some(0o101755), "Sticky");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn install_applies_the_mask_and_makes_start_files_executable() {
        let base = temp_base("rechte");
        let dirs = dirs_in(&base);
        let package = base.join("code.vtxaddon");
        code_zip(&package);
        dirs.install(&package).unwrap();
        let root = dirs.user.join("code");
        assert!(root.join("bin/main").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |name: &str| {
                std::fs::metadata(root.join(name))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o7777
            };
            assert_eq!(mode("bin/main"), 0o755);
            assert_eq!(mode("tool.sh"), 0o755, "0o777 wird zu 0o755");
            assert_eq!(mode("lies.txt"), 0o644, "0o666 wird zu 0o644");
            assert_eq!(mode("addon.json"), 0o644);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn export_stores_execute_permissions_without_dangerous_bits() {
        let base = temp_base("export");
        let dirs = dirs_in(&base);
        let package = base.join("code.vtxaddon");
        code_zip(&package);
        dirs.install(&package).unwrap();
        let exported = base.join("export.vtxaddon");
        dirs.export_zip("code", &exported).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&exported).unwrap()).unwrap();
        let mut modes = BTreeMap::new();
        for index in 0..archive.len() {
            let entry = archive.by_index(index).unwrap();
            modes.insert(entry.name().to_string(), entry.unix_mode().unwrap_or(0));
        }
        assert_ne!(
            modes["code/bin/main"] & 0o111,
            0,
            "Startdatei bleibt ausführbar"
        );
        for (name, mode) in &modes {
            assert_eq!(mode & 0o7000, 0, "{name}: kein Setuid/Setgid/Sticky");
            assert!(
                [0o755, 0o644].contains(&(mode & 0o7777)),
                "{name}: {mode:o}"
            );
        }
        // Rundweg: der Export lässt sich wieder prüfen
        let preview = dirs.inspect(&exported).unwrap();
        assert!(preview
            .code
            .unwrap()
            .executables
            .contains(&"bin/main".to_string()));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn folder_install_refuses_symlinks_and_masks_modes() {
        use std::os::unix::fs::PermissionsExt;
        let base = temp_base("ordner");
        let dirs = dirs_in(&base);
        let source = base.join("quelle");
        std::fs::create_dir_all(source.join("bin")).unwrap();
        std::fs::write(source.join(MANIFEST), CODE_MANIFEST).unwrap();
        std::fs::write(source.join("bin/main"), "x").unwrap();
        std::fs::write(source.join("bin/main.exe"), "x").unwrap();
        std::fs::set_permissions(
            source.join("bin/main"),
            std::fs::Permissions::from_mode(0o4777),
        )
        .unwrap();
        dirs.install_folder(&source).unwrap();
        let mode = std::fs::metadata(dirs.user.join("code/bin/main"))
            .unwrap()
            .permissions()
            .mode()
            & 0o7777;
        assert_eq!(mode, 0o755);
        std::os::unix::fs::symlink("/etc/passwd", source.join("link")).unwrap();
        assert!(dirs
            .install_folder(&source)
            .unwrap_err()
            .contains("Verknüpfung"));
        assert!(dirs.inspect(&source).unwrap_err().contains("Verknüpfung"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn code_addons_are_off_after_install_and_declarative_ones_unchanged() {
        let base = temp_base("aus");
        let dirs = dirs_in(&base);
        let package = base.join("code.vtxaddon");
        code_zip(&package);
        dirs.install(&package).unwrap();
        let addon = dirs.find("code").unwrap();
        assert!(addon.has_code);
        assert!(
            !addon.code_enabled,
            "Code-Add-ons sind nach der Installation aus"
        );
        assert!(addon.enabled, "deklarative Teile verhalten sich wie bisher");
        dirs.set_code_enabled("code", true).unwrap();
        assert!(dirs.find("code").unwrap().code_enabled);
        dirs.set_code_enabled("code", false).unwrap();
        assert!(!dirs.find("code").unwrap().code_enabled);
        // deklaratives Add-on: kein Code, Schalter nicht möglich
        let plain = base.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::write(
            plain.join(MANIFEST),
            r#"{ "id": "plain", "name": "Plain" }"#,
        )
        .unwrap();
        dirs.install_folder(&plain).unwrap();
        let plain = dirs.find("plain").unwrap();
        assert!(!plain.has_code && !plain.code_enabled && plain.enabled);
        assert!(dirs.set_code_enabled("plain", true).is_err());
        // Zustand bleibt nach Entfernen und Neuinstallation nicht „an“ hängen
        dirs.set_code_enabled("code", true).unwrap();
        dirs.remove("code").unwrap();
        dirs.install(&package).unwrap();
        assert!(!dirs.find("code").unwrap().code_enabled);
        // Eintrag im Zustand, Ordner von Hand gelöscht und neu installiert: ebenfalls aus
        dirs.set_code_enabled("code", true).unwrap();
        std::fs::remove_dir_all(dirs.user.join("code")).unwrap();
        dirs.install(&package).unwrap();
        assert!(!dirs.find("code").unwrap().code_enabled);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn update_keeps_data_and_state_and_remove_asks_before_deleting_data() {
        let base = temp_base("update");
        let dirs = dirs_in(&base);
        let package = base.join("code.vtxaddon");
        code_zip(&package);
        dirs.install(&package).unwrap();
        dirs.set_code_enabled("code", true).unwrap();
        let data = dirs.data_dir("code").unwrap();
        assert_eq!(data, base.join("addons-data").join("code"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("einstellungen.json"), "{}").unwrap();
        // Update mit neuer Version: Dateien ersetzt, Daten und Zustand bleiben
        let newer = base.join("neu.vtxaddon");
        make_zip(
            &newer,
            &[
                (
                    "addon.json",
                    CODE_MANIFEST.replace("1.0.0", "1.1.0").as_bytes(),
                    0o644,
                ),
                ("bin/main", b"neu", 0o755),
                ("bin/main.exe", b"neu", 0o644),
            ],
        );
        let preview = dirs.inspect(&newer).unwrap();
        assert_eq!(preview.installed_version.as_deref(), Some("1.0.0"));
        let changes = preview.code.unwrap().changes.expect("Update-Unterschiede");
        assert!(changes.previous_had_code);
        assert!(!changes.command_changed);
        assert!(changes.new_commands.is_empty());
        dirs.install(&newer).unwrap();
        assert_eq!(dirs.find("code").unwrap().manifest.version, "1.1.0");
        assert!(!dirs.user.join("code/tool.sh").exists());
        assert!(data.join("einstellungen.json").is_file(), "Daten bleiben");
        assert!(dirs.find("code").unwrap().code_enabled, "Zustand bleibt");
        // Entfernen ohne „Daten auch löschen“: Daten bleiben, Code ist aus
        dirs.remove("code").unwrap();
        assert!(data.join("einstellungen.json").is_file());
        assert!(!dirs.state().code_enabled.contains("code"));
        // Entfernen mit „Daten auch löschen“
        dirs.install(&newer).unwrap();
        dirs.remove_with_data("code", true).unwrap();
        assert!(!data.exists());
        assert!(dirs.find("code").is_err());
        // Ohne Laufzeit (Unit-Test) ist der Hook wirkungslos
        stop_before_update("code");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn update_reports_changed_start_command_and_new_commands() {
        let base = temp_base("update-diff");
        let dirs = dirs_in(&base);
        let package = base.join("code.vtxaddon");
        code_zip(&package);
        dirs.install(&package).unwrap();
        let changed = CODE_MANIFEST.replace("--data", "--anders").replace(
            r#"{ "id": "zaehlen", "title": "Zählen" }"#,
            r#"{ "id": "zaehlen", "title": "Zählen" }, { "id": "neu", "title": "Neu" }"#,
        );
        let newer = base.join("neu.vtxaddon");
        make_zip(
            &newer,
            &[
                ("addon.json", changed.as_bytes(), 0o644),
                ("bin/main", b"neu", 0o755),
                ("bin/main.exe", b"neu", 0o644),
            ],
        );
        let changes = dirs.inspect(&newer).unwrap().code.unwrap().changes.unwrap();
        assert!(changes.command_changed);
        assert_eq!(changes.new_commands, vec!["neu".to_string()]);
        let _ = std::fs::remove_dir_all(&base);
    }
}
