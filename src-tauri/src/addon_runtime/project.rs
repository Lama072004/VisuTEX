//! Projektdateien für Code-Add-ons (Plan R1, A.4.7 `project.*`; Aufgabe AD-10).
//!
//! Jeder Pfad läuft über `core::addon_api::project_path` (relativ, keine Laufwerke/UNC/`..`/NUL, nach
//! `canonicalize` innerhalb des kanonischen Projektordners – Verknüpfungen nach außen, Windows-Kurznamen
//! und Groß/Klein eingeschlossen). Zusätzlich:
//!
//! - **Lesen** ≤ 16 MB je Aufruf (`offset`/`length` für größere Dateien), Text wie `files::read_text`
//!   (BOM, UTF-16, Windows-1252-Rückfall) oder Base64.
//! - **Schreiben** atomar (`files::write_bytes_atomic`), ≤ 16 MB; das geöffnete Hauptdokument des Fensters
//!   → `FileIsOpenDocument`; versteckte Pfadteile (`.…`, z. B. VisuTeX-Zwischendateien, `.git`) und
//!   Ordner als Ziel sind gesperrt; fehlende Ordner nur mit `createDirs`.
//! - **Umbenennen** nur innerhalb des Projektordners, Ziel darf nicht existieren, nur Dateien.
//! - **Auflisten** ohne versteckte Dateien/Ordner, Verknüpfungen nur, wenn ihr Ziel eine Datei im Projekt
//!   ist (verknüpfte Ordner werden nicht betreten), höchstens 5000 Einträge, Tiefe ≤ 32.
//!
//! Restrisiko (dokumentiert, Plan D.3 Punkt 2): Zwischen Prüfen und Schreiben kann ein anderer Prozess
//! einen Ordner durch eine Verknüpfung ersetzen (Wettlauf); VisuTeX selbst tut das nie. Löschen gibt es
//! nicht (Projektregel: Nutzerdateien löscht nur der Nutzer). Panikfrei.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use crate::core::addon_api::project_path;
use crate::core::addon_protocol::{
    ErrorCode, FileEncoding, ProjectListParams, ProjectReadParams, ProjectRenameParams,
    ProjectWriteParams, RpcError, MAX_LIST_FILES, MAX_PROJECT_BYTES,
};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Vorgabe für `project.list` ohne `limit`.
pub const DEFAULT_LIST_FILES: usize = 1000;
/// Höchste Ordnertiefe beim Auflisten.
pub const MAX_LIST_DEPTH: usize = 32;
/// Höchstzahl durchsuchter Ordnereinträge je `project.list` (auch die nicht passenden): ein riesiger
/// Baum (`node_modules`, Netzlaufwerk) hält die Anfrage sonst beliebig lange fest (Review 2, N6).
pub const MAX_LIST_SCANNED: usize = 100_000;

fn rpc(code: ErrorCode, text: impl Into<String>) -> RpcError {
    RpcError::new(code, text)
}

fn not_allowed(text: impl Into<String>) -> RpcError {
    rpc(ErrorCode::PathNotAllowed, text)
}

fn short(text: &str) -> String {
    text.chars().take(120).collect()
}

/// Ein Projektordner aus Sicht eines Add-ons: kanonischer Ordner und (falls bekannt) das geöffnete
/// Hauptdokument des Fensters.
#[derive(Clone, Debug)]
pub struct Project {
    root: PathBuf,
    main_document: Option<PathBuf>,
    /// eingebundene Teildateien des Dokuments (kanonisch bzw. unter dem kanonischen Ordner)
    open_files: Vec<PathBuf>,
}

impl Project {
    /// `root` muss existieren; `main_document` darf fehlen (z. B. Projektdatei als ZIP).
    pub fn new(root: &Path, main_document: Option<&Path>) -> Result<Self, RpcError> {
        let root = root.canonicalize().map_err(|_| {
            rpc(
                ErrorCode::NotFound,
                "Der Projektordner ist nicht (mehr) vorhanden.",
            )
        })?;
        if !root.is_dir() {
            return Err(rpc(
                ErrorCode::NotFound,
                "Der Projektordner ist kein Ordner.",
            ));
        }
        let main_document = main_document.and_then(|path| path.canonicalize().ok());
        Ok(Self {
            root,
            main_document,
            open_files: Vec::new(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Pfad relativ zum Projektordner mit `/` als Trenner.
    fn relative(&self, path: &Path) -> String {
        let relative = path.strip_prefix(&self.root).unwrap_or(path);
        relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    }

    fn resolve(&self, relative: &str) -> Result<PathBuf, RpcError> {
        project_path(&self.root, relative).map_err(|error| error.to_rpc())
    }

    /// Eingebundene Teildateien (`\input`/`\include`) des geöffneten Dokuments: sie gehören zum Text im
    /// Fenster und würden beim Speichern still überschrieben (Review 2, H1). Pfade relativ zum Projektordner.
    pub fn with_open_files(mut self, files: &[String]) -> Self {
        for file in files {
            let joined = self.root.join(file.replace('\\', "/"));
            let canonical = joined.canonicalize().unwrap_or(joined);
            if !self.open_files.contains(&canonical) {
                self.open_files.push(canonical);
            }
        }
        self
    }

    fn is_main_document(&self, resolved: &Path) -> bool {
        let canonical = resolved
            .canonicalize()
            .unwrap_or_else(|_| resolved.to_path_buf());
        self.main_document.as_deref() == Some(canonical.as_path())
            || self.open_files.iter().any(|open| open == &canonical)
    }

    /// `resolved` ist kanonisch (bzw. kanonischer Elternordner + neue Namen); sein Pfad relativ zum
    /// Projektordner ist also der wirkliche, auch wenn das Add-on `./` oder `\` schrieb.
    fn check_writable(&self, resolved: &Path) -> Result<(), RpcError> {
        let hidden = self
            .relative(resolved)
            .split('/')
            .any(|segment| segment.starts_with('.'));
        if hidden {
            return Err(not_allowed(
                "Versteckte Dateien und Ordner (Name beginnt mit „.“) dürfen Add-ons nicht ändern.",
            ));
        }
        if self.is_main_document(resolved) {
            return Err(rpc(
                ErrorCode::FileIsOpenDocument,
                "Das ist das geöffnete Hauptdokument (oder eine darin eingebundene Teildatei) – Änderungen daran gehen nur über die Dokument-Methoden (document.*).",
            ));
        }
        Ok(())
    }

    // -------------------------------------------------------------- Auflisten

    pub fn list(&self, params: &ProjectListParams) -> Result<Value, RpcError> {
        self.list_checked(params, &|| false)
    }

    /// Wie [`list`](Self::list); `cancelled` wird je Ordner geprüft (`$/cancelRequest`) und ergibt
    /// `Cancelled`. Bei mehr als [`MAX_LIST_SCANNED`] durchsuchten Einträgen: `truncated`.
    pub fn list_checked(
        &self,
        params: &ProjectListParams,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Value, RpcError> {
        self.list_limited(params, cancelled, MAX_LIST_SCANNED)
    }

    fn list_limited(
        &self,
        params: &ProjectListParams,
        cancelled: &dyn Fn() -> bool,
        max_scanned: usize,
    ) -> Result<Value, RpcError> {
        let limit = params
            .limit
            .unwrap_or(DEFAULT_LIST_FILES)
            .clamp(1, MAX_LIST_FILES);
        let start = match params.dir.as_deref().filter(|dir| !dir.trim().is_empty()) {
            Some(dir) => {
                let resolved = self.resolve(dir)?;
                if !resolved.is_dir() {
                    return Err(rpc(
                        ErrorCode::NotFound,
                        format!("Der Ordner „{}“ ist nicht vorhanden.", short(dir)),
                    ));
                }
                resolved
            }
            None => self.root.clone(),
        };
        let pattern = params
            .glob
            .as_deref()
            .filter(|glob| !glob.trim().is_empty())
            .map(Glob::new);
        let mut files: Vec<Value> = Vec::new();
        let mut truncated = false;
        let mut visited: HashSet<PathBuf> = HashSet::new();
        let mut scanned = 0usize;
        let mut stack: Vec<(PathBuf, usize)> = vec![(start, 0)];
        while let Some((dir, depth)) = stack.pop() {
            if cancelled() {
                return Err(rpc(ErrorCode::Cancelled, "Die Anfrage wurde abgebrochen."));
            }
            if !visited.insert(dir.clone()) {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
            entries.sort_by_key(|entry| entry.file_name());
            let mut subdirs: Vec<PathBuf> = Vec::new();
            for entry in entries {
                scanned = scanned.saturating_add(1);
                if scanned > max_scanned {
                    truncated = true;
                    break;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let path = entry.path();
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                let (is_file, size, modified) = if meta.file_type().is_symlink() {
                    // Verknüpfung: nur Dateien, deren Ziel im Projekt liegt; Ordner nie betreten
                    match path.canonicalize() {
                        Ok(target) if target.starts_with(&self.root) && target.is_file() => {
                            let target_meta = std::fs::metadata(&target).ok();
                            (
                                true,
                                target_meta.as_ref().map_or(0, std::fs::Metadata::len),
                                target_meta.and_then(|meta| meta.modified().ok()),
                            )
                        }
                        _ => continue,
                    }
                } else if meta.is_dir() {
                    if depth < MAX_LIST_DEPTH {
                        subdirs.push(path);
                    }
                    continue;
                } else {
                    (meta.is_file(), meta.len(), meta.modified().ok())
                };
                if !is_file {
                    continue;
                }
                let relative = self.relative(&path);
                if let Some(pattern) = &pattern {
                    if !pattern.matches(&relative) {
                        continue;
                    }
                }
                if files.len() >= limit {
                    truncated = true;
                    break;
                }
                let modified_ms = modified
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX));
                files.push(json!({ "path": relative, "size": size, "modified": modified_ms }));
            }
            if truncated {
                break;
            }
            // Rückwärts auf den Stapel: Unterordner in Namensreihenfolge
            for sub in subdirs.into_iter().rev() {
                stack.push((sub, depth.saturating_add(1)));
            }
        }
        files.sort_by(|a, b| {
            a.get("path")
                .and_then(Value::as_str)
                .cmp(&b.get("path").and_then(Value::as_str))
        });
        Ok(json!({ "files": files, "truncated": truncated }))
    }

    // -------------------------------------------------------------- Lesen

    pub fn read(&self, params: &ProjectReadParams) -> Result<Value, RpcError> {
        let resolved = self.resolve(&params.path)?;
        let meta = std::fs::metadata(&resolved).map_err(|_| {
            rpc(
                ErrorCode::NotFound,
                format!("Die Datei „{}“ ist nicht vorhanden.", short(&params.path)),
            )
        })?;
        if !meta.is_file() {
            return Err(rpc(
                ErrorCode::NotFound,
                format!("„{}“ ist keine Datei.", short(&params.path)),
            ));
        }
        let size = meta.len();
        let offset = params.offset.unwrap_or(0).min(size);
        let available = size.saturating_sub(offset);
        let max = MAX_PROJECT_BYTES as u64;
        let length = match params.length {
            Some(length) => length.min(available),
            None if available > max => {
                return Err(rpc(
                    ErrorCode::TooLarge,
                    format!(
                        "Die Datei ist größer als {} MB – bitte in Teilen lesen (offset/length).",
                        MAX_PROJECT_BYTES / (1024 * 1024)
                    ),
                )
                .with_data(json!({ "size": size, "limit": MAX_PROJECT_BYTES })))
            }
            None => available,
        }
        .min(max);
        let mut file = std::fs::File::open(&resolved).map_err(|error| {
            rpc(
                ErrorCode::InternalError,
                format!("Lesen fehlgeschlagen: {error}"),
            )
        })?;
        file.seek(SeekFrom::Start(offset)).map_err(|error| {
            rpc(
                ErrorCode::InternalError,
                format!("Lesen fehlgeschlagen: {error}"),
            )
        })?;
        let mut bytes = Vec::with_capacity(usize::try_from(length).unwrap_or(0));
        file.take(length).read_to_end(&mut bytes).map_err(|error| {
            rpc(
                ErrorCode::InternalError,
                format!("Lesen fehlgeschlagen: {error}"),
            )
        })?;
        let read = bytes.len() as u64;
        let content = match params.encoding {
            FileEncoding::Utf8 => crate::core::encoding::decode(&bytes).0,
            FileEncoding::Base64 => base64::engine::general_purpose::STANDARD.encode(&bytes),
        };
        Ok(json!({
            "path": self.relative(&resolved),
            "encoding": params.encoding,
            "content": content,
            "size": size,
            "offset": offset,
            "length": read,
            "eof": offset.saturating_add(read) >= size,
        }))
    }

    // -------------------------------------------------------------- Schreiben

    pub fn write(&self, params: &ProjectWriteParams) -> Result<Value, RpcError> {
        let bytes = match params.encoding {
            FileEncoding::Utf8 => params.content.as_bytes().to_vec(),
            FileEncoding::Base64 => base64::engine::general_purpose::STANDARD
                .decode(params.content.trim())
                .map_err(|error| {
                    rpc(
                        ErrorCode::InvalidParams,
                        format!("„content“ ist kein gültiges Base64: {error}"),
                    )
                })?,
        };
        if bytes.len() > MAX_PROJECT_BYTES {
            return Err(rpc(
                ErrorCode::TooLarge,
                format!(
                    "Höchstens {} MB je Aufruf.",
                    MAX_PROJECT_BYTES / (1024 * 1024)
                ),
            ));
        }
        let resolved = self.resolve(&params.path)?;
        self.check_writable(&resolved)?;
        if resolved.is_dir() {
            return Err(rpc(
                ErrorCode::InvalidParams,
                format!("„{}“ ist ein Ordner.", short(&params.path)),
            ));
        }
        let parent_missing = resolved.parent().is_some_and(|parent| !parent.is_dir());
        if parent_missing && !params.create_dirs {
            return Err(rpc(
                ErrorCode::NotFound,
                "Der Zielordner fehlt – mit „createDirs: true“ wird er angelegt.",
            ));
        }
        let existed = resolved.exists();
        crate::files::write_bytes_atomic(&resolved, &bytes)
            .map_err(|error| rpc(ErrorCode::InternalError, error))?;
        Ok(json!({
            "path": self.relative(&resolved),
            "size": bytes.len(),
            "created": !existed,
        }))
    }

    // -------------------------------------------------------------- Umbenennen

    pub fn rename(&self, params: &ProjectRenameParams) -> Result<Value, RpcError> {
        let from = self.resolve(&params.from)?;
        let to = self.resolve(&params.to)?;
        let from_meta = std::fs::symlink_metadata(&from).map_err(|_| {
            rpc(
                ErrorCode::NotFound,
                format!("Die Datei „{}“ ist nicht vorhanden.", short(&params.from)),
            )
        })?;
        if !from_meta.is_file() {
            return Err(rpc(
                ErrorCode::InvalidParams,
                "Umbenennen geht nur für Dateien (keine Ordner oder Verknüpfungen).",
            ));
        }
        self.check_writable(&from)?;
        self.check_writable(&to)?;
        // Groß/Klein-Umbenennung derselben Datei (Windows/macOS): das Ziel „existiert“ nur als sie selbst
        let same_file = same_existing_file(&from, &to);
        if !same_file && std::fs::symlink_metadata(&to).is_ok() {
            return Err(exists_error(&params.to));
        }
        if let Some(parent) = to.parent() {
            if !parent.is_dir() {
                if !params.create_dirs {
                    return Err(rpc(
                        ErrorCode::NotFound,
                        "Der Zielordner fehlt – mit „createDirs: true“ wird er angelegt.",
                    ));
                }
                std::fs::create_dir_all(parent).map_err(|error| {
                    rpc(
                        ErrorCode::InternalError,
                        format!("Zielordner nicht anlegbar: {error}"),
                    )
                })?;
            }
        }
        if same_file {
            std::fs::rename(&from, &to)
        } else {
            rename_no_replace(&from, &to)
        }
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                exists_error(&params.to)
            } else {
                rpc(
                    ErrorCode::InternalError,
                    format!("Umbenennen fehlgeschlagen: {error}"),
                )
            }
        })?;
        Ok(json!({ "from": self.relative(&from), "to": self.relative(&to) }))
    }
}

fn exists_error(to: &str) -> RpcError {
    rpc(
        ErrorCode::InvalidParams,
        format!("Das Ziel „{}“ existiert bereits.", short(to)),
    )
}

/// `to` ist dieselbe Datei wie `from`, nur anders geschrieben (Groß/Klein): beide Pfade lösen gleich auf.
fn same_existing_file(from: &Path, to: &Path) -> bool {
    let to_is_link = std::fs::symlink_metadata(to).is_ok_and(|meta| meta.file_type().is_symlink());
    match (from.canonicalize(), to.canonicalize()) {
        (Ok(a), Ok(b)) => a == b && !to_is_link,
        _ => false,
    }
}

/// Benennt um, ohne ein Ziel zu überschreiben – auch nicht, wenn es erst zwischen Prüfung und Umbenennen
/// entsteht (Wettlauf, Review 2 M2): Hartverknüpfung anlegen (schlägt bei vorhandenem Ziel atomar mit
/// `AlreadyExists` fehl), dann den alten Namen entfernen. Dateisysteme ohne Hartverknüpfungen: Prüfen +
/// `rename` (Restrisiko wie zuvor).
fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(from, to) {
        Ok(()) => {
            if let Err(error) = std::fs::remove_file(from) {
                // alten Namen nicht entfernbar: Ergebnis zurücknehmen, damit nichts doppelt bleibt
                let _ = std::fs::remove_file(to);
                return Err(error);
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Err(error),
        Err(_) => {
            if std::fs::symlink_metadata(to).is_ok() {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            std::fs::rename(from, to)
        }
    }
}

// ------------------------------------------------------------------ Muster

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    Literal(char),
    /// `?` – ein Zeichen außer `/`
    One,
    /// `*` – beliebig viele Zeichen außer `/`
    Star,
    /// `**` – beliebig viele Zeichen samt `/`
    Globstar,
    /// `**/` – nichts oder beliebige Ordner mit abschließendem `/`
    GlobstarDir,
}

/// Einfaches Dateimuster für `project.list`: `*`, `?`, `**`, `**/`. Ohne `/` gilt es für den Dateinamen,
/// sonst für den ganzen relativen Pfad. Unter Windows ohne Groß/Klein-Unterscheidung.
#[derive(Clone, Debug)]
pub struct Glob {
    tokens: Vec<Token>,
    name_only: bool,
}

fn fold(text: &str) -> String {
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.to_string()
    }
}

impl Glob {
    pub fn new(pattern: &str) -> Self {
        let pattern = fold(&pattern.replace('\\', "/"));
        let pattern = pattern.trim_start_matches("./");
        let name_only = !pattern.contains('/');
        let chars: Vec<char> = pattern.chars().collect();
        let mut tokens = Vec::new();
        let mut index = 0usize;
        while let Some(&c) = chars.get(index) {
            match c {
                '*' if chars.get(index + 1) == Some(&'*') => {
                    if chars.get(index + 2) == Some(&'/') {
                        tokens.push(Token::GlobstarDir);
                        index += 3;
                    } else {
                        tokens.push(Token::Globstar);
                        index += 2;
                        // weitere `*` direkt dahinter sind bedeutungslos
                        while chars.get(index) == Some(&'*') {
                            index += 1;
                        }
                    }
                }
                '*' => {
                    tokens.push(Token::Star);
                    index += 1;
                }
                '?' => {
                    tokens.push(Token::One);
                    index += 1;
                }
                other => {
                    tokens.push(Token::Literal(other));
                    index += 1;
                }
            }
        }
        Self { tokens, name_only }
    }

    pub fn matches(&self, relative: &str) -> bool {
        let folded = fold(relative);
        let subject = if self.name_only {
            folded.rsplit('/').next().unwrap_or(&folded).to_string()
        } else {
            folded
        };
        let text: Vec<char> = subject.chars().collect();
        let mut failed: HashSet<(usize, usize)> = HashSet::new();
        self.step(0, &text, 0, &mut failed)
    }

    fn step(
        &self,
        token: usize,
        text: &[char],
        at: usize,
        failed: &mut HashSet<(usize, usize)>,
    ) -> bool {
        if failed.contains(&(token, at)) {
            return false;
        }
        let next = token.saturating_add(1);
        let result = match self.tokens.get(token) {
            None => at == text.len(),
            Some(Token::Literal(c)) => {
                text.get(at) == Some(c) && self.step(next, text, at.saturating_add(1), failed)
            }
            Some(Token::One) => {
                text.get(at).is_some_and(|c| *c != '/')
                    && self.step(next, text, at.saturating_add(1), failed)
            }
            Some(Token::Star) => {
                let mut end = at;
                loop {
                    if self.step(next, text, end, failed) {
                        break true;
                    }
                    match text.get(end) {
                        Some(c) if *c != '/' => end = end.saturating_add(1),
                        _ => break false,
                    }
                }
            }
            Some(Token::Globstar) => {
                (at..=text.len()).any(|end| self.step(next, text, end, failed))
            }
            Some(Token::GlobstarDir) => {
                self.step(next, text, at, failed)
                    || (at..text.len()).any(|end| {
                        text.get(end) == Some(&'/')
                            && self.step(next, text, end.saturating_add(1), failed)
                    })
            }
        };
        if !result {
            failed.insert((token, at));
        }
        result
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp(name: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "visutex-addon-project-{name}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn setup(name: &str) -> (PathBuf, Project) {
        let base = temp(name);
        let root = base.join("Projekt Ordner");
        std::fs::create_dir_all(root.join("kapitel")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join("haupt.tex"), "\\documentclass{article}").unwrap();
        std::fs::write(root.join("kapitel").join("eins #1.tex"), "Eins").unwrap();
        std::fs::write(root.join("literatur.bib"), "@book{x}").unwrap();
        std::fs::write(root.join(".versteckt"), "x").unwrap();
        std::fs::write(root.join(".git").join("config"), "x").unwrap();
        std::fs::write(base.join("geheim.txt"), "geheim").unwrap();
        let project = Project::new(&root, Some(&root.join("haupt.tex"))).unwrap();
        (base, project)
    }

    fn read(project: &Project, path: &str) -> Result<Value, RpcError> {
        project.read(&ProjectReadParams {
            window: None,
            path: path.into(),
            encoding: FileEncoding::Utf8,
            offset: None,
            length: None,
        })
    }

    fn write(
        project: &Project,
        path: &str,
        content: &str,
        create_dirs: bool,
    ) -> Result<Value, RpcError> {
        project.write(&ProjectWriteParams {
            window: None,
            path: path.into(),
            content: content.into(),
            encoding: FileEncoding::Utf8,
            create_dirs,
        })
    }

    #[test]
    fn list_skips_hidden_and_filters_with_globs() {
        let (base, project) = setup("list");
        let all = project.list(&ProjectListParams::default()).unwrap();
        let paths: Vec<&str> = all["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| file["path"].as_str().unwrap())
            .collect();
        assert_eq!(paths, ["haupt.tex", "kapitel/eins #1.tex", "literatur.bib"]);
        let tex = project
            .list(&ProjectListParams {
                glob: Some("*.tex".into()),
                ..ProjectListParams::default()
            })
            .unwrap();
        assert_eq!(tex["files"].as_array().unwrap().len(), 2);
        let sub = project
            .list(&ProjectListParams {
                glob: Some("kapitel/**".into()),
                ..ProjectListParams::default()
            })
            .unwrap();
        assert_eq!(sub["files"][0]["path"], "kapitel/eins #1.tex");
        let limited = project
            .list(&ProjectListParams {
                limit: Some(1),
                ..ProjectListParams::default()
            })
            .unwrap();
        assert_eq!(limited["truncated"], true);
        let in_dir = project
            .list(&ProjectListParams {
                dir: Some("kapitel".into()),
                ..ProjectListParams::default()
            })
            .unwrap();
        assert_eq!(in_dir["files"].as_array().unwrap().len(), 1);
        assert!(project
            .list(&ProjectListParams {
                dir: Some("../".into()),
                ..ProjectListParams::default()
            })
            .is_err());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn list_stops_after_the_scan_limit_and_when_cancelled() {
        let (base, project) = setup("scan");
        for index in 0..20 {
            std::fs::write(project.root().join(format!("n{index:02}.txt")), "x").unwrap();
        }
        // Besuchsgrenze: nur ein Teil gesehen → `truncated`
        let limited = project
            .list_limited(&ProjectListParams::default(), &|| false, 5)
            .unwrap();
        assert_eq!(limited["truncated"], true);
        assert!(limited["files"].as_array().unwrap().len() <= 5);
        // Ohne Grenze alles
        let all = project.list(&ProjectListParams::default()).unwrap();
        assert_eq!(all["truncated"], false);
        assert!(all["files"].as_array().unwrap().len() >= 23);
        // Abbruch
        let error = project
            .list_checked(&ProjectListParams::default(), &|| true)
            .unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::Cancelled));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn glob_patterns() {
        let cases = [
            ("*.tex", "a/b/c.tex", true),
            ("*.tex", "c.bib", false),
            ("**/*.tex", "c.tex", true),
            ("**/*.tex", "a/b/c.tex", true),
            ("kapitel/*.tex", "kapitel/a.tex", true),
            ("kapitel/*.tex", "kapitel/x/a.tex", false),
            ("kapitel/**", "kapitel/x/a.tex", true),
            ("bild?.png", "bild1.png", true),
            ("bild?.png", "bild12.png", false),
            ("a/**/z.txt", "a/z.txt", true),
            ("a/**/z.txt", "a/b/c/z.txt", true),
            ("*", "x", true),
        ];
        for (pattern, path, expected) in cases {
            assert_eq!(
                Glob::new(pattern).matches(path),
                expected,
                "{pattern} ~ {path}"
            );
        }
        // Viele Sterne bleiben schnell (Fehlschläge werden gemerkt)
        let long = "a".repeat(200);
        assert!(!Glob::new("*a*a*a*a*a*a*a*a*b").matches(&long));
    }

    #[test]
    fn read_text_base64_ranges_and_limits() {
        let (base, project) = setup("read");
        let text = read(&project, "kapitel\\eins #1.tex").unwrap();
        assert_eq!(text["content"], "Eins");
        assert_eq!(text["path"], "kapitel/eins #1.tex");
        assert_eq!(text["eof"], true);
        // Latin-1-Rückfall wie files::read_text
        std::fs::write(project.root().join("alt.tex"), [b'M', 0xFC, b'l', b'l']).unwrap();
        assert_eq!(read(&project, "alt.tex").unwrap()["content"], "Müll");
        let part = project
            .read(&ProjectReadParams {
                window: None,
                path: "haupt.tex".into(),
                encoding: FileEncoding::Base64,
                offset: Some(1),
                length: Some(3),
            })
            .unwrap();
        assert_eq!(part["content"], "ZG9j");
        assert_eq!(part["length"], 3);
        assert_eq!(part["eof"], false);
        for bad in [
            "../geheim.txt",
            "/etc/passwd",
            "C:\\Windows\\win.ini",
            "\\\\server\\x",
            "a\0b",
            "kapitel",
        ] {
            assert!(read(&project, bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            read(&project, "fehlt.tex").unwrap_err().known_code(),
            Some(ErrorCode::NotFound)
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn write_is_atomic_and_protects_main_document_hidden_and_outside() {
        let (base, project) = setup("write");
        let done = write(&project, "daten/werte.csv", "a;b\n", true).unwrap();
        assert_eq!(done["created"], true);
        assert_eq!(
            std::fs::read_to_string(project.root().join("daten").join("werte.csv")).unwrap(),
            "a;b\n"
        );
        assert_eq!(
            write(&project, "daten/werte.csv", "neu", false).unwrap()["created"],
            false
        );
        assert_eq!(
            write(&project, "neu/x.tex", "x", false)
                .unwrap_err()
                .known_code(),
            Some(ErrorCode::NotFound)
        );
        assert_eq!(
            write(&project, "haupt.tex", "weg", false)
                .unwrap_err()
                .known_code(),
            Some(ErrorCode::FileIsOpenDocument)
        );
        // Andere Schreibweise desselben Hauptdokuments (Groß/Klein unter Windows, `./`)
        let variant = if cfg!(windows) {
            "./HAUPT.TEX"
        } else {
            "./haupt.tex"
        };
        assert_eq!(
            write(&project, variant, "weg", false)
                .unwrap_err()
                .known_code(),
            Some(ErrorCode::FileIsOpenDocument)
        );
        assert_eq!(
            std::fs::read_to_string(project.root().join("haupt.tex")).unwrap(),
            "\\documentclass{article}"
        );
        for hidden in [".versteckt", ".git/config", "kapitel/.neu"] {
            assert_eq!(
                write(&project, hidden, "x", true).unwrap_err().known_code(),
                Some(ErrorCode::PathNotAllowed),
                "{hidden}"
            );
        }
        assert_eq!(
            write(&project, "../geheim.txt", "x", false)
                .unwrap_err()
                .known_code(),
            Some(ErrorCode::PathNotAllowed)
        );
        assert_eq!(
            std::fs::read_to_string(base.join("geheim.txt")).unwrap(),
            "geheim"
        );
        let big = project.write(&ProjectWriteParams {
            window: None,
            path: "gross.bin".into(),
            content: "A".repeat(MAX_PROJECT_BYTES + 1),
            encoding: FileEncoding::Utf8,
            create_dirs: false,
        });
        assert_eq!(big.unwrap_err().known_code(), Some(ErrorCode::TooLarge));
        let bad64 = project.write(&ProjectWriteParams {
            window: None,
            path: "b.bin".into(),
            content: "@@@".into(),
            encoding: FileEncoding::Base64,
            create_dirs: false,
        });
        assert_eq!(bad64.unwrap_err().code, -32602);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn included_part_files_are_protected_like_the_main_document() {
        let (base, project) = setup("includes");
        // `kapitel/eins #1.tex` ist per \input eingebunden (Review 2, H1)
        let project = project.with_open_files(&["kapitel/eins #1.tex".to_string()]);
        assert_eq!(
            write(&project, "kapitel/eins #1.tex", "weg", false)
                .unwrap_err()
                .known_code(),
            Some(ErrorCode::FileIsOpenDocument)
        );
        assert_eq!(
            std::fs::read_to_string(project.root().join("kapitel").join("eins #1.tex")).unwrap(),
            "Eins"
        );
        for (from, to) in [
            ("kapitel/eins #1.tex", "zwei.tex"),
            ("literatur.bib", "kapitel/eins #1.tex"),
        ] {
            let error = project
                .rename(&ProjectRenameParams {
                    window: None,
                    from: from.into(),
                    to: to.into(),
                    create_dirs: false,
                })
                .unwrap_err();
            assert!(
                matches!(
                    error.known_code(),
                    Some(ErrorCode::FileIsOpenDocument | ErrorCode::InvalidParams)
                ),
                "{from} -> {to}"
            );
        }
        // Lesen bleibt erlaubt, andere Dateien auch schreibbar
        assert_eq!(
            read(&project, "kapitel/eins #1.tex").unwrap()["content"],
            "Eins"
        );
        assert!(write(&project, "andere.tex", "x", false).is_ok());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn rename_stays_inside_and_never_overwrites() {
        let (base, project) = setup("rename");
        let rename_with = |from: &str, to: &str, create_dirs: bool| {
            project.rename(&ProjectRenameParams {
                window: None,
                from: from.into(),
                to: to.into(),
                create_dirs,
            })
        };
        let rename = |from: &str, to: &str| rename_with(from, to, true);
        // Ohne createDirs wird kein Ordner angelegt
        assert_eq!(
            rename_with("literatur.bib", "quellen/neu.bib", false)
                .unwrap_err()
                .known_code(),
            Some(ErrorCode::NotFound)
        );
        assert!(!project.root().join("quellen").exists());
        assert_eq!(
            rename("literatur.bib", "quellen/neu.bib").unwrap()["to"],
            "quellen/neu.bib"
        );
        // Das atomare Umbenennen ohne Überschreiben meldet vorhandene Ziele (auch im Wettlauf)
        std::fs::write(project.root().join("a1.txt"), "a").unwrap();
        std::fs::write(project.root().join("a2.txt"), "b").unwrap();
        assert_eq!(
            rename_no_replace(
                &project.root().join("a1.txt"),
                &project.root().join("a2.txt")
            )
            .unwrap_err()
            .kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            std::fs::read_to_string(project.root().join("a2.txt")).unwrap(),
            "b"
        );
        rename_no_replace(
            &project.root().join("a1.txt"),
            &project.root().join("a3.txt"),
        )
        .unwrap();
        assert!(!project.root().join("a1.txt").exists());
        assert_eq!(
            std::fs::read_to_string(project.root().join("a3.txt")).unwrap(),
            "a"
        );
        // Nur Groß/Klein ändern (unter Windows dieselbe Datei)
        if cfg!(windows) {
            assert!(rename("a3.txt", "A3.txt").is_ok());
            assert!(project.root().join("A3.txt").exists());
        }
        assert!(project.root().join("quellen").join("neu.bib").is_file());
        assert!(rename("quellen/neu.bib", "kapitel/eins #1.tex").is_err());
        assert_eq!(
            rename("haupt.tex", "x.tex").unwrap_err().known_code(),
            Some(ErrorCode::FileIsOpenDocument)
        );
        assert!(rename("quellen/neu.bib", "../draussen.bib").is_err());
        assert!(rename("kapitel", "kap2").is_err());
        assert!(!base.join("draussen.bib").exists());
        let _ = std::fs::remove_dir_all(base);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_to_the_outside_are_neither_listed_nor_followed() {
        let (base, project) = setup("link");
        std::os::unix::fs::symlink(base.join("geheim.txt"), project.root().join("link.txt"))
            .unwrap();
        std::os::unix::fs::symlink(&base, project.root().join("raus")).unwrap();
        std::os::unix::fs::symlink(
            project.root().join("haupt.tex"),
            project.root().join("innen.tex"),
        )
        .unwrap();
        let all = project.list(&ProjectListParams::default()).unwrap();
        let paths: Vec<&str> = all["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| file["path"].as_str().unwrap())
            .collect();
        assert!(paths.contains(&"innen.tex"));
        assert!(!paths
            .iter()
            .any(|path| path.starts_with("link") || path.starts_with("raus")));
        assert!(read(&project, "link.txt").is_err());
        assert!(read(&project, "raus/geheim.txt").is_err());
        assert!(write(&project, "raus/neu.txt", "x", true).is_err());
        // Verknüpfung auf das Hauptdokument schützt dieses ebenfalls
        assert_eq!(
            write(&project, "innen.tex", "x", false)
                .unwrap_err()
                .known_code(),
            Some(ErrorCode::FileIsOpenDocument)
        );
        let _ = std::fs::remove_dir_all(base);
    }

    #[cfg(windows)]
    #[test]
    fn windows_short_names_and_junctions_cannot_escape() {
        let (base, project) = setup("win");
        // Kurzname (8.3) des Projektordners, falls das Dateisystem welche anlegt
        let short = std::process::Command::new("cmd")
            .args([
                "/C",
                "for",
                "%I",
                "in",
                "(\"Projekt Ordner\")",
                "do",
                "@echo",
                "%~sI",
            ])
            .current_dir(&base)
            .output()
            .ok()
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .filter(|name| !name.is_empty() && !name.contains(' '));
        if let Some(short) = short {
            let file = short.rsplit('\\').next().unwrap_or(&short).to_string();
            // `..\KURZNAME~1\haupt.tex` bleibt verboten (`..`), der Kurzname selbst ist ein Pfadteil
            assert!(read(&project, &format!("../{file}/haupt.tex")).is_err());
        }
        // Verzeichnis-Verbindung (Junction) nach außen: wird beim Auflisten nicht betreten,
        // Lesen/Schreiben durch sie hindurch abgelehnt
        let junction = project.root().join("raus");
        let made = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(&junction)
            .arg(&base)
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false);
        if made {
            assert!(read(&project, "raus/geheim.txt").is_err());
            assert!(write(&project, "raus/neu.txt", "x", true).is_err());
            let all = project.list(&ProjectListParams::default()).unwrap();
            assert!(!all.to_string().contains("geheim"));
            let _ = std::fs::remove_dir(&junction);
        }
        let _ = std::fs::remove_dir_all(base);
    }
}
