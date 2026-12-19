//! Manifest der Add-ons (`addon.json`).
//!
//! Deklarative Add-ons enthalten **keinen ausführbaren Code**: nur TeX-Dateien
//! (zusätzlicher Suchpfad für Tectonic), Präambelzeilen, Snippets, Ribbon-Einträge,
//! Vorlagen und SVG-Symbole. Add-ons mit Code (Plan R1, A.2) ergänzen `run`, `apiVersion`,
//! `commands`, `events`, `requires` und `settings`; sie laufen als eigener Prozess (Protokoll:
//! `core::addon_protocol`). Alle Werte werden hier validiert; die Prüfung ist panikfrei.
//! Anleitung für Add-on-Ersteller: `docs/ADDONS.md`.

use super::settings::is_safe_relative_path;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Version der Host-API (Plan A.4.8): Major.Minor. Neue Methoden → Minor + 1.
pub const API_VERSION: (u32, u32) = (1, 0);

/// Alle zulässigen Felder der obersten Ebene von `addon.json` (A.2.4). Felder mit ` oder `_` am
/// Anfang (`$schema`, `_kommentar`) sind zusätzlich erlaubt.
pub const KNOWN_FIELDS: &[&str] = &[
    "id",
    "name",
    "version",
    "author",
    "description",
    "icon",
    "texFiles",
    "preamble",
    "snippets",
    "ribbon",
    "templates",
    "apiVersion",
    "minAppVersion",
    "run",
    "requires",
    "commands",
    "events",
    "settings",
    "latexCommands",
];

/// Ereignisse, die ein Add-on abonnieren kann (A.4.6, ohne das Präfix `event.`).
pub const EVENT_NAMES: &[&str] = &[
    "documentOpened",
    "documentSaved",
    "documentChanged",
    "selectionChanged",
    "modeChanged",
    "compileStarted",
    "compileFinished",
    "windowOpened",
    "windowClosed",
    "windowFocused",
    "settingsChanged",
];

pub const COMMAND_PLACES: &[&str] = &["ribbon", "palette"];
pub const COMMAND_MODES: &[&str] = &["visual", "code", "any"];
pub const SETTING_TYPES: &[&str] = &["string", "number", "boolean", "choice", "secret"];
pub const START_MODES: &[&str] = &["onActivate", "onCommand"];
const MAX_COMMANDS: usize = 100;
const MAX_SETTINGS: usize = 50;
const MAX_ENV: usize = 50;
const MAX_ARGS: usize = 100;
const MAX_REQUIRES: usize = 20;

pub const SNIPPET_KINDS: &[&str] = &["inline", "block", "math", "inlineMath", "tikz"];
const TEX_EXTENSIONS: &[&str] = &[
    "sty", "cls", "tex", "bst", "bib", "def", "cfg", "clo", "fd", "ldf", "png", "jpg", "jpeg",
    "pdf", "otf", "ttf", "tfm", "pfb", "enc", "map", "vf",
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Snippet {
    pub id: String,
    pub name: String,
    pub group: String,
    /// inline | block | math | inlineMath | tikz
    pub kind: String,
    pub latex: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RibbonEntry {
    pub group: String,
    pub label: String,
    /// Kurzer Text (höchstens 4 Zeichen, z. B. „Ω“) oder Pfad zu einer SVG-Datei im Add-on
    /// (z. B. `icons/widerstand.svg`)
    pub icon: String,
    pub snippet: String,
}

/// Höchstgröße einer SVG-Symboldatei.
pub const MAX_ICON_BYTES: usize = 64 * 1024;

/// Verweist `icon` auf eine SVG-Datei (statt eines Textsymbols)?
pub fn is_svg_icon(icon: &str) -> bool {
    icon.to_ascii_lowercase().ends_with(".svg")
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TemplateRef {
    pub id: String,
    pub name: String,
    pub file: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AddonManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub tex_files: Vec<String>,
    pub preamble: Vec<String>,
    pub snippets: Vec<Snippet>,
    pub ribbon: Vec<RibbonEntry>,
    pub templates: Vec<TemplateRef>,
    /// Symbol des Add-ons (SVG-Datei im Add-on, optional)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Host-API-Version `"M.m"` (Pflicht, sobald `run` vorhanden ist).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub api_version: String,
    /// Mindestversion von VisuTeX (SemVer), optional.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub min_app_version: String,
    /// Start des Add-on-Prozesses (nur Add-ons mit Code).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<RunSpec>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<Requirement>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<CommandSpec>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<SettingSpec>,
    /// Eigene LaTeX-Befehle/Umgebungen mit Argumenten (R4-j): Bedienelemente und Einfügen im Menüband.
    /// Rein deklarativ, auch ohne `run`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub latex_commands: Vec<super::signatures::LatexCommandSpec>,
}

/// Start einer Plattform: Programm (Name im PATH oder Pfad im Add-on) und Argumente (keine Shell).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PlatformRun {
    pub command: String,
    pub args: Vec<String>,
}

/// `run`: Start je Plattform (Schlüssel `"<os>-<arch>"`, `"<os>"`, `"default"`) plus gemeinsame Angaben.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RunSpec {
    /// `"addon"` (Vorgabe) oder `"data"`.
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    /// `"onActivate"` (Vorgabe) oder `"onCommand"`.
    pub start: String,
    #[serde(flatten)]
    pub platforms: BTreeMap<String, PlatformRun>,
}

/// Hinweis auf eine nötige Laufzeit (Python, Node …); wird nur geprüft und angezeigt.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Requirement {
    pub command: String,
    pub windows_command: String,
    pub linux_command: String,
    pub name: String,
    pub hint: String,
}

/// Befehl eines Add-ons (Menüband, Befehlspalette).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CommandSpec {
    pub id: String,
    pub title: String,
    pub group: String,
    pub icon: String,
    /// Teilmenge von `ribbon`, `palette` (leer → beide).
    pub places: Vec<String>,
    /// `visual` | `code` | `any`
    pub mode: String,
    /// Vorschlag für ein Tastenkürzel (optional).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub shortcut: String,
}

/// Einstellungsfeld eines Add-ons (Formular in der Verwaltung).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingSpec {
    pub key: String,
    /// `string` | `number` | `boolean` | `choice` | `secret`
    #[serde(rename = "type")]
    pub kind: String,
    pub label: String,
    pub default: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

impl AddonManifest {
    /// Alle SVG-Symboldateien (Add-on, Menüband-Einträge, Befehle), ohne Doppelte.
    pub fn icon_files(&self) -> Vec<String> {
        let mut files: Vec<String> = Vec::new();
        for icon in std::iter::once(&self.icon)
            .chain(self.ribbon.iter().map(|entry| &entry.icon))
            .chain(self.commands.iter().map(|command| &command.icon))
        {
            if is_svg_icon(icon) && !files.contains(icon) {
                files.push(icon.clone());
            }
        }
        files
    }

    /// Hat das Add-on einen Prozess (`run`)?
    pub fn has_code(&self) -> bool {
        self.run.is_some()
    }

    /// Start für die laufende Plattform (siehe [`RunSpec::resolve`]).
    pub fn resolve_run(&self, os: &str, arch: &str) -> Option<&PlatformRun> {
        self.run.as_ref().and_then(|run| run.resolve(os, arch))
    }
}

impl RunSpec {
    /// Plattformauswahl (A.2.3): `"<os>-<arch>"` → `"<os>"` → `"default"`; `None`, wenn nichts passt.
    /// `os`/`arch` dürfen in Rust-Schreibweise (`x86_64`, `aarch64`) oder in der des Manifests stehen.
    pub fn resolve(&self, os: &str, arch: &str) -> Option<&PlatformRun> {
        let os = normalize_os(os);
        let arch = normalize_arch(arch);
        self.platforms
            .get(&format!("{os}-{arch}"))
            .or_else(|| self.platforms.get(os.as_str()))
            .or_else(|| self.platforms.get("default"))
    }

    pub fn cwd_is_data(&self) -> bool {
        self.cwd == "data"
    }
}

fn normalize_os(os: &str) -> String {
    match os.to_ascii_lowercase().as_str() {
        "darwin" | "macos" => "macos".into(),
        other => other.to_string(),
    }
}

fn normalize_arch(arch: &str) -> String {
    match arch.to_ascii_lowercase().as_str() {
        "x86_64" | "amd64" | "x64" => "x64".into(),
        "aarch64" | "arm64" => "arm64".into(),
        "i686" | "i386" | "x86" => "x86".into(),
        other => other.to_string(),
    }
}

/// Betriebssystem der laufenden App in der Schreibweise des Manifests (`windows`, `linux`, `macos`).
pub fn current_os() -> String {
    normalize_os(std::env::consts::OS)
}

/// Architektur der laufenden App in der Schreibweise des Manifests (`x64`, `arm64` …).
pub fn current_arch() -> String {
    normalize_arch(std::env::consts::ARCH)
}

/// Werte für die Ersetzungen in `args`, `env` und `command` (A.2.3).
#[derive(Clone, Debug, PartialEq)]
pub struct Substitutions {
    pub addon_dir: String,
    pub data_dir: String,
    pub os: String,
    pub arch: String,
}

impl Substitutions {
    pub fn new(addon_dir: &str, data_dir: &str, os: &str, arch: &str) -> Self {
        Self {
            addon_dir: addon_dir.to_string(),
            data_dir: data_dir.to_string(),
            os: normalize_os(os),
            arch: normalize_arch(arch),
        }
    }

    /// Ersetzungen für die laufende Plattform.
    pub fn for_current(addon_dir: &str, data_dir: &str) -> Self {
        Self::new(
            addon_dir,
            data_dir,
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
    }

    fn value(&self, name: &str) -> Option<String> {
        match name {
            "addonDir" => Some(self.addon_dir.clone()),
            "dataDir" => Some(self.data_dir.clone()),
            "os" => Some(self.os.clone()),
            "arch" => Some(self.arch.clone()),
            "exe" => Some(if self.os == "windows" { ".exe" } else { "" }.to_string()),
            _ => None,
        }
    }
}

/// Ersetzt `${addonDir}`, `${dataDir}`, `${os}`, `${arch}`, `${exe}` in einem Durchgang (eingesetzte
/// Werte werden nicht erneut ausgewertet). Unbekannte `${…}` und alles andere bleibt unverändert.
pub fn substitute(text: &str, values: &Substitutions) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find('}').and_then(|end| {
            let name = &after[..end];
            values.value(name).map(|value| (value, end))
        }) {
            Some((value, end)) => {
                out.push_str(&value);
                rest = &after[end + 1..];
            }
            None => {
                out.push_str("${");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Alle `${name}`-Platzhalter eines Textes (für die Prüfung auf Unbekanntes).
fn placeholders(text: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let after = &rest[start + 2..];
        match after.find('}') {
            Some(end) => {
                names.push(&after[..end]);
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    names
}

/// `"M.m"` → `(Major, Minor)`; nur Ziffern, genau ein Punkt.
pub fn parse_api_version(text: &str) -> Option<(u32, u32)> {
    let (major, minor) = text.trim().split_once('.')?;
    let digits = |part: &str| {
        !part.is_empty() && part.len() <= 6 && part.bytes().all(|b| b.is_ascii_digit())
    };
    if !digits(major) || !digits(minor) {
        return None;
    }
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// Läuft ein Add-on mit API `addon` auf einem Host mit API `host`? (A.4.8: gleicher Major, Minor ≤ Host.)
pub fn api_compatible(addon: (u32, u32), host: (u32, u32)) -> bool {
    addon.0 == host.0 && addon.1 <= host.1
}

/// `"1.2.3"` (auch `1.2`, `1`, mit Vorabkennung `-beta`/`+build`) → (Major, Minor, Patch).
pub fn parse_semver(text: &str) -> Option<(u64, u64, u64)> {
    let core = text
        .trim()
        .trim_start_matches('v')
        .split(['-', '+'])
        .next()
        .unwrap_or("");
    let mut parts = core.split('.');
    let mut next = |required: bool| -> Option<u64> {
        match parts.next() {
            Some(part)
                if !part.is_empty()
                    && part.len() <= 9
                    && part.bytes().all(|b| b.is_ascii_digit()) =>
            {
                part.parse().ok()
            }
            Some(_) => None,
            None if required => None,
            None => Some(0),
        }
    };
    let major = next(true)?;
    let minor = next(false)?;
    let patch = next(false)?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Inhalt einer SVG-Symboldatei prüfen: Größe, SVG-Wurzelelement, kein Skript und keine
/// externen Verweise (angezeigt wird das Symbol ohnehin als Bild, wo Skripte nicht laufen).
pub fn check_svg_icon(name: &str, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_ICON_BYTES {
        return Err(format!("Das Symbol „{name}“ ist größer als 64 KB."));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| format!("Das Symbol „{name}“ ist keine UTF-8-Textdatei."))?;
    let lower = text.to_ascii_lowercase();
    if !lower.contains("<svg") {
        return Err(format!("„{name}“ ist keine SVG-Datei."));
    }
    for forbidden in [
        "<script",
        "javascript:",
        "<foreignobject",
        "<iframe",
        "<embed",
        "<object",
    ] {
        if lower.contains(forbidden) {
            return Err(format!(
                "Das Symbol „{name}“ enthält Unzulässiges ({forbidden})."
            ));
        }
    }
    // Ereignis-Attribute (onload=, onclick= …)
    let bytes_lower = lower.as_bytes();
    for (index, _) in lower.match_indices("on") {
        let before = index.checked_sub(1).map(|i| bytes_lower[i]);
        if !matches!(before, Some(b' ' | b'\n' | b'\t' | b'\r' | b'/')) {
            continue;
        }
        let name_end = lower[index + 2..]
            .find(|c: char| !c.is_ascii_lowercase())
            .map(|offset| index + 2 + offset)
            .unwrap_or(lower.len());
        if name_end > index + 2 && lower[name_end..].trim_start().starts_with('=') {
            return Err(format!(
                "Das Symbol „{name}“ enthält Ereignis-Attribute (z. B. onload)."
            ));
        }
    }
    // Nur eingebettete Inhalte: externe Verweise (http, Dateien) sind nicht erlaubt
    for attribute in ["href=\"", "href='", "src=\"", "src='"] {
        let mut rest = lower.as_str();
        while let Some(index) = rest.find(attribute) {
            let value = &rest[index + attribute.len()..];
            if !(value.starts_with('#') || value.starts_with("data:image/")) {
                return Err(format!(
                    "Das Symbol „{name}“ verweist auf eine externe Datei."
                ));
            }
            rest = value;
        }
    }
    if lower.contains("url(http") || lower.contains("@import") {
        return Err(format!(
            "Das Symbol „{name}“ verweist auf eine externe Datei."
        ));
    }
    Ok(())
}

pub fn is_valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn clean(text: &str, max: usize) -> String {
    text.replace(['\r', '\n'], " ")
        .trim()
        .chars()
        .take(max)
        .collect()
}

/// Liest und validiert ein Manifest. Unzulässige Einträge führen zu einem Fehler
/// (statt stillschweigend ignoriert zu werden), damit Add-on-Autoren sie bemerken.
pub fn parse_manifest(text: &str) -> Result<AddonManifest, String> {
    let text = text.trim_start_matches('\u{feff}');
    let raw: Value =
        serde_json::from_str(text).map_err(|error| format!("addon.json ist ungültig: {error}"))?;
    check_known_fields(&raw)?;
    let manifest: AddonManifest =
        serde_json::from_value(raw).map_err(|error| format!("addon.json ist ungültig: {error}"))?;
    validate(manifest)
}

/// Unbekannte Felder der obersten Ebene ablehnen (A.2.4): ein neueres Manifest wird von einer älteren
/// VisuTeX-Version verständlich abgelehnt statt halb geladen. `$…` und `_…` sind Notizen und erlaubt.
fn check_known_fields(raw: &Value) -> Result<(), String> {
    let Some(object) = raw.as_object() else {
        return Err("addon.json muss ein JSON-Objekt sein.".into());
    };
    for key in object.keys() {
        if key.starts_with('$') || key.starts_with('_') || KNOWN_FIELDS.contains(&key.as_str()) {
            continue;
        }
        return Err(format!(
            "Dieses Add-on braucht eine neuere VisuTeX-Version (unbekanntes Feld „{}“).",
            clean(key, 40)
        ));
    }
    Ok(())
}

pub fn validate(manifest: AddonManifest) -> Result<AddonManifest, String> {
    validate_for_app(manifest, env!("CARGO_PKG_VERSION"))
}

/// Wie [`validate`] mit ausdrücklicher App-Version (für `minAppVersion`; testbar).
pub fn validate_for_app(
    mut manifest: AddonManifest,
    app_version: &str,
) -> Result<AddonManifest, String> {
    if !is_valid_id(&manifest.id) {
        return Err("Die Add-on-ID darf nur Kleinbuchstaben, Ziffern, „-“ und „_“ enthalten (1–64 Zeichen).".into());
    }
    manifest.name = clean(&manifest.name, 80);
    if manifest.name.is_empty() {
        manifest.name = manifest.id.clone();
    }
    super::signatures::validate_addon_commands(&mut manifest.latex_commands)?;
    manifest.version = clean(&manifest.version, 20);
    if manifest.version.is_empty() {
        manifest.version = "1.0.0".into();
    }
    manifest.author = clean(&manifest.author, 80);
    manifest.description = clean(&manifest.description, 500);

    for file in &mut manifest.tex_files {
        *file = file.trim().replace('\\', "/");
        let extension = file
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase())
            .unwrap_or_default();
        if !is_safe_relative_path(file) || !TEX_EXTENSIONS.contains(&extension.as_str()) {
            return Err(format!("Unzulässige TeX-Datei im Add-on: „{file}“"));
        }
    }
    if manifest.preamble.len() > 100 {
        return Err("Ein Add-on darf höchstens 100 Präambelzeilen enthalten.".into());
    }
    for line in &manifest.preamble {
        if line.len() > 1000 || line.contains("\\write18") || line.contains("\\openout") {
            return Err(format!(
                "Unzulässige Präambelzeile im Add-on: „{}“",
                clean(line, 60)
            ));
        }
        if line.contains("\\begin{document}") || line.contains("\\documentclass") {
            return Err(
                "Präambelzeilen dürfen weder \\documentclass noch \\begin{document} enthalten."
                    .into(),
            );
        }
    }
    let mut snippet_ids = Vec::new();
    for snippet in &mut manifest.snippets {
        if !is_valid_id(&snippet.id) || snippet_ids.contains(&snippet.id) {
            return Err(format!(
                "Ungültige oder doppelte Snippet-ID „{}“.",
                snippet.id
            ));
        }
        snippet_ids.push(snippet.id.clone());
        if !SNIPPET_KINDS.contains(&snippet.kind.as_str()) {
            snippet.kind = "inline".into();
        }
        snippet.name = clean(&snippet.name, 80);
        if snippet.name.is_empty() {
            snippet.name = snippet.id.clone();
        }
        snippet.group = clean(&snippet.group, 60);
        if snippet.latex.len() > 20_000 {
            return Err(format!("Snippet „{}“ ist zu lang.", snippet.id));
        }
    }
    for entry in &mut manifest.ribbon {
        if !snippet_ids.contains(&entry.snippet) {
            return Err(format!(
                "Ribbon-Eintrag „{}“ verweist auf ein unbekanntes Snippet „{}“.",
                entry.label, entry.snippet
            ));
        }
        entry.group = clean(&entry.group, 40);
        if entry.group.is_empty() {
            entry.group = manifest.name.clone();
        }
        entry.label = clean(&entry.label, 40);
        entry.icon = entry.icon.trim().replace('\\', "/");
        if is_svg_icon(&entry.icon) {
            if !is_safe_relative_path(&entry.icon) || entry.icon.len() > 200 {
                return Err(format!(
                    "Unzulässiger Symbolpfad „{}“ im Add-on.",
                    entry.icon
                ));
            }
        } else {
            entry.icon = entry.icon.chars().take(4).collect();
        }
    }
    manifest.icon = manifest.icon.trim().replace('\\', "/");
    if !manifest.icon.is_empty()
        && (!is_svg_icon(&manifest.icon)
            || !is_safe_relative_path(&manifest.icon)
            || manifest.icon.len() > 200)
    {
        return Err(format!(
            "Das Add-on-Symbol muss eine SVG-Datei im Add-on sein („{}“).",
            manifest.icon
        ));
    }
    for template in &mut manifest.templates {
        template.file = template.file.trim().replace('\\', "/");
        if !is_valid_id(&template.id) || !is_safe_relative_path(&template.file) {
            return Err(format!("Ungültige Vorlage „{}“ im Add-on.", template.id));
        }
        template.name = clean(&template.name, 80);
    }
    validate_code_part(&mut manifest, app_version)?;
    Ok(manifest)
}

fn is_bare_program(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

fn valid_platform_key(key: &str) -> bool {
    if key == "default" {
        return true;
    }
    let (os, arch) = match key.split_once('-') {
        Some((os, arch)) => (os, Some(arch)),
        None => (key, None),
    };
    matches!(os, "windows" | "linux" | "macos")
        && arch.is_none_or(|arch| matches!(arch, "x64" | "arm64" | "x86" | "arm"))
}

fn valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    key.len() <= 64
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_uppercase() || c == '_')
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

fn check_placeholders(text: &str, what: &str) -> Result<(), String> {
    for name in placeholders(text) {
        if !matches!(name, "addonDir" | "dataDir" | "os" | "arch" | "exe") {
            return Err(format!(
                "Unbekannte Ersetzung ${{{}}} in {what} (erlaubt: addonDir, dataDir, os, arch, exe).",
                clean(name, 30)
            ));
        }
    }
    Ok(())
}

fn validate_platform_run(key: &str, run: &mut PlatformRun) -> Result<(), String> {
    run.command = run.command.trim().replace('\\', "/");
    if run.command.is_empty() || run.command.len() > 200 || run.command.contains('\0') {
        return Err(format!("run.{key}: „command“ fehlt oder ist zu lang."));
    }
    let without_exe = run.command.replace("${exe}", "");
    let lower = without_exe.to_ascii_lowercase();
    if lower.ends_with(".bat") || lower.ends_with(".cmd") {
        return Err(format!(
            "run.{key}: .bat/.cmd-Dateien sind als Startbefehl nicht erlaubt (nimm `py`, `node` oder eine EXE)."
        ));
    }
    if without_exe.contains('/') {
        if !is_safe_relative_path(&without_exe) || without_exe.ends_with('/') {
            return Err(format!(
                "run.{key}: „command“ muss ein relativer Pfad im Add-on sein (kein „..“, kein absoluter Pfad): „{}“",
                clean(&run.command, 60)
            ));
        }
    } else if !is_bare_program(&without_exe) {
        return Err(format!(
            "run.{key}: „command“ muss ein Programmname (z. B. python3) oder ein Pfad im Add-on sein: „{}“",
            clean(&run.command, 60)
        ));
    }
    if without_exe.contains("${") {
        return Err(format!(
            "run.{key}: im „command“ ist nur ${{exe}} als Ersetzung erlaubt."
        ));
    }
    if run.args.len() > MAX_ARGS {
        return Err(format!("run.{key}: höchstens {MAX_ARGS} Argumente."));
    }
    for arg in &run.args {
        if arg.len() > 4096 || arg.contains('\0') {
            return Err(format!(
                "run.{key}: ein Argument ist zu lang oder ungültig."
            ));
        }
        check_placeholders(arg, "den Argumenten")?;
    }
    Ok(())
}

/// Prüft die Felder für Add-ons mit Code (A.2.2/A.2.3). Ohne `run` sind alle diese Felder verboten
/// (außer `minAppVersion`), damit Autoren Fehler merken.
pub fn validate_code_part(manifest: &mut AddonManifest, app_version: &str) -> Result<(), String> {
    manifest.min_app_version = clean(&manifest.min_app_version, 20);
    if !manifest.min_app_version.is_empty() {
        let required = parse_semver(&manifest.min_app_version).ok_or_else(|| {
            format!(
                "minAppVersion „{}“ ist keine Versionsnummer (z. B. 0.3.0).",
                manifest.min_app_version
            )
        })?;
        if let Some(current) = parse_semver(app_version) {
            if current < required {
                return Err(format!(
                    "Dieses Add-on braucht eine neuere VisuTeX-Version (mindestens {}).",
                    manifest.min_app_version
                ));
            }
        }
    }
    manifest.api_version = clean(&manifest.api_version, 12);
    let Some(run) = manifest.run.as_mut() else {
        if !manifest.api_version.is_empty() {
            return Err("„apiVersion“ ist nur zusammen mit „run“ erlaubt.".into());
        }
        if !manifest.commands.is_empty()
            || !manifest.events.is_empty()
            || !manifest.requires.is_empty()
            || !manifest.settings.is_empty()
        {
            return Err(
                "„commands“, „events“, „requires“ und „settings“ gehören zu Add-ons mit „run“."
                    .into(),
            );
        }
        return Ok(());
    };

    // apiVersion
    let api = parse_api_version(&manifest.api_version).ok_or_else(|| {
        "Mit „run“ ist „apiVersion“ als „Haupt.Neben“ Pflicht (z. B. \"1.0\").".to_string()
    })?;
    if !api_compatible(api, API_VERSION) {
        return Err(format!(
            "Dieses Add-on braucht eine neuere VisuTeX-Version (API {}.{}; diese Version bietet {}.{}).",
            api.0, api.1, API_VERSION.0, API_VERSION.1
        ));
    }

    // run
    if run.cwd.is_empty() {
        run.cwd = "addon".into();
    }
    if !matches!(run.cwd.as_str(), "addon" | "data") {
        return Err("run.cwd muss „addon“ oder „data“ sein.".into());
    }
    if run.start.is_empty() {
        run.start = "onActivate".into();
    }
    if !START_MODES.contains(&run.start.as_str()) {
        return Err("run.start muss „onActivate“ oder „onCommand“ sein.".into());
    }
    if run.platforms.is_empty() {
        return Err(
            "run braucht mindestens einen Start (z. B. „windows“, „linux“ oder „default“).".into(),
        );
    }
    if run.env.len() > MAX_ENV {
        return Err(format!("run.env: höchstens {MAX_ENV} Variablen."));
    }
    for (key, value) in &run.env {
        if !valid_env_key(key) || key.starts_with("VISUTEX_") {
            return Err(format!(
                "run.env: ungültiger oder reservierter Name „{}“ (erlaubt: A–Z, 0–9, „_“; „VISUTEX_…“ setzt VisuTeX selbst).",
                clean(key, 40)
            ));
        }
        if value.len() > 4096 || value.contains('\0') {
            return Err(format!("run.env: Wert von „{key}“ ist zu lang."));
        }
        check_placeholders(value, "run.env")?;
    }
    for (key, platform) in run.platforms.iter_mut() {
        if !valid_platform_key(key) {
            return Err(format!(
                "run: unbekannter Eintrag „{}“ (erlaubt: windows, linux, macos, default, jeweils auch mit -x64/-arm64).",
                clean(key, 40)
            ));
        }
        validate_platform_run(key, platform)?;
    }

    // requires
    if manifest.requires.len() > MAX_REQUIRES {
        return Err(format!("requires: höchstens {MAX_REQUIRES} Einträge."));
    }
    for requirement in &mut manifest.requires {
        for (field, label) in [
            (&requirement.command, "command"),
            (&requirement.windows_command, "windowsCommand"),
            (&requirement.linux_command, "linuxCommand"),
        ] {
            if (label == "command" || !field.is_empty()) && !is_bare_program(field) {
                return Err(format!(
                    "requires.{label} muss ein Programmname sein (z. B. python3): „{}“",
                    clean(field, 40)
                ));
            }
        }
        requirement.name = clean(&requirement.name, 80);
        if requirement.name.is_empty() {
            requirement.name = requirement.command.clone();
        }
        requirement.hint = clean(&requirement.hint, 200);
    }

    // commands
    if manifest.commands.len() > MAX_COMMANDS {
        return Err(format!("commands: höchstens {MAX_COMMANDS} Befehle."));
    }
    let mut command_ids: Vec<String> = Vec::new();
    let default_group = manifest.name.clone();
    for command in &mut manifest.commands {
        if command_ids.contains(&command.id) {
            return Err(format!(
                "Ungültige oder doppelte Befehls-ID „{}“.",
                clean(&command.id, 40)
            ));
        }
        normalize_command(command, &default_group, true)?;
        command_ids.push(command.id.clone());
    }

    // events
    let mut events: Vec<String> = Vec::new();
    for event in &manifest.events {
        if !EVENT_NAMES.contains(&event.as_str()) {
            return Err(format!(
                "Unbekanntes Ereignis „{}“ (bekannt: {}).",
                clean(event, 40),
                EVENT_NAMES.join(", ")
            ));
        }
        if !events.contains(event) {
            events.push(event.clone());
        }
    }
    manifest.events = events;

    // settings
    if manifest.settings.len() > MAX_SETTINGS {
        return Err(format!("settings: höchstens {MAX_SETTINGS} Felder."));
    }
    let mut keys: Vec<String> = Vec::new();
    for setting in &mut manifest.settings {
        validate_setting(setting)?;
        if keys.contains(&setting.key) {
            return Err(format!("Doppelte Einstellung „{}“.", setting.key));
        }
        keys.push(setting.key.clone());
    }
    Ok(())
}

/// Prüft und bereinigt einen Befehl (Manifest `commands` und dynamisch per `commands.register`):
/// gültige ID, Titel (≤ 60, sonst die ID), Gruppe (≤ 40, sonst `default_group`), Symbol (Textsymbol
/// ≤ 4 Zeichen; SVG-Pfad im Add-on nur mit `allow_svg`), Orte (`ribbon`/`palette`, leer = beide),
/// Ansicht (`visual`/`code`/`any`).
pub fn normalize_command(
    command: &mut CommandSpec,
    default_group: &str,
    allow_svg: bool,
) -> Result<(), String> {
    if !is_valid_id(&command.id) {
        return Err(format!(
            "Ungültige oder doppelte Befehls-ID „{}“.",
            clean(&command.id, 40)
        ));
    }
    command.title = clean(&command.title, 60);
    if command.title.is_empty() {
        command.title = command.id.clone();
    }
    command.group = clean(&command.group, 40);
    if command.group.is_empty() {
        command.group = clean(default_group, 40);
    }
    command.icon = command.icon.trim().replace('\\', "/");
    if is_svg_icon(&command.icon) {
        if !allow_svg {
            return Err(format!(
                "Befehl „{}“: dynamische Befehle haben nur Textsymbole (keine SVG-Datei).",
                command.id
            ));
        }
        if !is_safe_relative_path(&command.icon) || command.icon.len() > 200 {
            return Err(format!(
                "Unzulässiger Symbolpfad „{}“ im Befehl „{}“.",
                command.icon, command.id
            ));
        }
    } else {
        command.icon = clean(&command.icon, 4);
    }
    let mut places: Vec<String> = Vec::new();
    for place in &command.places {
        if !COMMAND_PLACES.contains(&place.as_str()) {
            return Err(format!(
                "Befehl „{}“: unbekannter Ort „{}“ (erlaubt: ribbon, palette).",
                command.id,
                clean(place, 20)
            ));
        }
        if !places.contains(place) {
            places.push(place.clone());
        }
    }
    if places.is_empty() {
        places = COMMAND_PLACES
            .iter()
            .map(|place| place.to_string())
            .collect();
    }
    command.places = places;
    if command.mode.is_empty() {
        command.mode = "any".into();
    }
    if !COMMAND_MODES.contains(&command.mode.as_str()) {
        return Err(format!(
            "Befehl „{}“: mode muss visual, code oder any sein.",
            command.id
        ));
    }
    command.shortcut = clean(&command.shortcut, 40);
    Ok(())
}

/// Prüft einen Wert gegen ein Einstellungsfeld (`settings.set`, `ui.input`, Verwaltung). Liefert den
/// bereinigten Wert (Zahl als JSON-Zahl, Text ≤ 4096 Zeichen) oder eine Meldung für `-32602`.
pub fn check_setting_value(setting: &SettingSpec, value: &Value) -> Result<Value, String> {
    let wrong = |expected: &str| {
        format!(
            "„{}“ erwartet {expected}, erhalten: {}.",
            setting.key,
            match value {
                Value::Null => "null",
                Value::Bool(_) => "Wahrheitswert",
                Value::Number(_) => "Zahl",
                Value::String(_) => "Text",
                Value::Array(_) => "Liste",
                Value::Object(_) => "Objekt",
            }
        )
    };
    match setting.kind.as_str() {
        "string" | "secret" => match value {
            Value::String(text) if text.chars().count() <= 4096 => Ok(value.clone()),
            Value::String(_) => Err(format!("„{}“ ist länger als 4096 Zeichen.", setting.key)),
            _ => Err(wrong("einen Text")),
        },
        "boolean" => match value {
            Value::Bool(_) => Ok(value.clone()),
            _ => Err(wrong("einen Wahrheitswert (true/false)")),
        },
        "number" => {
            let number = value
                .as_f64()
                .filter(|number| number.is_finite())
                .ok_or_else(|| wrong("eine Zahl"))?;
            if setting.min.is_some_and(|min| number < min)
                || setting.max.is_some_and(|max| number > max)
            {
                return Err(format!(
                    "„{}“ liegt außerhalb des erlaubten Bereichs ({} bis {}).",
                    setting.key,
                    setting.min.map_or("–".to_string(), |min| min.to_string()),
                    setting.max.map_or("–".to_string(), |max| max.to_string())
                ));
            }
            Ok(value.clone())
        }
        "choice" => match value {
            Value::String(text) if setting.choices.contains(text) => Ok(value.clone()),
            Value::String(_) => Err(format!(
                "„{}“ muss einer dieser Werte sein: {}.",
                setting.key,
                setting.choices.join(", ")
            )),
            _ => Err(wrong("einen Text aus der Auswahl")),
        },
        other => Err(format!(
            "„{}“ hat den unbekannten Typ „{}“.",
            setting.key,
            clean(other, 20)
        )),
    }
}

/// Prüft und bereinigt ein Einstellungsfeld (Manifest `settings`, Felder von `ui.input`).
pub fn validate_setting(setting: &mut SettingSpec) -> Result<(), String> {
    let valid_key = (1..=64).contains(&setting.key.len())
        && setting
            .key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !valid_key {
        return Err(format!(
            "Ungültiger Einstellungsschlüssel „{}“.",
            clean(&setting.key, 40)
        ));
    }
    if !SETTING_TYPES.contains(&setting.kind.as_str()) {
        return Err(format!(
            "Einstellung „{}“: type muss string, number, boolean, choice oder secret sein.",
            setting.key
        ));
    }
    setting.label = clean(&setting.label, 80);
    if setting.label.is_empty() {
        setting.label = setting.key.clone();
    }
    let key = setting.key.clone();
    let bad_default = || {
        format!(
            "Einstellung „{key}“: „default“ passt nicht zum Typ „{}“.",
            setting.kind
        )
    };
    match setting.kind.as_str() {
        "string" | "secret" => match &setting.default {
            Value::Null => setting.default = Value::String(String::new()),
            Value::String(text) if text.len() <= 4096 => {}
            _ => return Err(bad_default()),
        },
        "boolean" => match &setting.default {
            Value::Null => setting.default = Value::Bool(false),
            Value::Bool(_) => {}
            _ => return Err(bad_default()),
        },
        "number" => {
            let finite = |value: Option<f64>| value.is_none_or(f64::is_finite);
            if !finite(setting.min) || !finite(setting.max) {
                return Err(format!(
                    "Einstellung „{key}“: min/max müssen endliche Zahlen sein."
                ));
            }
            if let (Some(min), Some(max)) = (setting.min, setting.max) {
                if min > max {
                    return Err(format!("Einstellung „{key}“: min ist größer als max."));
                }
            }
            match &setting.default {
                Value::Null => {
                    let mut value = 0.0f64;
                    if let Some(min) = setting.min {
                        value = value.max(min);
                    }
                    if let Some(max) = setting.max {
                        value = value.min(max);
                    }
                    setting.default = Value::from(value);
                }
                Value::Number(number) => {
                    let value = number.as_f64().unwrap_or(f64::NAN);
                    if !value.is_finite()
                        || setting.min.is_some_and(|min| value < min)
                        || setting.max.is_some_and(|max| value > max)
                    {
                        return Err(format!(
                            "Einstellung „{key}“: „default“ liegt außerhalb von min/max."
                        ));
                    }
                }
                _ => return Err(bad_default()),
            }
        }
        _ => {
            // choice
            if setting.choices.is_empty() || setting.choices.len() > 50 {
                return Err(format!(
                    "Einstellung „{key}“: „choices“ braucht 1–50 Einträge."
                ));
            }
            for choice in &mut setting.choices {
                *choice = clean(choice, 80);
            }
            match &setting.default {
                Value::Null => {
                    setting.default =
                        Value::String(setting.choices.first().cloned().unwrap_or_default());
                }
                Value::String(text) if setting.choices.contains(text) => {}
                _ => return Err(bad_default()),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_manifest() {
        let manifest = parse_manifest(
            r#"{ "id": "elektrotechnik", "name": "Elektrotechnik", "texFiles": ["tex/mein.sty"],
                 "preamble": ["\\usepackage{siunitx}"],
                 "snippets": [{ "id": "si", "name": "SI-Einheit", "kind": "inline", "latex": "\\SI{1}{\\ohm}" }],
                 "ribbon": [{ "label": "Widerstand", "icon": "Ω", "snippet": "si" }] }"#,
        )
        .unwrap();
        assert_eq!(manifest.version, "1.0.0");
        assert_eq!(manifest.ribbon[0].group, "Elektrotechnik");

        assert!(parse_manifest(r#"{ "id": "Böse ID" }"#).is_err());
        assert!(parse_manifest(r#"{ "id": "x", "texFiles": ["../x.sty"] }"#).is_err());
        assert!(
            parse_manifest(r#"{ "id": "x", "preamble": ["\\immediate\\write18{rm -rf /}"] }"#)
                .is_err()
        );
        assert!(parse_manifest(
            r#"{ "id": "x", "ribbon": [{ "label": "a", "snippet": "fehlt" }] }"#
        )
        .is_err());
    }

    #[test]
    fn accepts_svg_icons_and_rejects_unsafe_ones() {
        let manifest = parse_manifest(
            r#"{ "id": "x", "icon": "icons/addon.svg",
                 "snippets": [{ "id": "a", "latex": "a" }, { "id": "b", "latex": "b" }],
                 "ribbon": [{ "label": "A", "icon": "icons\\a.svg", "snippet": "a" },
                            { "label": "B", "icon": "Ωmega", "snippet": "b" }] }"#,
        )
        .unwrap();
        assert_eq!(manifest.ribbon[0].icon, "icons/a.svg");
        assert_eq!(manifest.ribbon[1].icon, "Ωmeg");
        assert_eq!(
            manifest.icon_files(),
            vec!["icons/addon.svg", "icons/a.svg"]
        );
        assert!(parse_manifest(r#"{ "id": "x", "icon": "logo.png" }"#).is_err());
        assert!(parse_manifest(r#"{ "id": "x", "icon": "../fremd.svg" }"#).is_err());

        let good = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><use href="#p"/><path id="p" d="M0 0h24" stroke="currentColor"/></svg>"##;
        assert!(check_svg_icon("gut.svg", good).is_ok());
        assert!(check_svg_icon("x.svg", b"<svg><script>alert(1)</script></svg>").is_err());
        assert!(check_svg_icon(
            "x.svg",
            br#"<svg onload="x"><image href="https://example.org/a.png"/></svg>"#
        )
        .is_err());
        assert!(check_svg_icon("x.svg", b"kein svg").is_err());
        assert!(check_svg_icon("x.svg", br#"<svg onload="alert(1)"/>"#).is_err());
        assert!(check_svg_icon("x.svg", br#"<svg><g font="Monotype"/></svg>"#).is_ok());
        assert!(check_svg_icon("x.svg", &vec![b' '; MAX_ICON_BYTES + 1]).is_err());
    }

    // ------------------------------------------------------------ Add-ons mit Code (AD-1)

    fn code_manifest(extra: &str) -> String {
        format!(
            r#"{{ "id": "wz", "name": "Wortzähler", "apiVersion": "1.0",
                 "run": {{ "windows": {{ "command": "py", "args": ["-3", "${{addonDir}}/main.py"] }},
                           "linux": {{ "command": "python3", "args": ["${{addonDir}}/main.py"] }} }}
                 {extra} }}"#
        )
    }

    /// Das MCP-Add-on (`addons/visutex-mcp`, eigenes Programm, nicht gelinkt) muss ein gültiges
    /// Code-Manifest behalten: Befehle der Statuszeile, Einstellungen mit Vorgaben, alle Plattformen.
    #[test]
    fn mcp_addon_manifest_is_valid() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let Ok(text) = std::fs::read_to_string(root.join("../addons/visutex-mcp/addon.json"))
        else {
            return;
        };
        let manifest = parse_manifest(&text).unwrap_or_else(|error| panic!("{error}"));
        assert!(manifest.has_code());
        for (os, arch) in [
            ("windows", "x86_64"),
            ("linux", "x86_64"),
            ("linux", "aarch64"),
        ] {
            let run = manifest.resolve_run(os, arch).unwrap();
            assert_eq!(run.args, vec!["dienst"]);
        }
        let ids: Vec<&str> = manifest.commands.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["einrichten", "verbindungen", "trennen"]);
        let defaults: Vec<(&str, &Value)> = manifest
            .settings
            .iter()
            .map(|s| (s.key.as_str(), &s.default))
            .collect();
        assert_eq!(
            defaults,
            vec![
                ("schreiben", &Value::Bool(true)),
                ("kompilieren", &Value::Bool(true)),
                ("projektdateienSchreiben", &Value::Bool(false)),
                ("fenster", &Value::String("aktiv".into())),
            ]
        );
    }

    #[test]
    fn existing_declarative_addons_load_unchanged() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut files = vec![root.join("../docs/addon-beispiel/hinweisboxen/addon.json")];
        if let Ok(entries) = std::fs::read_dir(root.join("resources/addons")) {
            files.extend(entries.flatten().map(|e| e.path().join("addon.json")));
        }
        let mut loaded = 0;
        for file in files {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let manifest = parse_manifest(&text)
                .unwrap_or_else(|error| panic!("{} lädt nicht: {error}", file.display()));
            assert!(!manifest.has_code(), "{}", file.display());
            assert!(manifest.api_version.is_empty() && manifest.commands.is_empty());
            // unverändert serialisiert: keine neuen Felder für alte Add-ons
            let json = serde_json::to_value(&manifest).unwrap();
            for key in [
                "apiVersion",
                "run",
                "commands",
                "events",
                "requires",
                "settings",
            ] {
                assert!(json.get(key).is_none(), "{key} in {}", file.display());
            }
            loaded += 1;
        }
        assert!(loaded >= 2, "mitgelieferte Add-ons nicht gefunden");
    }

    #[test]
    fn accepts_code_manifest_and_applies_defaults() {
        let manifest = parse_manifest(&code_manifest(
            r#", "minAppVersion": "0.2.0",
                 "requires": [{ "command": "python3", "windowsCommand": "py", "name": "Python 3" }],
                 "commands": [{ "id": "zaehlen", "title": "Wörter zählen", "icon": "icons/z.svg" }],
                 "events": ["documentSaved", "documentSaved", "compileFinished"],
                 "settings": [
                   { "key": "min", "type": "number", "label": "Mindestlänge", "default": 1, "min": 1, "max": 50 },
                   { "key": "modus", "type": "choice", "choices": ["a", "b"] },
                   { "key": "token", "type": "secret" } ]"#,
        ))
        .unwrap();
        assert!(manifest.has_code());
        let run = manifest.run.as_ref().unwrap();
        assert_eq!(
            (run.cwd.as_str(), run.start.as_str()),
            ("addon", "onActivate")
        );
        let command = &manifest.commands[0];
        assert_eq!(command.group, "Wortzähler");
        assert_eq!(command.places, vec!["ribbon", "palette"]);
        assert_eq!(command.mode, "any");
        assert_eq!(manifest.events, vec!["documentSaved", "compileFinished"]);
        assert_eq!(manifest.settings[1].default, "a");
        assert_eq!(manifest.settings[2].default, "");
        assert_eq!(manifest.icon_files(), vec!["icons/z.svg"]);
        // Rundlauf der Serialisierung
        let json = serde_json::to_string(&manifest).unwrap();
        assert_eq!(parse_manifest(&json).unwrap(), manifest);
    }

    #[test]
    fn rejects_invalid_code_fields() {
        let bad = |extra: &str| parse_manifest(&code_manifest(extra)).is_err();
        assert!(bad(r#", "events": ["unbekannt"]"#));
        assert!(bad(r#", "commands": [{ "id": "A B" }]"#));
        assert!(bad(r#", "commands": [{ "id": "a" }, { "id": "a" }]"#));
        assert!(bad(r#", "commands": [{ "id": "a", "places": ["menu"] }]"#));
        assert!(bad(r#", "commands": [{ "id": "a", "mode": "x" }]"#));
        assert!(bad(r#", "settings": [{ "key": "a", "type": "zahl" }]"#));
        assert!(bad(
            r#", "settings": [{ "key": "a", "type": "number", "min": 5, "max": 1 }]"#
        ));
        assert!(bad(
            r#", "settings": [{ "key": "a", "type": "number", "default": 99, "max": 5 }]"#
        ));
        assert!(bad(r#", "settings": [{ "key": "a", "type": "choice" }]"#));
        assert!(bad(
            r#", "settings": [{ "key": "a", "type": "boolean", "default": "ja" }]"#
        ));
        assert!(bad(
            r#", "settings": [{ "key": "a", "type": "string" }, { "key": "a", "type": "string" }]"#
        ));
        assert!(bad(r#", "requires": [{ "command": "../x" }]"#));
        assert!(bad(r#", "minAppVersion": "abc""#));
        assert!(bad(r#", "minAppVersion": "99.0.0""#));
        // Grenzen
        let many: Vec<String> = (0..101).map(|i| format!(r#"{{ "id": "c{i}" }}"#)).collect();
        assert!(bad(&format!(r#", "commands": [{}]"#, many.join(","))));
        let many: Vec<String> = (0..51)
            .map(|i| format!(r#"{{ "key": "k{i}", "type": "string" }}"#))
            .collect();
        assert!(bad(&format!(r#", "settings": [{}]"#, many.join(","))));
        // genau an der Grenze gültig
        let exact: Vec<String> = (0..100).map(|i| format!(r#"{{ "id": "c{i}" }}"#)).collect();
        assert!(!bad(&format!(r#", "commands": [{}]"#, exact.join(","))));
    }

    #[test]
    fn api_version_rules() {
        // fehlend, Minor zu hoch, Major fremd, ohne run verboten
        let without = r#"{ "id": "x", "run": { "default": { "command": "node" } } }"#;
        assert!(parse_manifest(without).is_err());
        let with = |api: &str| {
            parse_manifest(&format!(
                r#"{{ "id": "x", "apiVersion": "{api}", "run": {{ "default": {{ "command": "node" }} }} }}"#
            ))
        };
        assert!(with("1.0").is_ok());
        let error = with("1.1").unwrap_err();
        assert!(error.contains("neuere VisuTeX-Version"), "{error}");
        assert!(with("2.0").is_err());
        assert!(with("1").is_err());
        assert!(with("1.x").is_err());
        assert!(with("").is_err());
        assert!(parse_manifest(r#"{ "id": "x", "apiVersion": "1.0" }"#).is_err());
        assert!(parse_manifest(r#"{ "id": "x", "events": ["documentSaved"] }"#).is_err());
        assert_eq!(parse_api_version("1.0"), Some((1, 0)));
        assert_eq!(parse_api_version(" 12.34 "), Some((12, 34)));
        assert_eq!(parse_api_version("1.0.0"), None);
        assert!(api_compatible((1, 0), (1, 2)) && !api_compatible((1, 3), (1, 2)));
        assert!(!api_compatible((2, 0), (1, 9)));
        assert_eq!(API_VERSION, (1, 0));
    }

    #[test]
    fn min_app_version_compares_semver() {
        let manifest = |min: &str| {
            let mut manifest = parse_manifest(r#"{ "id": "x" }"#).unwrap();
            manifest.min_app_version = min.into();
            manifest
        };
        assert!(validate_for_app(manifest("0.3.0"), "0.3.0").is_ok());
        assert!(validate_for_app(manifest("0.3.0"), "0.10.1").is_ok());
        assert!(validate_for_app(manifest("0.3.1"), "0.3.0").is_err());
        assert!(validate_for_app(manifest("1"), "0.9.9").is_err());
        assert!(validate_for_app(manifest("0.3"), "0.3.0-beta.1").is_ok());
        assert_eq!(parse_semver("v1.2.3-rc1+x"), Some((1, 2, 3)));
        assert_eq!(parse_semver("1.2.3.4"), None);
        assert_eq!(parse_semver(""), None);
    }

    #[test]
    fn run_command_rules() {
        let command = |command: &str| {
            parse_manifest(&format!(
                r#"{{ "id": "x", "apiVersion": "1.0", "run": {{ "default": {{ "command": "{command}" }} }} }}"#
            ))
        };
        assert!(command("python3").is_ok());
        assert!(command("py").is_ok());
        assert!(command("bin/tool").is_ok());
        assert!(command("bin\\\\tool${exe}").is_ok());
        assert!(command("../tool").is_err());
        assert!(command("bin/../../tool").is_err());
        assert!(command("/usr/bin/python3").is_err());
        assert!(command("C:/Python/python.exe").is_err());
        assert!(command("C:\\\\Python\\\\python.exe").is_err());
        assert!(command("tool.bat").is_err());
        assert!(command("bin/TOOL.CMD").is_err());
        assert!(command("").is_err());
        assert!(command("py thon").is_err());
        assert!(command("$HOME").is_err());
        assert!(command("${addonDir}/x").is_err());
        assert!(command("bin/").is_err());
    }

    #[test]
    fn run_env_args_and_keys_are_checked() {
        let run = |run_extra: &str, args: &str| {
            parse_manifest(&format!(
                r#"{{ "id": "x", "apiVersion": "1.0",
                     "run": {{ "default": {{ "command": "node", "args": {args} }} {run_extra} }} }}"#
            ))
        };
        assert!(run(
            "",
            r#"["${addonDir}/m.js", "${os}-${arch}${exe}", "$HOME"]"#
        )
        .is_ok());
        assert!(run("", r#"["${unbekannt}"]"#).is_err());
        assert!(run(r#", "env": { "PYTHONIOENCODING": "utf-8" }"#, "[]").is_ok());
        assert!(run(r#", "env": { "python": "x" }"#, "[]").is_err());
        assert!(run(r#", "env": { "1A": "x" }"#, "[]").is_err());
        assert!(run(r#", "env": { "VISUTEX_DATA_DIR": "x" }"#, "[]").is_err());
        assert!(run(r#", "env": { "A": "${nix}" }"#, "[]").is_err());
        assert!(run(r#", "cwd": "data", "start": "onCommand""#, "[]").is_ok());
        assert!(run(r#", "cwd": "root""#, "[]").is_err());
        assert!(run(r#", "start": "immer""#, "[]").is_err());
        let env: Vec<String> = (0..51).map(|i| format!(r#""K{i}": "v""#)).collect();
        assert!(run(&format!(r#", "env": {{ {} }}"#, env.join(",")), "[]").is_err());
        let args: Vec<String> = (0..101).map(|_| r#""a""#.to_string()).collect();
        assert!(run("", &format!("[{}]", args.join(","))).is_err());
        // Plattformschlüssel
        assert!(parse_manifest(
            r#"{ "id": "x", "apiVersion": "1.0", "run": { "beos": { "command": "x" } } }"#
        )
        .is_err());
        assert!(
            parse_manifest(r#"{ "id": "x", "apiVersion": "1.0", "run": { "cwd": "data" } }"#)
                .is_err()
        );
    }

    #[test]
    fn unknown_top_level_fields_are_rejected_but_notes_allowed() {
        let error = parse_manifest(r#"{ "id": "x", "zukunft": 1 }"#).unwrap_err();
        assert!(error.contains("neuere VisuTeX-Version") && error.contains("zukunft"));
        assert!(
            parse_manifest(r#"{ "id": "x", "$schema": "a.json", "_kommentar": "hi" }"#).is_ok()
        );
        assert!(parse_manifest("[]").is_err());
        assert!(parse_manifest("\u{feff}{ \"id\": \"x\" }").is_ok());
    }

    #[test]
    fn selects_platform_in_order() {
        let manifest = parse_manifest(
            r#"{ "id": "x", "apiVersion": "1.0", "run": {
                 "windows-x64": { "command": "a" }, "windows": { "command": "b" },
                 "linux": { "command": "c" }, "default": { "command": "d" } } }"#,
        )
        .unwrap();
        let pick = |os: &str, arch: &str| manifest.resolve_run(os, arch).map(|r| r.command.clone());
        assert_eq!(pick("windows", "x64").as_deref(), Some("a"));
        assert_eq!(pick("windows", "x86_64").as_deref(), Some("a"));
        assert_eq!(pick("windows", "aarch64").as_deref(), Some("b"));
        assert_eq!(pick("linux", "x86_64").as_deref(), Some("c"));
        assert_eq!(pick("macos", "aarch64").as_deref(), Some("d"));
        let no_default = parse_manifest(
            r#"{ "id": "x", "apiVersion": "1.0", "run": { "linux": { "command": "c" } } }"#,
        )
        .unwrap();
        assert!(no_default.resolve_run("windows", "x64").is_none());
        assert!(parse_manifest(r#"{ "id": "x" }"#)
            .unwrap()
            .resolve_run("linux", "x64")
            .is_none());
        assert!(!current_os().is_empty() && !current_arch().is_empty());
    }

    #[test]
    fn substitutes_placeholders_once() {
        let values = Substitutions::new("C:/A/x", "C:/D/x", "windows", "x86_64");
        assert_eq!(
            substitute(
                "${addonDir}/main.py|${dataDir}|${os}-${arch}|bin${exe}",
                &values
            ),
            "C:/A/x/main.py|C:/D/x|windows-x64|bin.exe"
        );
        let linux = Substitutions::new("/a", "/d", "linux", "aarch64");
        assert_eq!(substitute("t${exe}-${arch}", &linux), "t-arm64");
        // unbekannt/unvollständig bleibt, Werte werden nicht erneut ausgewertet
        assert_eq!(
            substitute("${nix} $HOME ${addonDir", &linux),
            "${nix} $HOME ${addonDir"
        );
        let tricky = Substitutions::new("${dataDir}", "D", "linux", "x64");
        assert_eq!(substitute("${addonDir}", &tricky), "${dataDir}");
        assert_eq!(substitute("äö${os}ü", &linux), "äölinuxü");
    }

    #[test]
    fn dynamic_commands_are_normalized_without_svg() {
        let mut command = CommandSpec {
            id: "zaehlen".into(),
            title: "  Wörter\nzählen ".into(),
            icon: "Σ12345".into(),
            ..CommandSpec::default()
        };
        normalize_command(&mut command, "Wortzähler", false).unwrap();
        assert_eq!(command.title, "Wörter zählen");
        assert_eq!(command.group, "Wortzähler");
        assert_eq!(command.icon, "Σ123");
        assert_eq!(command.places, vec!["ribbon", "palette"]);
        assert_eq!(command.mode, "any");
        let mut svg = CommandSpec {
            id: "a".into(),
            icon: "icons/a.svg".into(),
            ..CommandSpec::default()
        };
        assert!(normalize_command(&mut svg.clone(), "", false).is_err());
        assert!(normalize_command(&mut svg, "", true).is_ok());
        for bad in [
            CommandSpec {
                id: "Groß".into(),
                ..CommandSpec::default()
            },
            CommandSpec {
                id: "a".into(),
                places: vec!["menu".into()],
                ..CommandSpec::default()
            },
            CommandSpec {
                id: "a".into(),
                mode: "folien".into(),
                ..CommandSpec::default()
            },
        ] {
            assert!(normalize_command(&mut bad.clone(), "", false).is_err());
        }
    }

    #[test]
    fn setting_values_are_checked_against_the_schema() {
        let spec = |kind: &str| SettingSpec {
            key: "k".into(),
            kind: kind.into(),
            min: Some(1.0),
            max: Some(10.0),
            choices: vec!["a".into(), "b".into()],
            ..SettingSpec::default()
        };
        use serde_json::json;
        assert!(check_setting_value(&spec("string"), &json!("x")).is_ok());
        assert!(check_setting_value(&spec("secret"), &json!(3)).is_err());
        assert!(check_setting_value(&spec("string"), &json!("x".repeat(4097))).is_err());
        assert!(check_setting_value(&spec("boolean"), &json!(true)).is_ok());
        assert!(check_setting_value(&spec("boolean"), &json!("true")).is_err());
        assert!(check_setting_value(&spec("number"), &json!(5)).is_ok());
        assert!(check_setting_value(&spec("number"), &json!(0.5)).is_err());
        assert!(check_setting_value(&spec("number"), &json!(11)).is_err());
        assert!(check_setting_value(&spec("number"), &json!("5")).is_err());
        assert!(check_setting_value(&spec("choice"), &json!("b")).is_ok());
        assert!(check_setting_value(&spec("choice"), &json!("c")).is_err());
        assert!(check_setting_value(&spec("choice"), &Value::Null).is_err());
    }
}
