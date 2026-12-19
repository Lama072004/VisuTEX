//! Setz-Dienst als Kindprozess (R3-6, Plan `R3_live_wysiwyg.md` 4.4).
//!
//! Die TeX-Engine (Tectonic, C-Zustand, nicht abbrechbar) setzt das Dokument in einem **eigenen
//! Prozess** – derselben EXE mit dem Unterbefehl [`WORKER_FLAG`] (Verzweigung in `main.rs` vor
//! Tauri, Single-Instance und Fenstern). Dadurch:
//! - **Abbruch** eines laufenden Laufs = Prozess beenden (Live-Setzen, R3-7),
//! - ein **Absturz** der Engine trifft die App nicht,
//! - im Leerlauf läuft nichts (ein Prozess je Lauf),
//! - Formatbau/Gleichheitsprüfung (R3-3/R3-5) blockieren das Setzen des Dokuments nicht.
//!
//! **Protokoll** (Version [`PROTOCOL_VERSION`] + App-Version, fest, keine beliebigen Argumente): Der
//! Elternprozess legt einen eigenen Arbeitsordner im **benutzereigenen** Ordner [`temp_root`] an
//! (Unix: `$XDG_RUNTIME_DIR/visutex-tex-dienst` bzw. `<Temp>/visutex-tex-dienst-<uid>`, Rechte 0700,
//! Eigentümer geprüft, kein Symlink; Windows: `%TEMP%` ist benutzereigen) – Hilfsdateien des letzten
//! Laufs in `seed/` –, startet `visutex --tex-dienst` (Arbeitsordner = dieser Ordner, ohne Shell,
//! Windows: Job-Objekt + kein Fenster, Unix: eigene Prozessgruppe + `PR_SET_PDEATHSIG`; über
//! [`crate::addon_runtime::process::AddonProcess`]) und schreibt **eine** JSON-Zeile ([`WorkerJob`])
//! auf stdin. Der Dienst antwortet mit JSON-Zeilen ([`WorkerLine`]): `ready`, beliebig viele
//! `progress`, zum Schluss `finished`; das Ergebnis (`done`/`built`/`failed`) steht in
//! `out/result.json`, PDF, SyncTeX und Hilfsdateien liegen daneben (fremder Text auf stdout kann das
//! Ergebnis so nicht zerstören).
//!
//! **Was der Dienst liest und schreibt:** Er nimmt nur Arbeitsordner direkt unter [`temp_root`] an und
//! legt dort seine Ergebnisse ab. Darüber hinaus tut die Engine dasselbe wie im App-Prozess: sie liest
//! Bundle, Projektordner und Add-on-Suchpfade aus dem Auftrag und schreibt in die Caches der App
//! (Tectonic-Formatordner `tex-formats`, Online-Paket-Cache, Fontconfig-Cache; der Formatbau R3-3
//! atomar in den Formatordner). Diese Pfade prüft der Dienst nicht eigens – der Auftrag kommt von der
//! eigenen App über eine Pipe; wer den Unterbefehl selbst aufruft, hat dieselben Rechte wie die App.
//! Shell-Escape bleibt aus. Zeitlimit [`JOB_TIMEOUT`] (mit Online-Nachladen [`JOB_TIMEOUT_ONLINE`]).
//!
//! Rückfall: Alles vor `ready` (Start scheitert, Auftrag/Version passt nicht, z. B. EXE während des
//! Laufs ersetzt) schaltet den Dienst ab und setzt im App-Prozess (`compile.rs`); nach
//! [`RETRY_AFTER`] wird er erneut versucht.

use crate::addon_runtime::process::{AddonProcess, Limits, ProcessEvent, SpawnSpec, VisutexVars};
use crate::compile::{is_aux_name, AuxFiles, EngineJob, EngineRun, MAIN_NAME};
use crate::texbundle::BundleConfig;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::io::{BufRead, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Unterbefehl der EXE.
pub const WORKER_FLAG: &str = "--tex-dienst";
pub const PROTOCOL_VERSION: u32 = 2;
/// Längster erlaubter Lauf (Endlosschleifen in TeX).
pub const JOB_TIMEOUT: Duration = Duration::from_secs(300);
/// Längster Lauf mit erlaubtem Nachladen von Paketen (langsame Leitung).
pub const JOB_TIMEOUT_ONLINE: Duration = Duration::from_secs(900);
/// Bis hierhin muss der Dienst `ready` melden, sonst gilt er als nicht verfügbar.
const READY_TIMEOUT: Duration = Duration::from_secs(20);
/// Nach dieser Zeit wird ein abgeschalteter Dienst erneut versucht.
pub const RETRY_AFTER: Duration = Duration::from_secs(10 * 60);
/// Größte Auftragszeile (Dokumenttext + Einstellungen).
const MAX_JOB_BYTES: u64 = 256 * 1024 * 1024;
const TEMP_FOLDER: &str = "visutex-tex-dienst";
/// So viele letzte stderr-Zeilen des Dienstes erscheinen in Fehlermeldungen.
const STDERR_LINES: usize = 12;

/// Version der App im Auftrag: eine während des Laufs ersetzte EXE lehnt fremde Aufträge ab.
fn app_version() -> String {
    format!("{}+p{PROTOCOL_VERSION}", env!("CARGO_PKG_VERSION"))
}

// ---------------------------------------------------------------- Abbruch

/// Abbruchmarke eines Laufs (geteilt zwischen Befehl und Lauf).
#[derive(Clone, Default, Debug)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// (Besitzer, Laufnummer, Marke) der laufenden Live-/F5-Läufe.
static LIVE: Mutex<Vec<(String, u64, CancelToken)>> = Mutex::new(Vec::new());

/// Neuer Lauf für `owner` (Fenster bzw. `<Fenster>#f5`) mit Laufnummer `seq` (aus der Oberfläche,
/// steigend): bricht den vorigen Lauf ab und liefert die Marke des neuen (R3-7: nie Stau hinter
/// einem veralteten Lauf). Trifft ein **älterer** Lauf zu spät ein (kleinere Nummer als der
/// laufende), bleibt der neuere unberührt und der ältere ist sofort abgebrochen (Review M3).
pub fn begin_live(owner: &str, seq: u64) -> CancelToken {
    let token = CancelToken::default();
    let mut live = LIVE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(index) = live.iter().position(|(known, _, _)| known == owner) {
        if live[index].1 > seq {
            token.cancel();
            return token;
        }
        live.remove(index).2.cancel();
    }
    live.push((owner.to_string(), seq, token.clone()));
    token
}

/// Laufenden Lauf von `owner` abbrechen (z. B. vor F5 oder beim Schließen des Fensters).
pub fn cancel_live(owner: &str) {
    let mut live = LIVE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(index) = live.iter().position(|(known, _, _)| known == owner) {
        live.remove(index).2.cancel();
    }
}

/// Lauf beendet: Marke austragen (nur, wenn sie noch die aktuelle ist).
pub fn end_live(owner: &str, token: &CancelToken) {
    let mut live = LIVE.lock().unwrap_or_else(|p| p.into_inner());
    live.retain(|(known, _, current)| !(known == owner && Arc::ptr_eq(&current.0, &token.0)));
}

// ---------------------------------------------------------------- Ein-/Ausschalten

static PROGRAM: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Grund + Zeitpunkt der Abschaltung (`None` beim Zeitpunkt = dauerhaft, Tests).
static DISABLED: Mutex<Option<(String, Option<Instant>)>> = Mutex::new(None);
/// Nur für Tests: andere Protokollversion in den Auftrag schreiben (H1-Rückfall prüfen).
static PROTOCOL_OVERRIDE: AtomicU32 = AtomicU32::new(0);

/// Setz-Dienst einschalten: `program` ist die EXE mit dem Unterbefehl (App: eigene EXE;
/// Tests: `CARGO_BIN_EXE_visutex`). Ohne Aufruf setzt alles im App-Prozess.
pub fn enable(program: PathBuf) {
    *PROGRAM.lock().unwrap_or_else(|p| p.into_inner()) = Some(program);
    *DISABLED.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

/// EXE mit den Unterbefehlen (`None` = nicht eingeschaltet, z. B. in Unit-Tests); auch für das
/// Lesen fremder PDFs im Kindprozess ([`crate::pdf_worker`]).
pub fn program() -> Option<PathBuf> {
    PROGRAM.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// Setz-Dienst dauerhaft ausschalten (Tests; `None` = wieder wie nach dem Start).
pub fn set_disabled(reason: Option<&str>) {
    *DISABLED.lock().unwrap_or_else(|p| p.into_inner()) =
        reason.map(|reason| (reason.to_string(), None));
}

/// Nur für Tests: Protokollversion des Auftrags verfälschen (`None` = richtig).
pub fn set_protocol_override(version: Option<u32>) {
    PROTOCOL_OVERRIDE.store(version.unwrap_or(0), Ordering::SeqCst);
}

/// Abschalten (Dienst nicht startbar) – im App-Prozess geht es weiter; nach [`RETRY_AFTER`] wird
/// der Dienst erneut versucht (Review N6).
pub fn disable(reason: &str) {
    eprintln!("VisuTeX: Setz-Dienst nicht verfügbar, setze im App-Prozess ({reason})");
    *DISABLED.lock().unwrap_or_else(|p| p.into_inner()) =
        Some((reason.to_string(), Some(Instant::now())));
}

/// Ist der Setz-Dienst eingeschaltet und nicht (mehr) abgeschaltet?
pub fn enabled() -> bool {
    if PROGRAM.lock().unwrap_or_else(|p| p.into_inner()).is_none() {
        return false;
    }
    let mut disabled = DISABLED.lock().unwrap_or_else(|p| p.into_inner());
    match &*disabled {
        None => true,
        Some((_, Some(since))) if since.elapsed() > RETRY_AFTER => {
            *disabled = None;
            true
        }
        Some(_) => false,
    }
}

/// Grund, aus dem der Dienst abgeschaltet wurde (Systemprüfung/Tests).
pub fn disabled_reason() -> Option<String> {
    DISABLED
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .map(|(reason, _)| reason.clone())
}

// ---------------------------------------------------------------- Benutzereigene Temp-Ordner (M2)

/// Pfad des benutzereigenen Temp-Ordners `name` (ohne ihn anzulegen). Unix:
/// `$XDG_RUNTIME_DIR/<name>` (nur dem Benutzer zugänglich) bzw. `<Temp>/<name>-<uid>`;
/// Windows: `%TEMP%\<name>` (`%TEMP%` liegt im Benutzerprofil).
pub fn private_path(name: &str) -> PathBuf {
    #[cfg(unix)]
    {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute() && dir.is_dir());
        match runtime {
            Some(dir) => dir.join(name),
            // SAFETY: geteuid hat keine Vorbedingungen.
            None => std::env::temp_dir().join(format!("{name}-{}", unsafe { libc::geteuid() })),
        }
    }
    #[cfg(not(unix))]
    {
        std::env::temp_dir().join(name)
    }
}

/// Legt `dir` benutzereigen an bzw. prüft ihn (Unix: Rechte 0700, Eigentümer = Benutzer, kein
/// Symlink – ein von einem anderen Benutzer vorab angelegter Ordner wird abgelehnt).
pub fn ensure_private(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        match std::fs::DirBuilder::new().mode(0o700).create(dir) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(format!("Ordner {} nicht angelegt: {error}", dir.display())),
        }
        let meta = std::fs::symlink_metadata(dir).map_err(|error| error.to_string())?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(format!("{} ist kein eigener Ordner", dir.display()));
        }
        // SAFETY: geteuid hat keine Vorbedingungen.
        if meta.uid() != unsafe { libc::geteuid() } {
            return Err(format!("{} gehört einem anderen Benutzer", dir.display()));
        }
        if meta.mode() & 0o077 != 0 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))
    }
}

/// Benutzereigener Temp-Ordner `name`, angelegt und geprüft.
pub fn private_dir(name: &str) -> Result<PathBuf, String> {
    let dir = private_path(name);
    ensure_private(&dir)?;
    Ok(dir)
}

/// Wie [`private_dir`]; scheitert die Prüfung (z. B. fremder Ordner gleichen Namens), wird ein
/// eindeutiger benutzereigener Ordner genommen, zuletzt der ungeprüfte Pfad.
pub fn private_dir_or_unique(name: &str) -> PathBuf {
    if let Ok(dir) = private_dir(name) {
        return dir;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.subsec_nanos());
    private_dir(&format!("{name}-{}-{nanos}", std::process::id()))
        .unwrap_or_else(|_| private_path(name))
}

/// Umgebung als UTF-8-Paare; nicht darstellbare Variablen entfallen (Review M1: `env::vars()`
/// panikt bei Nicht-Unicode-Werten). `VISUTEX_*` wird nicht weitergegeben.
pub(crate) fn unicode_env(
    vars: impl Iterator<Item = (OsString, OsString)>,
) -> BTreeMap<String, String> {
    vars.filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .filter(|(key, _)| !key.to_ascii_uppercase().starts_with("VISUTEX_"))
        .collect()
}

// ---------------------------------------------------------------- Protokoll

/// Bundle-Einstellungen (wie [`BundleConfig`], serialisierbar).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BundleSpec {
    pub embedded_zip: Option<PathBuf>,
    pub allow_online: bool,
    pub cache_dir: PathBuf,
    pub online_cache: Option<PathBuf>,
}

impl From<&BundleConfig> for BundleSpec {
    fn from(config: &BundleConfig) -> Self {
        Self {
            embedded_zip: config.embedded_zip.clone(),
            allow_online: config.allow_online,
            cache_dir: config.cache_dir.clone(),
            online_cache: config.online_cache.clone(),
        }
    }
}

impl From<BundleSpec> for BundleConfig {
    fn from(spec: BundleSpec) -> Self {
        Self {
            embedded_zip: spec.embedded_zip,
            allow_online: spec.allow_online,
            cache_dir: spec.cache_dir,
            online_cache: spec.online_cache,
        }
    }
}

/// Was der Dienst tun soll.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "art", rename_all = "camelCase")]
pub enum WorkerTask {
    /// Dokument setzen (Hilfsdateien in `seed/`, Namen in `seed`).
    Compile { job: EngineJob, seed: Vec<String> },
    /// Präambel-Format bauen (R3-3; legt es selbst atomar im Formatordner ab).
    BuildFormat {
        key: String,
        fixed: String,
        project_root: Option<PathBuf>,
        search_paths: Vec<PathBuf>,
    },
}

/// Auftrag (eine JSON-Zeile auf stdin).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkerJob {
    pub version: u32,
    /// App-Version (`<Paketversion>+p<Protokoll>`) – muss zur EXE des Dienstes passen
    #[serde(default)]
    pub app: String,
    /// Arbeitsordner (muss direkt unter [`temp_root`] liegen)
    pub dir: PathBuf,
    pub bundle: BundleSpec,
    pub task: WorkerTask,
}

/// Antwortzeilen des Dienstes (stdout).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum WorkerLine {
    /// Dienst gestartet, Auftrag gelesen und geprüft
    Ready,
    Progress {
        text: String,
    },
    /// Lauf fertig; `pdf`/`synctex` liegen in `out/`, Hilfsdateien `aux` in `out/aux/`
    Done {
        run: Box<EngineRun>,
        pdf: bool,
        synctex: bool,
        aux: Vec<String>,
    },
    /// Format gebaut (Sekunden)
    Built {
        secs: f32,
    },
    Failed {
        message: String,
    },
    /// Ergebnis liegt in `out/result.json` (stdout trägt nur das Signal)
    Finished,
}

/// Fehler eines Laufs im Dienst.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerError {
    /// Dienst nicht startbar oder lehnt den Auftrag vor `ready` ab → abschalten, im App-Prozess setzen
    Unavailable(String),
    /// Auftrag für diesen Lauf nicht übertragbar (z. B. Pfad nicht als UTF-8 darstellbar) → nur
    /// diesen Lauf im App-Prozess setzen
    Skip(String),
    /// abgebrochen (neuerer Lauf)
    Cancelled,
    /// Dienst gestartet, aber Lauf gescheitert (Absturz der Engine, Zeitlimit, Fehler)
    Failed(String),
}

/// Wurzel aller Arbeitsordner (benutzereigen, siehe [`private_path`]).
pub fn temp_root() -> PathBuf {
    private_path(TEMP_FOLDER)
}

/// Pfad ohne `.`/`..` (rein textuell) – Rückfall, wenn `canonicalize` scheitert (RAM-Disk u. Ä.).
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Liegt `dir` (existierend) direkt unter `root`?
fn is_inside(dir: &Path, root: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    match (dir.canonicalize(), root.canonicalize()) {
        (Ok(dir), Ok(root)) => dir.parent() == Some(root.as_path()),
        _ => {
            let (dir, root) = (normalize(dir), normalize(root));
            dir.parent() == Some(root.as_path())
        }
    }
}

fn read_aux_dir(dir: &Path, names: &[String]) -> Result<AuxFiles, String> {
    let mut files = AuxFiles::new();
    for name in names {
        if !is_aux_name(name) {
            return Err(format!("unzulässiger Name einer Hilfsdatei: {name}"));
        }
        let data = std::fs::read(dir.join(name))
            .map_err(|error| format!("Hilfsdatei {name} nicht lesbar: {error}"))?;
        files.insert(name.clone(), Arc::new(data));
    }
    Ok(files)
}

fn write_aux_dir(dir: &Path, files: &AuxFiles) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let mut names = Vec::new();
    for (name, data) in files {
        if !is_aux_name(name) {
            continue;
        }
        std::fs::write(dir.join(name), data.as_ref()).map_err(|error| error.to_string())?;
        names.push(name.clone());
    }
    names.sort();
    Ok(names)
}

// ---------------------------------------------------------------- Dienst (Kindprozess)

fn send_line(line: &WorkerLine) {
    if let Ok(text) = serde_json::to_string(line) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{text}");
        let _ = out.flush();
    }
}

/// Passt der Auftrag zu diesem Dienst (Protokoll und App-Version)?
fn job_matches(job: &WorkerJob) -> bool {
    job.version == PROTOCOL_VERSION && job.app == app_version()
}

/// Einstieg des Dienstes (`visutex --tex-dienst`); Rückgabe = Exit-Code.
pub fn worker_main() -> i32 {
    let mut line = String::new();
    let read = std::io::stdin()
        .lock()
        .take(MAX_JOB_BYTES)
        .read_line(&mut line);
    if read.is_err() || line.trim().is_empty() {
        send_line(&WorkerLine::Failed {
            message: "Kein Auftrag erhalten.".into(),
        });
        return 2;
    }
    let job: WorkerJob = match serde_json::from_str(line.trim()) {
        Ok(job) => job,
        Err(error) => {
            send_line(&WorkerLine::Failed {
                message: format!("Auftrag nicht lesbar: {error}"),
            });
            return 2;
        }
    };
    if !job_matches(&job) {
        send_line(&WorkerLine::Failed {
            message: format!(
                "Protokollversion {} / App {} passt nicht zu diesem Dienst ({PROTOCOL_VERSION} / {})",
                job.version,
                job.app,
                app_version()
            ),
        });
        return 2;
    }
    if !is_inside(&job.dir, &temp_root()) {
        send_line(&WorkerLine::Failed {
            message: "Arbeitsordner liegt nicht im Ordner des Setz-Dienstes.".into(),
        });
        return 2;
    }
    send_line(&WorkerLine::Ready);
    let config: BundleConfig = job.bundle.into();
    let mut progress = |text: &str| {
        send_line(&WorkerLine::Progress {
            text: text.to_string(),
        })
    };
    let dir = job.dir;
    let out = dir.join("out");
    let (result, code) = match job.task {
        WorkerTask::Compile {
            job: mut engine_job,
            seed,
        } => 'compile: {
            if !seed.is_empty() {
                match read_aux_dir(&dir.join("seed"), &seed) {
                    Ok(files) => engine_job.seed = Some(files),
                    Err(message) => break 'compile (WorkerLine::Failed { message }, 2),
                }
            }
            let mut run = crate::compile::run_engine(engine_job, &config, &mut progress);
            let written = (|| -> Result<(bool, bool, Vec<String>), String> {
                std::fs::create_dir_all(&out).map_err(|error| error.to_string())?;
                let pdf = match run.pdf.take() {
                    Some(pdf) => {
                        std::fs::write(out.join(format!("{MAIN_NAME}.pdf")), pdf)
                            .map_err(|error| error.to_string())?;
                        true
                    }
                    None => false,
                };
                let synctex = match run.synctex.take() {
                    Some(text) => {
                        std::fs::write(out.join(format!("{MAIN_NAME}.synctex")), text)
                            .map_err(|error| error.to_string())?;
                        true
                    }
                    None => false,
                };
                let aux = write_aux_dir(&out.join("aux"), &run.fresh_aux)?;
                Ok((pdf, synctex, aux))
            })();
            match written {
                Ok((pdf, synctex, aux)) => (
                    WorkerLine::Done {
                        run: Box::new(run),
                        pdf,
                        synctex,
                        aux,
                    },
                    0,
                ),
                Err(error) => (
                    WorkerLine::Failed {
                        message: format!("Ergebnis nicht geschrieben: {error}"),
                    },
                    1,
                ),
            }
        }
        WorkerTask::BuildFormat {
            key,
            fixed,
            project_root,
            search_paths,
        } => {
            progress("Präambel-Format wird gebaut …");
            match crate::texformat::build(
                &key,
                &fixed,
                &config,
                project_root.as_deref(),
                &search_paths,
            ) {
                Ok(secs) => (WorkerLine::Built { secs }, 0),
                Err(message) => (WorkerLine::Failed { message }, 1),
            }
        }
    };
    // Ergebnis als Datei (Review N4); stdout trägt nur das Signal
    let stored = std::fs::create_dir_all(&out)
        .and_then(|()| {
            let text = serde_json::to_vec(&result).map_err(std::io::Error::other)?;
            let temporary = out.join("result.json.tmp");
            std::fs::write(&temporary, text)?;
            std::fs::rename(&temporary, out.join("result.json"))
        })
        .is_ok();
    if stored {
        send_line(&WorkerLine::Finished);
    } else {
        send_line(&result);
    }
    code
}

// ---------------------------------------------------------------- Elternprozess

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

/// Eigener Arbeitsordner eines Laufs; wird beim Verwerfen gelöscht.
struct WorkDir(PathBuf);

impl WorkDir {
    fn create() -> Result<Self, String> {
        let root = temp_root();
        ensure_private(&root)?;
        let dir = root.join(format!(
            "{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).map_err(|error| error.to_string())?;
        Ok(Self(dir))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
            return;
        }
        // Gerade beendeter Dienst (Abbruch) hält den Ordner unter Windows noch kurz offen →
        // im Hintergrund erneut versuchen, ohne den Aufrufer warten zu lassen.
        let dir = self.0.clone();
        let _ = std::thread::Builder::new()
            .name("tex-dienst-aufraeumen".into())
            .spawn(move || {
                for _ in 0..50 {
                    std::thread::sleep(Duration::from_millis(100));
                    if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                        return;
                    }
                }
            });
    }
}

/// Liegen gebliebene Arbeitsordner (Absturz) älter als einen Tag entfernen; nur eigene Ordner.
pub fn clean_stale_dirs() {
    let Ok(entries) = std::fs::read_dir(temp_root()) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(24 * 3600));
        if old && entry.path().is_dir() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Startzeit des letzten Dienstes bis `ready` (Messung R3-6).
static LAST_READY_MS: AtomicU64 = AtomicU64::new(0);

pub fn last_ready_ms() -> u64 {
    LAST_READY_MS.load(Ordering::SeqCst)
}

/// Startet den Dienst, schickt den Auftrag und wartet auf das Ende. Liefert die letzte Zeile
/// (`done`/`built`/`failed`).
fn run_task(
    task: WorkerTask,
    config: &BundleConfig,
    dir: &WorkDir,
    progress: &mut dyn FnMut(&str),
    cancel: Option<&CancelToken>,
) -> Result<WorkerLine, WorkerError> {
    let program = PROGRAM
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
        .ok_or_else(|| WorkerError::Unavailable("nicht eingeschaltet".into()))?;
    let version = match PROTOCOL_OVERRIDE.load(Ordering::SeqCst) {
        0 => PROTOCOL_VERSION,
        other => other,
    };
    let job = WorkerJob {
        version,
        app: app_version(),
        dir: dir.0.clone(),
        bundle: config.into(),
        task,
    };
    // z. B. Pfad nicht als UTF-8 darstellbar → nur diesen Lauf im App-Prozess
    let line = serde_json::to_string(&job)
        .map_err(|error| WorkerError::Skip(format!("Auftrag nicht übertragbar: {error}")))?;
    if line.len() as u64 >= MAX_JOB_BYTES {
        return Err(WorkerError::Skip(
            "Auftrag zu groß für den Setz-Dienst".into(),
        ));
    }
    let timeout = if config.allow_online {
        JOB_TIMEOUT_ONLINE
    } else {
        JOB_TIMEOUT
    };
    // Eigene EXE: Umgebung vollständig weitergeben (AppImage-Bibliothekspfade, Schriften …);
    // die Allow-List in `build_environment` gilt fremden Add-on-Programmen.
    let env = unicode_env(std::env::vars_os());
    let started = Instant::now();
    let (process, events) = AddonProcess::spawn(SpawnSpec {
        addon_id: "tex-dienst".into(),
        program,
        args: vec![WORKER_FLAG.into()],
        cwd: dir.0.clone(),
        env,
        vars: VisutexVars::default(),
        limits: Limits {
            max_line_bytes: 64 * 1024 * 1024,
            queue_bytes: MAX_JOB_BYTES as usize + 1024,
            forward_stderr: true,
            ..Limits::default()
        },
        log: None,
    })
    .map_err(|error| WorkerError::Unavailable(error.to_string()))?;
    process
        .send(&line)
        .map_err(|error| WorkerError::Unavailable(error.to_string()))?;
    process.close_stdin();
    let mut ready = false;
    let mut last: Option<WorkerLine> = None;
    let mut stderr: VecDeque<String> = VecDeque::new();
    // Die Absturzmeldung selbst („panicked at …“) steht am Anfang eines langen Rückverfolgungs-Blocks und
    // fiele sonst aus den letzten Zeilen heraus.
    let panic_head: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    // Letzte stderr-Zeilen an eine Fehlermeldung hängen (Review N5)
    let with_stderr = |message: String, stderr: &VecDeque<String>| {
        if stderr.is_empty() {
            message
        } else {
            let lines: Vec<&str> = stderr.iter().map(String::as_str).collect();
            let head = match panic_head.borrow().as_slice() {
                [] => String::new(),
                lines => format!("\n{}", lines.join("\n")),
            };
            format!(
                "{message}{head}\nLetzte Meldungen des Setz-Dienstes:\n{}",
                lines.join("\n")
            )
        }
    };
    let result_file = dir.0.join("out").join("result.json");
    let read_result = || -> Option<WorkerLine> {
        let data = std::fs::read(&result_file).ok()?;
        serde_json::from_slice(&data).ok()
    };
    loop {
        if cancel.is_some_and(CancelToken::is_cancelled) {
            process.kill();
            return Err(WorkerError::Cancelled);
        }
        let elapsed = started.elapsed();
        if !ready && elapsed > READY_TIMEOUT {
            process.kill();
            return Err(WorkerError::Unavailable("keine Antwort beim Start".into()));
        }
        if elapsed > timeout {
            process.kill();
            return Err(WorkerError::Failed(format!(
                "Das Setzen dauerte länger als {} s und wurde abgebrochen (Endlosschleife im Dokument oder sehr langsames Nachladen von Paketen?).",
                timeout.as_secs()
            )));
        }
        let event = match events.recv_timeout(Duration::from_millis(20)) {
            Ok(event) => event,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };
        match event {
            ProcessEvent::Line(text) => match serde_json::from_str::<WorkerLine>(&text) {
                Ok(WorkerLine::Ready) => {
                    ready = true;
                    LAST_READY_MS.store(started.elapsed().as_millis() as u64, Ordering::SeqCst);
                }
                Ok(WorkerLine::Progress { text }) => progress(&text),
                // Vor `ready` abgelehnt (Version, Ordner, Auftrag): Dienst passt nicht → Rückfall (H1)
                Ok(WorkerLine::Failed { message }) if !ready => {
                    process.kill();
                    return Err(WorkerError::Unavailable(message));
                }
                Ok(other) => last = Some(other),
                Err(_) => {}
            },
            ProcessEvent::Stderr(line) => {
                let mut head = panic_head.borrow_mut();
                if (head.is_empty() && line.contains("panicked at"))
                    || (!head.is_empty() && head.len() < 3)
                {
                    head.push(line.clone());
                }
                drop(head);
                stderr.push_back(line);
                while stderr.len() > STDERR_LINES {
                    stderr.pop_front();
                }
            }
            ProcessEvent::Overflow => {
                return Err(WorkerError::Failed(with_stderr(
                    "Antwort des Setz-Dienstes zu groß.".into(),
                    &stderr,
                )))
            }
            ProcessEvent::Exit(info) => {
                if !ready {
                    return Err(WorkerError::Unavailable(with_stderr(
                        format!("beendet ohne Antwort (Code {:?})", info.code),
                        &stderr,
                    )));
                }
                let finished = matches!(last, Some(WorkerLine::Finished));
                let result = if finished || last.is_none() {
                    read_result()
                } else {
                    last.take()
                };
                if let Some(line) = result {
                    return Ok(line);
                }
                return Err(WorkerError::Failed(with_stderr(
                    format!(
                        "Die TeX-Engine wurde unerwartet beendet (Code {:?}). Die App läuft weiter; bitte erneut setzen.",
                        info.code
                    ),
                    &stderr,
                )));
            }
            ProcessEvent::Garbage { .. } => {}
        }
    }
    read_result()
        .or(last)
        .ok_or_else(|| WorkerError::Failed("Setz-Dienst ohne Ergebnis beendet.".into()))
}

/// Dokument im Setz-Dienst setzen.
pub fn run_compile(
    job: &EngineJob,
    config: &BundleConfig,
    progress: &mut dyn FnMut(&str),
    cancel: Option<&CancelToken>,
) -> Result<EngineRun, WorkerError> {
    let dir = WorkDir::create().map_err(WorkerError::Unavailable)?;
    let seed = match &job.seed {
        Some(files) => {
            write_aux_dir(&dir.0.join("seed"), files).map_err(WorkerError::Unavailable)?
        }
        None => Vec::new(),
    };
    let task = WorkerTask::Compile {
        job: job.clone(),
        seed,
    };
    match run_task(task, config, &dir, progress, cancel)? {
        WorkerLine::Done {
            run,
            pdf,
            synctex,
            aux,
        } => {
            let mut run = *run;
            let out = dir.0.join("out");
            if pdf {
                run.pdf = Some(
                    std::fs::read(out.join(format!("{MAIN_NAME}.pdf"))).map_err(|error| {
                        WorkerError::Failed(format!("PDF nicht lesbar: {error}"))
                    })?,
                );
            }
            if synctex {
                run.synctex =
                    std::fs::read_to_string(out.join(format!("{MAIN_NAME}.synctex"))).ok();
            }
            run.fresh_aux = read_aux_dir(&out.join("aux"), &aux).map_err(WorkerError::Failed)?;
            Ok(run)
        }
        WorkerLine::Failed { message } => Err(WorkerError::Failed(message)),
        other => Err(WorkerError::Failed(format!(
            "unerwartete Antwort des Setz-Dienstes: {other:?}"
        ))),
    }
}

/// Präambel-Format im Setz-Dienst bauen (R3-3).
pub fn run_build(
    key: &str,
    fixed: &str,
    config: &BundleConfig,
    project_root: Option<&Path>,
    search_paths: &[PathBuf],
) -> Result<f32, WorkerError> {
    let dir = WorkDir::create().map_err(WorkerError::Unavailable)?;
    let task = WorkerTask::BuildFormat {
        key: key.to_string(),
        fixed: fixed.to_string(),
        project_root: project_root.map(Path::to_path_buf),
        search_paths: search_paths.to_vec(),
    };
    match run_task(task, config, &dir, &mut |_| {}, None)? {
        WorkerLine::Built { secs } => Ok(secs),
        WorkerLine::Failed { message } => Err(WorkerError::Failed(message)),
        other => Err(WorkerError::Failed(format!(
            "unerwartete Antwort des Setz-Dienstes: {other:?}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_and_lines_round_trip_as_single_json_lines() {
        let job = WorkerJob {
            version: PROTOCOL_VERSION,
            app: app_version(),
            dir: temp_root().join("1-1"),
            bundle: BundleSpec {
                embedded_zip: Some(PathBuf::from("bundle.zip")),
                allow_online: false,
                cache_dir: PathBuf::from("cache"),
                online_cache: None,
            },
            task: WorkerTask::Compile {
                job: EngineJob {
                    latex: "\\documentclass{article}\n\\begin{document}\nä\n\\end{document}\n"
                        .into(),
                    project_root: None,
                    search_paths: vec![PathBuf::from("a")],
                    format: None,
                    reduce_map: true,
                    seed: None,
                },
                seed: vec!["dokument.aux".into()],
            },
        };
        let line = serde_json::to_string(&job).unwrap();
        assert!(!line.contains('\n'));
        let back: WorkerJob = serde_json::from_str(&line).unwrap();
        assert_eq!(back.bundle, job.bundle);
        match back.task {
            WorkerTask::Compile { job, seed } => {
                assert!(job.latex.contains('ä'));
                assert!(job.reduce_map);
                assert_eq!(seed, vec!["dokument.aux".to_string()]);
            }
            other => panic!("{other:?}"),
        }
        let done = WorkerLine::Done {
            run: Box::new(EngineRun {
                log: "This is XeTeX\nZeile 2".into(),
                tex_passes: 1,
                ..EngineRun::default()
            }),
            pdf: true,
            synctex: false,
            aux: vec!["dokument.aux".into()],
        };
        let text = serde_json::to_string(&done).unwrap();
        assert!(!text.contains('\n') && text.starts_with('{'));
        match serde_json::from_str::<WorkerLine>(&text).unwrap() {
            WorkerLine::Done { run, pdf, .. } => {
                assert!(pdf);
                assert_eq!(run.tex_passes, 1);
                assert!(run.log.contains("XeTeX"));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            serde_json::from_str::<WorkerLine>("{\"t\":\"ready\"}").unwrap(),
            WorkerLine::Ready
        ));
    }

    #[test]
    fn work_dirs_live_below_the_temp_root_and_are_removed() {
        let dir = WorkDir::create().unwrap();
        let path = dir.0.clone();
        assert!(is_inside(&path, &temp_root()));
        // Ordner außerhalb oder tiefer liegend werden abgelehnt
        assert!(!is_inside(&std::env::temp_dir(), &temp_root()));
        std::fs::create_dir_all(path.join("tiefer")).unwrap();
        assert!(!is_inside(&path.join("tiefer"), &temp_root()));
        assert!(!is_inside(&path.join("fehlt"), &temp_root()));
        drop(dir);
        assert!(!path.exists());
    }

    #[test]
    fn aux_files_round_trip_and_reject_paths() {
        let dir = WorkDir::create().unwrap();
        let mut files = AuxFiles::new();
        files.insert("dokument.aux".into(), Arc::new(b"\\relax".to_vec()));
        files.insert("dokument.toc".into(), Arc::new(Vec::new()));
        files.insert("../boese.aux".into(), Arc::new(b"x".to_vec()));
        let names = write_aux_dir(&dir.0.join("seed"), &files).unwrap();
        assert_eq!(names, vec!["dokument.aux", "dokument.toc"]);
        let back = read_aux_dir(&dir.0.join("seed"), &names).unwrap();
        assert_eq!(back["dokument.aux"].as_slice(), b"\\relax");
        assert!(read_aux_dir(&dir.0.join("seed"), &["../boese.aux".into()]).is_err());
        assert!(!dir.0.join("boese.aux").exists());
    }

    #[test]
    fn live_runs_cancel_their_predecessor_per_window() {
        let first = begin_live("test-fenster-a", 1);
        let other = begin_live("test-fenster-b", 1);
        let second = begin_live("test-fenster-a", 2);
        assert!(first.is_cancelled());
        assert!(!second.is_cancelled());
        assert!(!other.is_cancelled());
        end_live("test-fenster-a", &first); // veraltete Marke trägt nichts aus
        cancel_live("test-fenster-a");
        assert!(second.is_cancelled());
        end_live("test-fenster-b", &other);
        cancel_live("test-fenster-b");
        assert!(!other.is_cancelled());
    }

    #[test]
    fn late_older_live_run_does_not_cancel_newer_one() {
        // Review M3: Lauf 5 kommt in Rust an, danach erst der ältere Lauf 4
        let newer = begin_live("test-fenster-c", 5);
        let older = begin_live("test-fenster-c", 4);
        assert!(older.is_cancelled(), "zu später älterer Lauf endet sofort");
        assert!(!newer.is_cancelled(), "neuerer Lauf läuft weiter");
        let newest = begin_live("test-fenster-c", 6);
        assert!(newer.is_cancelled());
        end_live("test-fenster-c", &newest);
        assert!(!newest.is_cancelled());
    }

    #[test]
    fn job_with_wrong_version_or_app_is_rejected_by_check() {
        // Prüfung im Dienst: Version und App-Version müssen passen (Rückfall vor `ready`, H1)
        let job = |version: u32, app: &str| WorkerJob {
            version,
            app: app.into(),
            dir: temp_root().join("x"),
            bundle: BundleSpec {
                embedded_zip: None,
                allow_online: false,
                cache_dir: PathBuf::new(),
                online_cache: None,
            },
            task: WorkerTask::BuildFormat {
                key: String::new(),
                fixed: String::new(),
                project_root: None,
                search_paths: Vec::new(),
            },
        };
        let accepts = job_matches;
        assert!(accepts(&job(PROTOCOL_VERSION, &app_version())));
        assert!(!accepts(&job(PROTOCOL_VERSION + 1, &app_version())));
        assert!(!accepts(&job(PROTOCOL_VERSION, "0.0.1+p2")));
        // ältere Aufträge ohne `app` werden gelesen, aber abgelehnt
        let text = serde_json::to_string(&job(PROTOCOL_VERSION, "")).unwrap();
        let back: WorkerJob = serde_json::from_str(&text.replace(",\"app\":\"\"", "")).unwrap();
        assert!(!accepts(&back));
    }

    #[test]
    fn normalized_paths_compare_without_canonicalize() {
        let root = PathBuf::from("a").join("b");
        assert_eq!(normalize(&root.join(".").join("c")), root.join("c"));
        assert_eq!(
            normalize(&root.join("c").join("..").join("d")),
            root.join("d")
        );
    }

    #[test]
    fn non_unicode_environment_is_skipped() {
        let mut vars: Vec<(OsString, OsString)> = vec![
            ("PATH".into(), "x".into()),
            ("VISUTEX_GEHEIM".into(), "y".into()),
        ];
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            vars.push(("KAPUTT".into(), OsString::from_wide(&[0xD800])));
            vars.push((OsString::from_wide(&[0xDC00]), "z".into()));
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            vars.push(("KAPUTT".into(), OsString::from_vec(vec![0xff, 0xfe])));
            vars.push((OsString::from_vec(vec![0xff]), "z".into()));
        }
        let env = unicode_env(vars.into_iter());
        assert_eq!(env.len(), 1, "{env:?}");
        assert_eq!(env["PATH"], "x");
    }

    #[test]
    fn private_dirs_are_created_for_the_user_only() {
        let name = format!("visutex-privat-test-{}", std::process::id());
        let dir = private_dir(&name).unwrap();
        assert!(dir.is_dir());
        assert_eq!(dir, private_path(&name));
        // erneuter Aufruf: derselbe, geprüfte Ordner
        assert_eq!(private_dir(&name).unwrap(), dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
            // Symlink an Stelle des Ordners wird abgelehnt
            let link = private_path(&format!("{name}-link"));
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(&dir, &link).unwrap();
            assert!(ensure_private(&link).is_err());
            let _ = std::fs::remove_file(&link);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_program_is_unavailable() {
        // Ohne `enable` (Bibliothekstests) ist der Dienst aus
        if !enabled() {
            let job = EngineJob {
                latex: String::new(),
                project_root: None,
                search_paths: Vec::new(),
                format: None,
                reduce_map: false,
                seed: None,
            };
            let config = BundleConfig {
                embedded_zip: None,
                allow_online: false,
                cache_dir: std::env::temp_dir(),
                online_cache: None,
            };
            assert!(matches!(
                run_compile(&job, &config, &mut |_| {}, None),
                Err(WorkerError::Unavailable(_))
            ));
        }
    }
}
