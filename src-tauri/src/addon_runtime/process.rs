//! Prozessführung für Add-ons mit Code (Plan R1, A.6.1; Aufgabe AD-3).
//!
//! Ein Add-on ist ein **eigener Prozess** ohne Shell: Programm + Argumentliste (nie `cmd /c`, `sh -c`,
//! `runas`, `sudo`), Arbeitsordner = Add-on-Ordner (bzw. Datenordner), **bereinigte Umgebung** (Allow-List,
//! [`build_environment`]), nur stdin/stdout/stderr als Pipes. Dieses Modul kennt kein JSON-RPC-Protokoll
//! außer dem Zeilenrahmen ([`LineFramer`]); Zustände, Fristen je Anfrage und der Neustart-Ablauf gehören dem
//! Supervisor (AD-4).
//!
//! # Öffentliche API (für AD-4)
//!
//! ```text
//! let spec = SpawnSpec { addon_id, program, args, cwd, env, vars, limits: Limits::default(), log: Some(log) };
//! let (process, events) = AddonProcess::spawn(spec)?;      // startet über den Aufsichts-Thread
//! process.send(&line)?;                                    // blockiert nie; Err(Full) bei voller Warteschlange
//! for event in events { … }                                // ProcessEvent: Line / Garbage / Stderr / Overflow / Exit
//! let exit = process.terminate(Duration::from_secs(2));    // stdin schließen → Frist → (SIGTERM) → ganzen Baum beenden
//! ```
//!
//! - [`AddonProcess::spawn`]: `program` ist der **fertig aufgelöste** Pfad (siehe [`resolve_program`]; dort
//!   `.bat`/`.cmd` abgelehnt, absolute Pfade und `..` im Paket verboten). Blockiert nur kurz (Start im
//!   Aufsichts-Thread); aus `async`-Befehlen in `spawn_blocking` aufrufen.
//! - [`AddonProcess::send`]: eine JSON-Zeile (ohne oder mit abschließendem `\n`) in die **begrenzte**
//!   Schreibwarteschlange (1 000 Zeilen / 64 MB). Der Aufrufer wartet nie auf die Pipe. Hängt das Add-on
//!   (liest nicht), meldet [`AddonProcess::oldest_pending_age`] das Alter der ältesten unzugestellten Zeile
//!   (AD-4: > 10 s ⇒ als hängend beenden).
//! - Ereigniskanal ([`ProcessEvent`]): `Line` (JSON-Zeile, an `parse_message`), `Garbage` (kein JSON-RPC, wird
//!   zusätzlich protokolliert), `Stderr` (nur mit [`Limits::forward_stderr`]), `Overflow` (Zeile > 32 MB: der
//!   Baum wird bereits beendet), `Exit` (immer **letztes** Ereignis, mit Code/Signal und `forced`).
//! - [`AddonProcess::terminate`] / [`AddonProcess::kill`] / [`AddonProcess::wait_exit`]; **Verwerfen des
//!   Handles beendet den Prozessbaum** (Drop).
//!
//! # Plattformen
//!
//! - **Windows:** `CREATE_NO_WINDOW`; jeder Prozess in einem **Job-Objekt** mit
//!   `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` (Enkel eingeschlossen, auch bei Absturz von VisuTeX). Der Prozess
//!   wird nach dem Start sofort zugeordnet (`std::process` bietet kein `CREATE_SUSPENDED` samt Fortsetzen);
//!   Restrisiko: ein Enkel, der in den Mikrosekunden dazwischen entsteht, entwischt. Restrisiko 2: `std`
//!   startet mit `bInheritHandles`, vererbt aber nur ausdrücklich vererbbare Handles.
//! - **Unix:** `setsid()` (eigene Prozessgruppe), `PR_SET_PDEATHSIG` (Linux) und Prüfung des Elternprozesses;
//!   Beenden = Signal an die **Gruppe** (`SIGTERM`, nach [`Limits::term_wait`] `SIGKILL`). `PDEATHSIG` wirkt beim
//!   Ende des **Threads**, der den Prozess erzeugt hat – darum startet ein einziger Aufsichts-Thread
//!   (`addon-aufsicht`, lebt bis zum Prozessende) alle Add-ons.
//!   **Restrisiko Linux (Review AD-R, M3):** `PDEATHSIG` gilt nur für das direkte Kind. Stürzt VisuTeX ab
//!   (oder wird mit `kill -9` beendet), bekommt das Add-on `SIGKILL`, seine **Enkel** (z. B. von Python
//!   gestartete Hilfsprozesse) aber nicht – sie leben als Waisen in der Prozessgruppe weiter, bis sie
//!   selbst enden (beim geordneten Beenden trifft das Gruppensignal sie mit). Eine vollständige Lösung
//!   bräuchte cgroups bzw. `PR_SET_CHILD_SUBREAPER` mit eigenem Aufräumer; zurückgestellt. Linux-Zweig
//!   bisher nur kompiliert, nicht ausgeführt: `cargo test --features test-addon --test addon_runtime`
//!   muss im Linux-CI laufen (Abnahme 7: `kill -9` der App, danach `ps -g <pgid>` prüfen).
//!
//! # Threads je Prozess
//! Warter (Exit-Erkennung, räumt Reste des Baums auf), Leser stdout (Zeilenrahmen mit Größengrenze), Leser
//! stderr (Protokoll mit Drosselung), Schreiber stdin. Kein Thread hält eine Sperre, während er auf E/A wartet.

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::log::{AddonLog, LogSource};
use crate::core::addon_protocol::{Frame, GarbageCounter, LineFramer, Message, MAX_LINE_BYTES};

// ------------------------------------------------------------------ Konstanten

/// Lesestück für stdout/stderr.
const READ_CHUNK: usize = 64 * 1024;
/// Wie oft der Warter ohne Weckruf nachsieht, ob der Prozess beendet ist.
const WAIT_POLL: Duration = Duration::from_millis(25);
/// So lange wartet der Warter nach dem Prozessende auf die Leser (Reste in den Pipes).
const READER_JOIN: Duration = Duration::from_secs(2);
/// So lange darf der Start im Aufsichts-Thread dauern.
const SPAWN_TIMEOUT: Duration = Duration::from_secs(30);
/// So lange wird nach einem harten Beenden auf die Exit-Erkennung gewartet.
const KILL_WAIT: Duration = Duration::from_secs(5);
/// Ist der Prozess beendet und liest niemand die Ereignisse, werden sie nach dieser Zeit verworfen.
const EVENT_GIVE_UP: Duration = Duration::from_secs(3);

// ------------------------------------------------------------------ Typen

/// Grenzen und Fristen (Vorgaben aus A.6).
#[derive(Clone, Debug)]
pub struct Limits {
    /// Längste Zeile auf stdout (Vorgabe 32 MB); darüber: [`ProcessEvent::Overflow`] + Beenden.
    pub max_line_bytes: usize,
    /// Schreibwarteschlange: Nachrichten (Vorgabe 1 000).
    pub queue_messages: usize,
    /// Schreibwarteschlange: Bytes (Vorgabe 64 MB).
    pub queue_bytes: usize,
    /// Größe des Ereigniskanals (Vorgabe 4 096). Ist er voll, wartet der Leser (Rückstau zum Add-on).
    pub event_capacity: usize,
    /// Längste protokollierte stderr-Zeile (Vorgabe 8 KB, Rest gekürzt).
    pub stderr_line_bytes: usize,
    /// Mehr stderr als dies je Sekunde wird verworfen und gezählt (Vorgabe 1 MiB/s).
    pub stderr_bytes_per_sec: usize,
    /// Zusätzlich zum Protokoll [`ProcessEvent::Stderr`] senden (Vorgabe: nein).
    pub forward_stderr: bool,
    /// Unix: Frist zwischen `SIGTERM` und `SIGKILL` (Vorgabe 2 s).
    pub term_wait: Duration,
    /// Speichergrenze des Prozesses (Vorgabe: keine). Windows: zugesicherter Speicher je Prozess im
    /// Job-Objekt (`JOB_OBJECT_LIMIT_PROCESS_MEMORY`); Unix: Adressraum (`RLIMIT_AS`) – dort zählen
    /// auch reservierte Bereiche (Bibliotheken, Thread-Stapel), deshalb [`UNIX_ADDRESS_SPACE_EXTRA`]
    /// zusätzlich. Eine Anforderung darüber scheitert; Rust-Programme brechen dann ab.
    pub max_memory_bytes: Option<u64>,
}

/// Unix: Zuschlag auf [`Limits::max_memory_bytes`] für `RLIMIT_AS` (geladene Bibliotheken, Stapel,
/// Malloc-Bereiche zählen zum Adressraum, ohne Speicher zu belegen).
pub const UNIX_ADDRESS_SPACE_EXTRA: u64 = 1024 * 1024 * 1024;

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_line_bytes: MAX_LINE_BYTES,
            queue_messages: 1000,
            queue_bytes: 64 * 1024 * 1024,
            event_capacity: 4096,
            stderr_line_bytes: 8 * 1024,
            stderr_bytes_per_sec: 1024 * 1024,
            forward_stderr: false,
            term_wait: Duration::from_secs(2),
            max_memory_bytes: None,
        }
    }
}

/// Werte der von VisuTeX gesetzten `VISUTEX_*`-Variablen (A.2.3).
#[derive(Clone, Debug, Default)]
pub struct VisutexVars {
    pub api_version: String,
    pub app_version: String,
    pub locale: String,
    pub data_dir: PathBuf,
}

/// Alles, was zum Starten nötig ist.
#[derive(Clone, Debug)]
pub struct SpawnSpec {
    /// ID des Add-ons (für `VISUTEX_ADDON_ID`, Threadnamen, Protokoll).
    pub addon_id: String,
    /// Aufgelöster Pfad des Programms (siehe [`resolve_program`]).
    pub program: PathBuf,
    /// Argumente, **ohne** Shell, Ersetzungen bereits erfolgt.
    pub args: Vec<String>,
    /// Arbeitsordner (Add-on-Ordner oder Datenordner); muss existieren.
    pub cwd: PathBuf,
    /// Zusätzliche Variablen aus dem Manifest (Ersetzungen erfolgt); `VISUTEX_*` wird ignoriert.
    pub env: BTreeMap<String, String>,
    pub vars: VisutexVars,
    pub limits: Limits,
    /// Protokoll des Add-ons (optional).
    pub log: Option<AddonLog>,
}

/// Fehler beim Starten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpawnError {
    /// Programm nicht gefunden (Name oder Pfad).
    ProgramNotFound(String),
    /// Programm nicht erlaubt (`.bat`/`.cmd`, Pfad außerhalb des Add-ons …).
    ProgramNotAllowed(String),
    /// Arbeitsordner fehlt.
    WorkingDir(String),
    /// Betriebssystemfehler beim Start (kein Ausführungsrecht, …).
    Os(String),
    /// Job-Objekt (Windows) nicht einrichtbar.
    Job(String),
    /// Aufsichts-Thread nicht erreichbar.
    Supervisor(String),
}

impl std::fmt::Display for SpawnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpawnError::ProgramNotFound(name) => {
                write!(f, "Programm „{name}“ wurde nicht gefunden.")
            }
            SpawnError::ProgramNotAllowed(why) => write!(f, "Programm nicht erlaubt: {why}"),
            SpawnError::WorkingDir(path) => {
                write!(f, "Arbeitsordner des Add-ons fehlt: {path}")
            }
            SpawnError::Os(text) => write!(f, "Das Add-on konnte nicht gestartet werden: {text}"),
            SpawnError::Job(text) => write!(
                f,
                "Prozessgruppe des Add-ons nicht einrichtbar (Windows-Job-Objekt): {text}"
            ),
            SpawnError::Supervisor(text) => {
                write!(f, "Prozessaufsicht nicht verfügbar: {text}")
            }
        }
    }
}

impl std::error::Error for SpawnError {}

/// Fehler beim Einreihen einer Nachricht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    /// Warteschlange voll (Add-on liest nicht schnell genug / hängt).
    Full,
    /// stdin ist geschlossen oder der Prozess beendet.
    Closed,
    /// Die Zeile enthält einen Zeilenumbruch (NDJSON erlaubt nur einzeilige Nachrichten).
    InvalidLine,
    /// Einzelne Nachricht größer als die ganze Warteschlange.
    TooLarge,
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SendError::Full => "Die Warteschlange zum Add-on ist voll.",
            SendError::Closed => "Das Add-on nimmt keine Nachrichten mehr an.",
            SendError::InvalidLine => "Eine Nachricht darf keinen Zeilenumbruch enthalten.",
            SendError::TooLarge => "Die Nachricht ist zu groß.",
        })
    }
}

impl std::error::Error for SendError {}

/// Ende des Prozesses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExitInfo {
    /// Exit-Code (nicht bei Beendigung durch ein Signal).
    pub code: Option<i32>,
    /// Unix: Nummer des Signals, das den Prozess beendet hat.
    pub signal: Option<i32>,
    /// Laufzeit seit dem Start.
    pub duration: Duration,
    /// VisuTeX hat nachgeholfen (Kill/`SIGTERM`/Überlauf/Verwerfen des Handles) – der Prozess ist nicht
    /// von selbst bzw. innerhalb der Frist beendet.
    pub forced: bool,
}

impl ExitInfo {
    /// Sauberes Ende: Code 0, nicht erzwungen.
    pub fn success(&self) -> bool {
        self.code == Some(0) && !self.forced
    }
}

/// Ereignisse eines Prozesses (Kanal aus [`AddonProcess::spawn`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessEvent {
    /// Zeile, die wie JSON aussieht (an `parse_message` geben).
    Line(String),
    /// Zeile auf stdout, die kein JSON-RPC ist (schon protokolliert). `hint`: einmalig nach 100 Zeilen →
    /// Hinweis „bitte stderr verwenden“ anzeigen.
    Garbage { preview: String, hint: bool },
    /// stderr-Zeile (nur mit [`Limits::forward_stderr`], best effort).
    Stderr(String),
    /// Zeile länger als [`Limits::max_line_bytes`]: Prozessbaum wird beendet (Exit folgt).
    Overflow,
    /// Prozess beendet; immer das letzte Ereignis.
    Exit(ExitInfo),
}

// ------------------------------------------------------------------ Umgebung

const WINDOWS_ENV: &[&str] = &[
    "PATH",
    "PATHEXT",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "USERNAME",
    "USERDOMAIN",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "COMMONPROGRAMFILES",
    "COMMONPROGRAMFILES(X86)",
    "COMMONPROGRAMW6432",
    "ALLUSERSPROFILE",
    "PUBLIC",
    "COMPUTERNAME",
    "OS",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_ARCHITEW6432",
    "NUMBER_OF_PROCESSORS",
    "LANG",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

const UNIX_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LANGUAGE",
    "TERM",
    "TMPDIR",
    "TZ",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "all_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

/// Unter Unix zusätzlich erlaubt: `LC_*` (Gebietsschema) und `XDG_*` (Ordner, Sitzung).
const UNIX_ENV_PREFIXES: &[&str] = &["LC_", "XDG_"];

/// Variablen, die nur im AppImage (bereinigt um Einträge unter `APPDIR`) weitergegeben werden.
const APPIMAGE_PATH_VARS: &[&str] = &[
    "PATH",
    "LD_LIBRARY_PATH",
    "XDG_DATA_DIRS",
    "XDG_CONFIG_DIRS",
];

/// Entfernt aus einer Pfadliste alle Einträge unter `appdir`.
fn strip_appdir(value: &str, appdir: &str, separator: char) -> String {
    let appdir = appdir.trim_end_matches('/');
    value
        .split(separator)
        .filter(|entry| {
            !entry.is_empty() && *entry != appdir && !entry.starts_with(&format!("{appdir}/"))
        })
        .collect::<Vec<_>>()
        .join(&separator.to_string())
}

/// Baut die Umgebung des Add-ons (A.2.3, A.6.1): nur Variablen der Allow-List aus der Umgebung von
/// VisuTeX, danach die zusätzlichen Variablen des Manifests (ohne `VISUTEX_*`), zuletzt die
/// `VISUTEX_*`-Variablen. Alles andere – Geheimnisse wie `*_TOKEN`, `AWS_*`, fremde `VISUTEX_*`-Werte,
/// `PYTHONHOME`, `GTK_*` … – wird **nicht** vererbt.
///
/// Im **AppImage** (Unix, `APPDIR`/`APPIMAGE` gesetzt) werden `PATH`, `LD_LIBRARY_PATH`, `XDG_DATA_DIRS`
/// und `XDG_CONFIG_DIRS` um Einträge unter `APPDIR` bereinigt (ein System-Python würde sonst die
/// Bibliotheken des AppImage laden); `LD_LIBRARY_PATH` wird nur dann (bereinigt, falls nicht leer)
/// weitergegeben. `host` enthält nur gültiges UTF-8 (andere Variablen werden nicht vererbt).
pub fn build_environment(
    host: &[(String, String)],
    windows: bool,
    extra: &BTreeMap<String, String>,
    addon_id: &str,
    vars: &VisutexVars,
) -> BTreeMap<String, String> {
    let list = if windows { WINDOWS_ENV } else { UNIX_ENV };
    let separator = if windows { ';' } else { ':' };
    let lookup = |name: &str| {
        host.iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .filter(|value| !value.is_empty())
    };
    let appdir = if windows { None } else { lookup("APPDIR") };
    let in_appimage = !windows && (appdir.is_some() || lookup("APPIMAGE").is_some());

    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for (key, value) in host {
        if key.is_empty() || key.contains('=') {
            continue;
        }
        let name = if windows {
            key.to_ascii_uppercase()
        } else {
            key.clone()
        };
        let allowed = list.contains(&name.as_str())
            || (!windows
                && UNIX_ENV_PREFIXES
                    .iter()
                    .any(|prefix| name.starts_with(prefix)))
            || (in_appimage && name == "LD_LIBRARY_PATH");
        if !allowed {
            continue;
        }
        let mut value = value.clone();
        if in_appimage && APPIMAGE_PATH_VARS.contains(&name.as_str()) {
            if let Some(appdir) = appdir.as_deref() {
                let cleaned = strip_appdir(&value, appdir, separator);
                if cleaned.is_empty() && name == "PATH" {
                    // Nie ein leeres PATH: Original behalten, damit überhaupt etwas gefunden wird.
                } else {
                    value = cleaned;
                }
            }
            if value.is_empty() {
                continue;
            }
        }
        out.insert(key.clone(), value);
    }
    for (key, value) in extra {
        if key.is_empty() || key.contains('=') || key.to_ascii_uppercase().starts_with("VISUTEX_") {
            continue;
        }
        out.insert(key.clone(), value.clone());
    }
    out.insert("VISUTEX_ADDON_ID".into(), addon_id.to_string());
    out.insert("VISUTEX_API_VERSION".into(), vars.api_version.clone());
    out.insert(
        "VISUTEX_DATA_DIR".into(),
        vars.data_dir.to_string_lossy().into_owned(),
    );
    out.insert("VISUTEX_APP_VERSION".into(), vars.app_version.clone());
    out.insert("VISUTEX_LOCALE".into(), vars.locale.clone());
    out
}

/// Umgebung von VisuTeX als UTF-8-Paare (nicht darstellbare Variablen entfallen).
fn host_environment() -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .collect()
}

// ------------------------------------------------------------------ Programmsuche

/// Löst `command` aus dem Manifest zu einem Programmpfad auf (A.2.3):
/// - enthält `/` oder `\`: Pfad **im Add-on-Ordner** (kein absoluter Pfad, kein `..`, Datei muss existieren
///   und darf nicht aus dem Ordner herauszeigen), außer `allow_absolute` (Entwicklermodus eines
///   Ordner-Add-ons);
/// - sonst ein bloßer Programmname: Suche im `PATH` (Windows: nur `.exe`/`.com` gemäß `PATHEXT`).
///
/// `.bat`/`.cmd` werden abgelehnt (Quotierung über `cmd.exe` ist eine bekannte Fehlerquelle).
pub fn resolve_program(
    command: &str,
    addon_dir: &Path,
    allow_absolute: bool,
) -> Result<PathBuf, SpawnError> {
    let command = command.trim();
    if command.is_empty() {
        return Err(SpawnError::ProgramNotFound(String::new()));
    }
    let has_separator = command.contains('/') || command.contains('\\');
    let path = if has_separator {
        resolve_in_addon(command, addon_dir, allow_absolute)?
    } else {
        let path_var = std::env::var_os("PATH").unwrap_or_default();
        let pathext = std::env::var("PATHEXT").unwrap_or_default();
        find_in_path(command, &path_var, cfg!(windows), &pathext)
            .ok_or_else(|| SpawnError::ProgramNotFound(command.to_string()))?
    };
    reject_scripts(&path)?;
    Ok(path)
}

fn resolve_in_addon(
    command: &str,
    addon_dir: &Path,
    allow_absolute: bool,
) -> Result<PathBuf, SpawnError> {
    let relative = Path::new(command);
    let unsafe_path = relative.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) || relative.is_absolute();
    let candidate = if unsafe_path {
        if !allow_absolute {
            return Err(SpawnError::ProgramNotAllowed(format!(
                "„{command}“ liegt nicht im Add-on-Ordner (absolute Pfade und „..“ sind verboten)"
            )));
        }
        if relative.is_absolute() {
            relative.to_path_buf()
        } else {
            addon_dir.join(relative)
        }
    } else {
        addon_dir.join(relative)
    };
    if !candidate.is_file() {
        return Err(SpawnError::ProgramNotFound(command.to_string()));
    }
    if !allow_absolute {
        // Verweise (Symlinks), die aus dem Add-on-Ordner herausführen, sind nicht erlaubt.
        let inside = match (
            std::fs::canonicalize(&candidate),
            std::fs::canonicalize(addon_dir),
        ) {
            (Ok(file), Ok(dir)) => file.starts_with(dir),
            _ => false,
        };
        if !inside {
            return Err(SpawnError::ProgramNotAllowed(format!(
                "„{command}“ zeigt aus dem Add-on-Ordner heraus"
            )));
        }
    }
    Ok(candidate)
}

fn reject_scripts(path: &Path) -> Result<(), SpawnError> {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if cfg!(windows) && (extension == "bat" || extension == "cmd") {
        return Err(SpawnError::ProgramNotAllowed(
            "Batch-Dateien (.bat/.cmd) werden nicht gestartet; bitte py, node oder eine EXE verwenden"
                .to_string(),
        ));
    }
    Ok(())
}

/// Sucht `name` in `path_var`. Windows: mit Endung wie angegeben, sonst `.exe`/`.com` (soweit in
/// `pathext` enthalten bzw. immer, wenn `pathext` leer ist). Unix: reguläre Datei mit Ausführungsrecht.
fn find_in_path(
    name: &str,
    path_var: &std::ffi::OsStr,
    windows: bool,
    pathext: &str,
) -> Option<PathBuf> {
    let names: Vec<String> = if windows {
        if Path::new(name).extension().is_some() {
            vec![name.to_string()]
        } else {
            let allowed: Vec<String> = pathext
                .split(';')
                .map(|ext| ext.trim().to_ascii_lowercase())
                .filter(|ext| !ext.is_empty())
                .collect();
            [".exe", ".com"]
                .iter()
                .filter(|ext| allowed.is_empty() || allowed.iter().any(|a| a == **ext))
                .map(|ext| format!("{name}{ext}"))
                .collect()
        }
    } else {
        vec![name.to_string()]
    };
    for dir in std::env::split_paths(path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for candidate_name in &names {
            let candidate = dir.join(candidate_name);
            if candidate.is_file() && is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|meta| meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(_path: &Path) -> bool {
    true
}

// ------------------------------------------------------------------ Prozessbaum (je Plattform)

#[cfg(windows)]
mod tree {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    };

    /// Job-Objekt mit `KILL_ON_JOB_CLOSE`: der ganze Baum stirbt mit dem Handle.
    pub struct Tree {
        job: HANDLE,
    }

    // SAFETY: Ein Job-Handle ist ein Kernel-Handle, der von beliebigen Threads benutzt werden darf.
    unsafe impl Send for Tree {}
    unsafe impl Sync for Tree {}

    impl Tree {
        /// `memory`: höchstens so viel zugesicherter Speicher je Prozess (Review M6 M-1).
        pub fn attach(child: &Child, memory: Option<u64>) -> Result<Tree, String> {
            // SAFETY: reine FFI-Aufrufe mit gültigen Zeigern; das Handle wird bei Fehlern wieder geschlossen.
            unsafe {
                let job =
                    CreateJobObjectW(None, PCWSTR::null()).map_err(|error| error.to_string())?;
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if let Some(bytes) = memory {
                    info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
                    info.ProcessMemoryLimit = usize::try_from(bytes).unwrap_or(usize::MAX);
                }
                if let Err(error) = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION as *const c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) {
                    let _ = CloseHandle(job);
                    return Err(error.to_string());
                }
                if let Err(error) = AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())) {
                    let _ = CloseHandle(job);
                    return Err(error.to_string());
                }
                Ok(Tree { job })
            }
        }

        /// Beendet alle Prozesse des Jobs sofort.
        pub fn kill(&self) {
            // SAFETY: gültiges Job-Handle bis zum Drop.
            unsafe {
                let _ = TerminateJobObject(self.job, 1);
            }
        }

        /// Windows kennt kein sanftes Signal für Prozesse ohne Fenster.
        pub fn soft_kill(&self) -> bool {
            false
        }

        pub fn mark_gone(&self) {}
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            // SAFETY: schließt das Handle genau einmal; `KILL_ON_JOB_CLOSE` beendet Reste.
            unsafe {
                let _ = CloseHandle(self.job);
            }
        }
    }
}

#[cfg(unix)]
mod tree {
    use std::process::Child;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Eigene Prozessgruppe (`setsid`); Signale gehen an die ganze Gruppe.
    pub struct Tree {
        pgid: i32,
        gone: AtomicBool,
    }

    impl Tree {
        /// Die Speichergrenze setzt unter Unix schon `pre_exec` (`RLIMIT_AS`), siehe `start_child`.
        pub fn attach(child: &Child, _memory: Option<u64>) -> Result<Tree, String> {
            let pgid = i32::try_from(child.id()).map_err(|error| error.to_string())?;
            if pgid <= 0 {
                return Err("ungültige Prozess-ID".to_string());
            }
            Ok(Tree {
                pgid,
                gone: AtomicBool::new(false),
            })
        }

        fn signal(&self, signal: i32) -> bool {
            if self.gone.load(Ordering::SeqCst) {
                return false;
            }
            // SAFETY: `kill(-pgid, …)` mit positiver Gruppen-ID, die wir selbst angelegt haben.
            unsafe { libc::kill(-self.pgid, signal) == 0 }
        }

        pub fn kill(&self) {
            self.signal(libc::SIGKILL);
        }

        pub fn soft_kill(&self) -> bool {
            self.signal(libc::SIGTERM)
        }

        /// Nach dem endgültigen Aufräumen keine Signale mehr senden (Schutz vor Wiederverwendung der ID).
        pub fn mark_gone(&self) {
            self.gone.store(true, Ordering::SeqCst);
        }
    }
}

use tree::Tree;

#[cfg(unix)]
fn signal_of(status: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

#[cfg(not(unix))]
fn signal_of(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}

// ------------------------------------------------------------------ Schreibwarteschlange

struct QueueState {
    items: VecDeque<(String, Instant)>,
    bytes: usize,
    /// Keine neuen Nachrichten mehr; der Schreiber leert den Rest und schließt stdin.
    closed: bool,
    /// Sofort aufhören (Prozess beendet / Schreibfehler).
    aborted: bool,
    /// Seit wann der Schreiber an der aktuellen Nachricht schreibt.
    inflight_since: Option<Instant>,
    inflight_bytes: usize,
}

struct WriteQueue {
    state: Mutex<QueueState>,
    ready: Condvar,
    max_messages: usize,
    max_bytes: usize,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl WriteQueue {
    fn new(max_messages: usize, max_bytes: usize) -> Self {
        Self {
            state: Mutex::new(QueueState {
                items: VecDeque::new(),
                bytes: 0,
                closed: false,
                aborted: false,
                inflight_since: None,
                inflight_bytes: 0,
            }),
            ready: Condvar::new(),
            max_messages,
            max_bytes,
        }
    }

    fn push(&self, line: String) -> Result<(), SendError> {
        let mut state = lock(&self.state);
        if state.closed || state.aborted {
            return Err(SendError::Closed);
        }
        if line.len() > self.max_bytes {
            return Err(SendError::TooLarge);
        }
        if state.items.len() >= self.max_messages
            || state.bytes.saturating_add(line.len()) > self.max_bytes
        {
            return Err(SendError::Full);
        }
        state.bytes = state.bytes.saturating_add(line.len());
        state.items.push_back((line, Instant::now()));
        self.ready.notify_one();
        Ok(())
    }

    /// Nächste Nachricht für den Schreiber (blockiert ohne Sperre auf der Bedingungsvariable).
    fn pop(&self) -> Option<String> {
        let mut state = lock(&self.state);
        loop {
            if state.aborted {
                return None;
            }
            if let Some((line, queued_at)) = state.items.pop_front() {
                state.bytes = state.bytes.saturating_sub(line.len());
                state.inflight_since = Some(queued_at);
                state.inflight_bytes = line.len();
                return Some(line);
            }
            if state.closed {
                return None;
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn finish_item(&self) {
        let mut state = lock(&self.state);
        state.inflight_since = None;
        state.inflight_bytes = 0;
    }

    fn close(&self) {
        let mut state = lock(&self.state);
        state.closed = true;
        self.ready.notify_all();
    }

    fn abort(&self) {
        let mut state = lock(&self.state);
        state.closed = true;
        state.aborted = true;
        self.ready.notify_all();
    }

    fn backlog(&self) -> (usize, usize) {
        let state = lock(&self.state);
        let inflight = usize::from(state.inflight_since.is_some());
        (
            state.items.len().saturating_add(inflight),
            state.bytes.saturating_add(state.inflight_bytes),
        )
    }

    fn oldest_age(&self) -> Option<Duration> {
        let state = lock(&self.state);
        let queued = state.items.front().map(|(_, at)| *at);
        match (state.inflight_since, queued) {
            (Some(a), Some(b)) => Some(a.min(b).elapsed()),
            (Some(a), None) => Some(a.elapsed()),
            (None, Some(b)) => Some(b.elapsed()),
            (None, None) => None,
        }
    }
}

// ------------------------------------------------------------------ gemeinsamer Zustand

struct Shared {
    addon_id: String,
    pid: u32,
    started: Instant,
    tree: Tree,
    exit: Mutex<Option<ExitInfo>>,
    exited: Condvar,
    forced: AtomicBool,
    queue: WriteQueue,
    wake: Sender<()>,
    log: Option<AddonLog>,
    limits: Limits,
}

impl Shared {
    fn has_exited(&self) -> bool {
        lock(&self.exit).is_some()
    }

    fn host_log(&self, text: &str) {
        if let Some(log) = &self.log {
            log.log(LogSource::Host, text);
        }
    }

    fn fallback_exit(&self) -> ExitInfo {
        ExitInfo {
            code: None,
            signal: None,
            duration: self.started.elapsed(),
            forced: true,
        }
    }
}

/// Sendet Ereignisse; wartet bei vollem Kanal (Rückstau), gibt aber auf, wenn der Prozess beendet ist
/// und niemand mehr liest.
#[derive(Clone)]
struct Emitter {
    tx: SyncSender<ProcessEvent>,
    shared: Arc<Shared>,
}

impl Emitter {
    fn emit(&self, event: ProcessEvent) -> bool {
        let mut event = event;
        let mut exited_since: Option<Instant> = None;
        loop {
            match self.tx.try_send(event) {
                Ok(()) => return true,
                Err(TrySendError::Disconnected(_)) => return false,
                Err(TrySendError::Full(back)) => {
                    event = back;
                    if self.shared.has_exited() {
                        let since = *exited_since.get_or_insert_with(Instant::now);
                        if since.elapsed() > EVENT_GIVE_UP {
                            return false;
                        }
                    }
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    /// Best effort: bei vollem Kanal wird verworfen.
    fn try_emit(&self, event: ProcessEvent) {
        let _ = self.tx.try_send(event);
    }
}

// ------------------------------------------------------------------ Aufsichts-Thread

type SupervisorJob = Box<dyn FnOnce() + Send + 'static>;

static SUPERVISOR: OnceLock<Result<Sender<SupervisorJob>, String>> = OnceLock::new();

/// Führt `work` im Aufsichts-Thread aus (dort entstehen alle Add-on-Prozesse; siehe Dateikopf).
fn run_on_supervisor<T, F>(work: F) -> Result<T, SpawnError>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let slot = SUPERVISOR.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<SupervisorJob>();
        thread::Builder::new()
            .name("addon-aufsicht".to_string())
            .spawn(move || {
                for job in rx {
                    // Eine Panik darf den Aufsichts-Thread nicht beenden (PDEATHSIG würde alle Add-ons töten).
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                }
            })
            .map(|_| tx)
            .map_err(|error| error.to_string())
    });
    let sender = slot
        .as_ref()
        .map_err(|error| SpawnError::Supervisor(error.clone()))?;
    let (reply_tx, reply_rx) = mpsc::sync_channel::<T>(1);
    sender
        .send(Box::new(move || {
            let _ = reply_tx.send(work());
        }))
        .map_err(|_| SpawnError::Supervisor("Aufsichts-Thread beendet".to_string()))?;
    reply_rx
        .recv_timeout(SPAWN_TIMEOUT)
        .map_err(|_| SpawnError::Supervisor("Start dauert zu lange".to_string()))
}

struct Plan {
    program: PathBuf,
    args: Vec<String>,
    cwd: PathBuf,
    env: BTreeMap<String, String>,
    /// [`Limits::max_memory_bytes`]
    memory: Option<u64>,
}

struct Spawned {
    child: Child,
    tree: Tree,
}

fn map_os_error(program: &Path, error: &std::io::Error) -> SpawnError {
    match error.kind() {
        std::io::ErrorKind::NotFound => {
            SpawnError::ProgramNotFound(program.to_string_lossy().into_owned())
        }
        std::io::ErrorKind::PermissionDenied => SpawnError::Os(format!(
            "Keine Berechtigung für „{}“ (fehlt das Ausführungsrecht?)",
            program.to_string_lossy()
        )),
        _ => SpawnError::Os(error.to_string()),
    }
}

/// Läuft im Aufsichts-Thread: Prozess erzeugen und dem Prozessbaum-Handle zuordnen.
fn start_child(plan: Plan) -> Result<Spawned, SpawnError> {
    reject_scripts(&plan.program)?;
    let mut command = Command::new(&plan.program);
    command
        .args(&plan.args)
        .current_dir(&plan.cwd)
        .env_clear()
        .envs(&plan.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// Kein Konsolenfenster.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: Im `pre_exec`-Rückruf (zwischen fork und exec) laufen nur asynchron-signalsichere
        // Systemaufrufe (`setsid`, `setrlimit`, `prctl`, `getppid`, `_exit`); es wird weder Speicher
        // angelegt noch eine Sperre genommen.
        let parent = unsafe { libc::getpid() };
        let address_space = plan
            .memory
            .map(|bytes| bytes.saturating_add(UNIX_ADDRESS_SPACE_EXTRA) as libc::rlim_t);
        unsafe {
            command.pre_exec(move || {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                if let Some(limit) = address_space {
                    let rlimit = libc::rlimit {
                        rlim_cur: limit,
                        rlim_max: limit,
                    };
                    if libc::setrlimit(libc::RLIMIT_AS, &rlimit) == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                #[cfg(target_os = "linux")]
                {
                    if libc::prctl(
                        libc::PR_SET_PDEATHSIG,
                        libc::SIGKILL as libc::c_ulong,
                        0,
                        0,
                        0,
                    ) == -1
                    {
                        return Err(std::io::Error::last_os_error());
                    }
                    // Wettlauf: war VisuTeX schon beendet, bevor PDEATHSIG galt → sofort beenden.
                    if libc::getppid() != parent {
                        libc::_exit(1);
                    }
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _ = parent;
                }
                Ok(())
            });
        }
    }

    let mut child = command
        .spawn()
        .map_err(|error| map_os_error(&plan.program, &error))?;
    match Tree::attach(&child, plan.memory) {
        Ok(tree) => Ok(Spawned { child, tree }),
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(SpawnError::Job(error))
        }
    }
}

// ------------------------------------------------------------------ Handle

/// Ein laufender Add-on-Prozess. Nicht `Clone`; **Verwerfen beendet den Prozessbaum**.
pub struct AddonProcess {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for AddonProcess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AddonProcess")
            .field("addon_id", &self.shared.addon_id)
            .field("pid", &self.shared.pid)
            .finish()
    }
}

impl AddonProcess {
    /// Startet den Prozess (siehe Dateikopf). Liefert das Handle und den Ereigniskanal.
    pub fn spawn(spec: SpawnSpec) -> Result<(AddonProcess, Receiver<ProcessEvent>), SpawnError> {
        let SpawnSpec {
            addon_id,
            program,
            args,
            cwd,
            env,
            vars,
            limits,
            log,
        } = spec;
        if program.as_os_str().is_empty() {
            return Err(SpawnError::ProgramNotFound(String::new()));
        }
        if !cwd.is_dir() {
            return Err(SpawnError::WorkingDir(cwd.to_string_lossy().into_owned()));
        }
        let full_env =
            build_environment(&host_environment(), cfg!(windows), &env, &addon_id, &vars);
        let plan = Plan {
            program: program.clone(),
            args: args.clone(),
            cwd: cwd.clone(),
            env: full_env,
            memory: limits.max_memory_bytes,
        };
        let Spawned { mut child, tree } = run_on_supervisor(move || start_child(plan))??;

        let pid = child.id();
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            tree.kill();
            let _ = child.kill();
            let _ = child.wait();
            return Err(SpawnError::Os(
                "Standardein-/-ausgabe des Prozesses nicht verfügbar".to_string(),
            ));
        };

        let (wake_tx, wake_rx) = mpsc::channel::<()>();
        let (events_tx, events_rx) =
            mpsc::sync_channel::<ProcessEvent>(limits.event_capacity.max(16));
        let shared = Arc::new(Shared {
            addon_id: addon_id.clone(),
            pid,
            started: Instant::now(),
            tree,
            exit: Mutex::new(None),
            exited: Condvar::new(),
            forced: AtomicBool::new(false),
            queue: WriteQueue::new(limits.queue_messages.max(1), limits.queue_bytes.max(1)),
            wake: wake_tx,
            log,
            limits: limits.clone(),
        });
        shared.host_log(&format!(
            "Start: {} {} (Arbeitsordner {}, PID {pid})",
            program.to_string_lossy(),
            args.join(" "),
            cwd.to_string_lossy()
        ));

        let emitter = Emitter {
            tx: events_tx,
            shared: Arc::clone(&shared),
        };
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let handle = AddonProcess {
            shared: Arc::clone(&shared),
        };
        // Bei einem Fehler beendet das Verwerfen von `handle` (Drop) den Prozess wieder.
        {
            let shared = Arc::clone(&shared);
            let emitter = emitter.clone();
            spawn_thread(&addon_id, "warten", move || {
                waiter_loop(shared, child, wake_rx, done_rx, emitter);
            })?;
        }
        {
            let shared = Arc::clone(&shared);
            spawn_thread(&addon_id, "stdin", move || writer_loop(shared, stdin))?;
        }
        {
            let shared = Arc::clone(&shared);
            let emitter = emitter.clone();
            let done = done_tx.clone();
            spawn_thread(&addon_id, "stdout", move || {
                stdout_loop(shared, stdout, emitter, done);
            })?;
        }
        {
            let shared = Arc::clone(&shared);
            spawn_thread(&addon_id, "stderr", move || {
                stderr_loop(shared, stderr, emitter, done_tx);
            })?;
        }
        Ok((handle, events_rx))
    }

    /// ID des Add-ons.
    pub fn addon_id(&self) -> &str {
        &self.shared.addon_id
    }

    /// Prozess-ID.
    pub fn pid(&self) -> u32 {
        self.shared.pid
    }

    /// Protokoll des Add-ons (falls angegeben).
    pub fn log(&self) -> Option<&AddonLog> {
        self.shared.log.as_ref()
    }

    /// Läuft der Prozess noch?
    pub fn is_running(&self) -> bool {
        !self.shared.has_exited()
    }

    /// Ende-Angaben, sobald der Prozess beendet ist.
    pub fn exit_info(&self) -> Option<ExitInfo> {
        lock(&self.shared.exit).clone()
    }

    /// Reiht eine JSON-Zeile (ein abschließendes `\n`/`\r\n` ist erlaubt) in die Schreibwarteschlange ein.
    /// Blockiert nie.
    pub fn send(&self, line: &str) -> Result<(), SendError> {
        let line = line
            .strip_suffix('\n')
            .map(|rest| rest.strip_suffix('\r').unwrap_or(rest))
            .unwrap_or(line);
        if line.contains('\n') || line.contains('\r') {
            return Err(SendError::InvalidLine);
        }
        self.shared.queue.push(line.to_string())
    }

    /// Wie [`AddonProcess::send`] für eine Protokollnachricht.
    pub fn send_message(&self, message: &Message) -> Result<(), SendError> {
        self.send(&message.to_line())
    }

    /// Schließt stdin, sobald alles Eingereihte geschrieben ist (das Add-on sieht EOF).
    pub fn close_stdin(&self) {
        self.shared.queue.close();
    }

    /// (Nachrichten, Bytes) in der Schreibwarteschlange, die gerade geschriebene eingeschlossen.
    pub fn backlog(&self) -> (usize, usize) {
        self.shared.queue.backlog()
    }

    /// Alter der ältesten noch nicht vollständig geschriebenen Nachricht – wächst, wenn das Add-on
    /// stdin nicht liest (Hängen, A.6.2: > 10 s ⇒ beenden).
    pub fn oldest_pending_age(&self) -> Option<Duration> {
        self.shared.queue.oldest_age()
    }

    /// Wartet höchstens `timeout` auf das Prozessende.
    pub fn wait_exit(&self, timeout: Duration) -> Option<ExitInfo> {
        let guard = lock(&self.shared.exit);
        let (guard, _) = self
            .shared
            .exited
            .wait_timeout_while(guard, timeout, |exit| exit.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        guard.clone()
    }

    /// Beendet den ganzen Prozessbaum sofort (blockiert nicht; das Ende meldet das Ereignis `Exit`).
    pub fn kill(&self) {
        self.shared.forced.store(true, Ordering::SeqCst);
        self.shared.queue.abort();
        self.shared.tree.kill();
        let _ = self.shared.wake.send(());
    }

    /// Stufenweises Beenden: stdin schließen → bis `grace` auf freiwilliges Ende warten → (Unix) `SIGTERM`
    /// an die Gruppe und [`Limits::term_wait`] warten → ganzen Baum beenden. Liefert das Ende. Blockiert
    /// höchstens ≈ `grace` + `term_wait` + 5 s; aus `async`-Code in `spawn_blocking` aufrufen.
    pub fn terminate(&self, grace: Duration) -> ExitInfo {
        self.close_stdin();
        if let Some(info) = self.wait_exit(grace) {
            return info;
        }
        self.shared.forced.store(true, Ordering::SeqCst);
        self.shared
            .host_log("Beenden: Frist abgelaufen, Prozess wird beendet");
        if self.shared.tree.soft_kill() {
            if let Some(info) = self.wait_exit(self.shared.limits.term_wait) {
                return info;
            }
        }
        self.kill();
        self.wait_exit(KILL_WAIT)
            .unwrap_or_else(|| self.shared.fallback_exit())
    }
}

impl Drop for AddonProcess {
    fn drop(&mut self) {
        if !self.shared.has_exited() {
            self.kill();
        } else {
            self.shared.queue.abort();
        }
    }
}

fn spawn_thread<F>(addon_id: &str, role: &str, work: F) -> Result<(), SpawnError>
where
    F: FnOnce() + Send + 'static,
{
    let short: String = addon_id.chars().take(40).collect();
    thread::Builder::new()
        .name(format!("addon-{short}-{role}"))
        .spawn(work)
        .map(|_| ())
        .map_err(|error| SpawnError::Os(format!("Thread nicht startbar: {error}")))
}

// ------------------------------------------------------------------ Threads

fn waiter_loop(
    shared: Arc<Shared>,
    mut child: Child,
    wake: Receiver<()>,
    readers_done: Receiver<()>,
    emitter: Emitter,
) {
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => {
                let _ = child.kill();
                break child.wait().ok();
            }
        }
        match wake.recv_timeout(WAIT_POLL) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            // Alle Sender weg (Prozess-Handle und Leser verworfen): trotzdem weiter pollen.
            Err(RecvTimeoutError::Disconnected) => thread::sleep(WAIT_POLL),
        }
    };
    // Reste des Baums (Enkel, die den Elternprozess überlebt haben) beenden, danach nichts mehr signalisieren.
    shared.tree.kill();
    shared.tree.mark_gone();
    shared.queue.abort();

    // Die Leser lesen den Rest der Pipes (Daten bleiben nach dem Tod des Schreibers lesbar).
    let deadline = Instant::now() + READER_JOIN;
    for _ in 0..2 {
        let left = deadline.saturating_duration_since(Instant::now());
        if readers_done.recv_timeout(left).is_err() {
            break;
        }
    }

    let info = ExitInfo {
        code: status.as_ref().and_then(|status| status.code()),
        signal: status.as_ref().and_then(signal_of),
        duration: shared.started.elapsed(),
        forced: shared.forced.load(Ordering::SeqCst),
    };
    let how = match (info.code, info.signal) {
        (_, Some(signal)) => format!("Signal {signal}"),
        (Some(code), None) => format!("Code {code}"),
        (None, None) => "unbekannt".to_string(),
    };
    shared.host_log(&format!(
        "Ende: {how} nach {:.2} s{}",
        info.duration.as_secs_f64(),
        if info.forced { " (erzwungen)" } else { "" }
    ));
    {
        let mut exit = lock(&shared.exit);
        *exit = Some(info.clone());
        shared.exited.notify_all();
    }
    emitter.emit(ProcessEvent::Exit(info));
}

fn writer_loop(shared: Arc<Shared>, mut stdin: ChildStdin) {
    while let Some(line) = shared.queue.pop() {
        let result = stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush());
        shared.queue.finish_item();
        if result.is_err() {
            shared.queue.abort();
            break;
        }
    }
    // `stdin` wird hier verworfen → das Add-on sieht EOF.
}

fn stdout_loop(shared: Arc<Shared>, mut out: ChildStdout, emitter: Emitter, done: Sender<()>) {
    let mut framer = LineFramer::with_limit(shared.limits.max_line_bytes);
    let mut garbage = GarbageCounter::default();
    let mut buffer = vec![0u8; READ_CHUNK];
    let mut alive = true;
    while alive {
        let read = match out.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let frames = framer.push(buffer.get(..read).unwrap_or(&[]));
        alive = handle_frames(&shared, &emitter, &mut garbage, frames);
    }
    if alive && !framer.is_poisoned() {
        handle_frames(&shared, &emitter, &mut garbage, framer.finish());
    }
    let _ = shared.wake.send(());
    let _ = done.send(());
}

/// `false`, wenn nicht weitergelesen werden soll (Überlauf).
fn handle_frames(
    shared: &Arc<Shared>,
    emitter: &Emitter,
    garbage: &mut GarbageCounter,
    frames: Vec<Frame>,
) -> bool {
    for frame in frames {
        match frame {
            Frame::Line(line) => {
                emitter.emit(ProcessEvent::Line(line));
            }
            Frame::Garbage(preview) => {
                if let Some(log) = &shared.log {
                    log.log(LogSource::Stdout, &preview);
                }
                let hint = garbage.note();
                if hint {
                    shared.host_log(
                        "Das Add-on schreibt Text auf die Standardausgabe; bitte stderr verwenden",
                    );
                }
                emitter.emit(ProcessEvent::Garbage { preview, hint });
            }
            Frame::Overflow => {
                shared.host_log(&format!(
                    "Zeile auf der Standardausgabe länger als {} Bytes: Add-on wird beendet",
                    shared.limits.max_line_bytes
                ));
                shared.forced.store(true, Ordering::SeqCst);
                shared.queue.abort();
                shared.tree.kill();
                emitter.emit(ProcessEvent::Overflow);
                return false;
            }
        }
    }
    true
}

/// Zerlegt stderr in Zeilen; zu lange Zeilen werden gekürzt (der Rest bis zum Zeilenende verworfen).
#[derive(Debug)]
struct LineSplitter {
    current: Vec<u8>,
    truncated: bool,
    max: usize,
}

impl LineSplitter {
    fn new(max: usize) -> Self {
        Self {
            current: Vec::new(),
            truncated: false,
            max: max.max(16),
        }
    }

    fn append(&mut self, part: &[u8]) {
        let room = self.max.saturating_sub(self.current.len());
        if part.len() > room {
            self.truncated = true;
        }
        let take = room.min(part.len());
        self.current
            .extend_from_slice(part.get(..take).unwrap_or(&[]));
    }

    fn take_line(&mut self) -> Option<String> {
        let text = String::from_utf8_lossy(&self.current)
            .trim_end_matches('\r')
            .to_string();
        let truncated = self.truncated;
        self.current.clear();
        self.truncated = false;
        if text.trim().is_empty() {
            return None;
        }
        Some(if truncated {
            format!("{text} …[gekürzt]")
        } else {
            text
        })
    }

    fn feed(&mut self, chunk: &[u8], out: &mut Vec<String>) {
        let mut rest = chunk;
        while !rest.is_empty() {
            match rest.iter().position(|byte| *byte == b'\n') {
                Some(end) => {
                    let (head, tail) = rest.split_at(end);
                    self.append(head);
                    out.extend(self.take_line());
                    rest = tail.get(1..).unwrap_or(&[]);
                }
                None => {
                    self.append(rest);
                    break;
                }
            }
        }
    }

    fn finish(&mut self) -> Option<String> {
        if self.current.is_empty() {
            return None;
        }
        self.take_line()
    }
}

fn stderr_loop(shared: Arc<Shared>, mut err: ChildStderr, emitter: Emitter, done: Sender<()>) {
    let limit = shared.limits.stderr_bytes_per_sec;
    let mut splitter = LineSplitter::new(shared.limits.stderr_line_bytes);
    let mut buffer = vec![0u8; READ_CHUNK];
    let mut window = Instant::now();
    let mut used: usize = 0;
    let mut dropped: u64 = 0;
    let mut lines: Vec<String> = Vec::new();

    let report = |dropped: &mut u64| {
        if *dropped > 0 {
            shared.host_log(&format!(
                "{} stderr-Zeilen verworfen (mehr als {} Bytes pro Sekunde)",
                *dropped, limit
            ));
            *dropped = 0;
        }
    };

    loop {
        let read = match err.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        if window.elapsed() >= Duration::from_secs(1) {
            report(&mut dropped);
            window = Instant::now();
            used = 0;
        }
        used = used.saturating_add(read);
        let throttled = used > limit;
        lines.clear();
        splitter.feed(buffer.get(..read).unwrap_or(&[]), &mut lines);
        for line in lines.drain(..) {
            if throttled {
                dropped = dropped.saturating_add(1);
                continue;
            }
            if let Some(log) = &shared.log {
                log.log(LogSource::Stderr, &line);
            }
            if shared.limits.forward_stderr {
                emitter.try_emit(ProcessEvent::Stderr(line));
            }
        }
    }
    if let Some(line) = splitter.finish() {
        if let Some(log) = &shared.log {
            log.log(LogSource::Stderr, &line);
        }
    }
    report(&mut dropped);
    let _ = done.send(());
}

// ------------------------------------------------------------------ Tests (rein)

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn host(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    fn vars() -> VisutexVars {
        VisutexVars {
            api_version: "1.0".into(),
            app_version: "0.2.1".into(),
            locale: "de".into(),
            data_dir: PathBuf::from("/daten/demo"),
        }
    }

    #[test]
    fn umgebung_laesst_geheimnisse_weg() {
        let env = build_environment(
            &host(&[
                ("PATH", "/usr/bin"),
                ("HOME", "/home/x"),
                ("LC_ALL", "de_DE.UTF-8"),
                ("XDG_RUNTIME_DIR", "/run/user/1"),
                ("GITHUB_TOKEN", "geheim"),
                ("AWS_SECRET_ACCESS_KEY", "geheim"),
                ("PYTHONHOME", "/app/python"),
                ("VISUTEX_UPDATE_FEED", "http://x"),
                ("LD_LIBRARY_PATH", "/lib"),
            ]),
            false,
            &BTreeMap::new(),
            "demo",
            &vars(),
        );
        assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin"));
        assert_eq!(env.get("HOME").map(String::as_str), Some("/home/x"));
        assert!(env.contains_key("LC_ALL") && env.contains_key("XDG_RUNTIME_DIR"));
        for gone in [
            "GITHUB_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "PYTHONHOME",
            "VISUTEX_UPDATE_FEED",
            "LD_LIBRARY_PATH",
        ] {
            assert!(!env.contains_key(gone), "{gone} darf nicht vererbt werden");
        }
        assert_eq!(
            env.get("VISUTEX_ADDON_ID").map(String::as_str),
            Some("demo")
        );
        assert_eq!(env.get("VISUTEX_LOCALE").map(String::as_str), Some("de"));
        assert_eq!(
            env.get("VISUTEX_API_VERSION").map(String::as_str),
            Some("1.0")
        );
        assert_eq!(
            env.get("VISUTEX_APP_VERSION").map(String::as_str),
            Some("0.2.1")
        );
        assert_eq!(
            env.get("VISUTEX_DATA_DIR").map(String::as_str),
            Some("/daten/demo")
        );
    }

    #[test]
    fn umgebung_windows_gross_klein_und_zusatz() {
        let mut extra = BTreeMap::new();
        extra.insert("MEIN_WERT".to_string(), "1".to_string());
        extra.insert("VISUTEX_ADDON_ID".to_string(), "boese".to_string());
        extra.insert("visutex_locale".to_string(), "xx".to_string());
        let env = build_environment(
            &host(&[
                ("Path", "C:\\Windows"),
                ("SystemRoot", "C:\\Windows"),
                ("TEMP", "C:\\Temp"),
                ("OPENAI_API_KEY", "geheim"),
                ("=C:", "C:\\"),
            ]),
            true,
            &extra,
            "demo",
            &vars(),
        );
        assert!(
            env.contains_key("Path") && env.contains_key("SystemRoot") && env.contains_key("TEMP")
        );
        assert!(!env.contains_key("OPENAI_API_KEY") && !env.contains_key("=C:"));
        assert_eq!(env.get("MEIN_WERT").map(String::as_str), Some("1"));
        // VISUTEX_* aus dem Manifest wird ignoriert, die App-Werte gewinnen.
        assert_eq!(
            env.get("VISUTEX_ADDON_ID").map(String::as_str),
            Some("demo")
        );
        assert_eq!(env.get("VISUTEX_LOCALE").map(String::as_str), Some("de"));
        assert!(!env.contains_key("visutex_locale"));
    }

    #[test]
    fn appimage_wird_bereinigt() {
        let env = build_environment(
            &host(&[
                ("APPDIR", "/tmp/.mount_visu"),
                ("APPIMAGE", "/home/x/VisuTeX.AppImage"),
                ("ARGV0", "visutex"),
                ("OWD", "/home/x"),
                ("PATH", "/tmp/.mount_visu/usr/bin:/usr/bin:/bin"),
                ("LD_LIBRARY_PATH", "/tmp/.mount_visu/usr/lib:/opt/eigen/lib"),
                ("XDG_DATA_DIRS", "/tmp/.mount_visu/usr/share:/usr/share"),
                ("PYTHONHOME", "/tmp/.mount_visu/usr"),
                ("PYTHONPATH", "/tmp/.mount_visu/usr/lib/python3"),
                ("GTK_PATH", "/tmp/.mount_visu/usr/lib/gtk"),
                ("GDK_PIXBUF_MODULE_FILE", "/tmp/.mount_visu/x"),
                ("QT_PLUGIN_PATH", "/tmp/.mount_visu/q"),
                ("HOME", "/home/x"),
            ]),
            false,
            &BTreeMap::new(),
            "demo",
            &vars(),
        );
        assert_eq!(env["PATH"], "/usr/bin:/bin");
        assert_eq!(env["LD_LIBRARY_PATH"], "/opt/eigen/lib");
        assert_eq!(env["XDG_DATA_DIRS"], "/usr/share");
        for gone in [
            "APPDIR",
            "APPIMAGE",
            "ARGV0",
            "OWD",
            "PYTHONHOME",
            "PYTHONPATH",
            "GTK_PATH",
            "GDK_PIXBUF_MODULE_FILE",
            "QT_PLUGIN_PATH",
        ] {
            assert!(!env.contains_key(gone), "{gone}");
        }
        // Nur AppImage-Pfade → LD_LIBRARY_PATH entfällt ganz.
        let env = build_environment(
            &host(&[
                ("APPDIR", "/tmp/.mount_visu"),
                ("LD_LIBRARY_PATH", "/tmp/.mount_visu/usr/lib"),
                ("PATH", "/tmp/.mount_visu/usr/bin"),
            ]),
            false,
            &BTreeMap::new(),
            "demo",
            &vars(),
        );
        assert!(!env.contains_key("LD_LIBRARY_PATH"));
        // PATH wird nie leer.
        assert_eq!(env["PATH"], "/tmp/.mount_visu/usr/bin");
    }

    #[test]
    fn programm_im_addon_wird_geprueft() {
        let dir = std::env::temp_dir().join(format!("visutex-resolve-{}", std::process::id()));
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let tool = bin.join("werkzeug.exe");
        std::fs::write(&tool, b"x").unwrap();
        std::fs::write(bin.join("skript.bat"), b"x").unwrap();

        let found = resolve_program("bin/werkzeug.exe", &dir, false).unwrap();
        assert_eq!(found, tool);
        assert!(matches!(
            resolve_program("../draussen.exe", &dir, false),
            Err(SpawnError::ProgramNotAllowed(_))
        ));
        assert!(matches!(
            resolve_program(&tool.to_string_lossy(), &dir, false),
            Err(SpawnError::ProgramNotAllowed(_))
        ));
        // Entwicklermodus: absolut erlaubt.
        assert!(resolve_program(&tool.to_string_lossy(), &dir, true).is_ok());
        assert!(matches!(
            resolve_program("bin/fehlt.exe", &dir, false),
            Err(SpawnError::ProgramNotFound(_))
        ));
        if cfg!(windows) {
            assert!(matches!(
                resolve_program("bin/skript.bat", &dir, false),
                Err(SpawnError::ProgramNotAllowed(_))
            ));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn programmname_wird_im_path_gesucht() {
        let name = if cfg!(windows) { "cmd" } else { "sh" };
        let found = resolve_program(name, Path::new("."), false).unwrap();
        assert!(found.is_file());
        assert!(matches!(
            resolve_program("dieses-programm-gibt-es-nicht-42", Path::new("."), false),
            Err(SpawnError::ProgramNotFound(_))
        ));
    }

    #[test]
    fn path_suche_windows_nimmt_nur_exe_und_com() {
        let dir = std::env::temp_dir().join(format!("visutex-pathext-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("nurbat.bat"), b"x").unwrap();
        std::fs::write(dir.join("echt.exe"), b"x").unwrap();
        // Unix verlangt zusätzlich das Ausführungsrecht (`is_executable`).
        #[cfg(unix)]
        for name in ["nurbat.bat", "echt.exe"] {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(dir.join(name), mode).unwrap();
        }
        let path = std::env::join_paths([&dir]).unwrap();
        assert!(find_in_path("nurbat", &path, true, ".COM;.EXE;.BAT").is_none());
        assert_eq!(
            find_in_path("echt", &path, true, ".COM;.EXE;.BAT"),
            Some(dir.join("echt.exe"))
        );
        assert_eq!(
            find_in_path("echt", &path, true, ""),
            Some(dir.join("echt.exe"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zeilenteiler_kuerzt_und_setzt_fort() {
        let mut splitter = LineSplitter::new(16);
        let mut out = Vec::new();
        splitter.feed(b"eins\r\nzwei", &mut out);
        splitter.feed(b" und mehr\n\n", &mut out);
        splitter.feed(&[b'x'; 100], &mut out);
        splitter.feed(b"\nrest", &mut out);
        assert_eq!(out[0], "eins");
        assert_eq!(out[1], "zwei und mehr");
        assert!(out[2].starts_with("xxxxxxxxxxxxxxxx") && out[2].ends_with("…[gekürzt]"));
        assert_eq!(out.len(), 3);
        assert_eq!(splitter.finish().as_deref(), Some("rest"));
    }

    #[test]
    fn warteschlange_begrenzt() {
        let queue = WriteQueue::new(3, 20);
        assert!(queue.push("a".into()).is_ok());
        assert!(queue.push("b".into()).is_ok());
        assert!(queue.push("c".into()).is_ok());
        assert_eq!(queue.push("d".into()), Err(SendError::Full));
        assert_eq!(queue.pop().as_deref(), Some("a"));
        assert!(queue.oldest_age().is_some());
        queue.finish_item();
        assert!(queue.push("d".into()).is_ok());
        assert_eq!(queue.push("x".repeat(21)), Err(SendError::TooLarge));
        assert_eq!(queue.backlog().0, 3);
        queue.close();
        assert_eq!(queue.push("e".into()), Err(SendError::Closed));
        // Rest wird noch ausgeliefert, danach Ende.
        assert_eq!(queue.pop().as_deref(), Some("b"));
        assert_eq!(queue.pop().as_deref(), Some("c"));
        assert_eq!(queue.pop().as_deref(), Some("d"));
        assert_eq!(queue.pop(), None);
    }
}
