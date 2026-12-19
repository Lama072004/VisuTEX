//! Fremde PDFs (kommentiertes PDF für „PDF-Notizen übernehmen“, R2.3) im **Kindprozess** lesen
//! (Review M6, Muster [`crate::tex_worker`]).
//!
//! Das Release-Profil beendet bei einer Panik den ganzen Prozess (`panic = "abort"`), `catch_unwind`
//! greift dort nicht. Ein Fehler im PDF-Parser bei einer präparierten Datei würde sonst die App mit
//! ungesicherten Änderungen beenden. Deshalb liest dieselbe EXE mit dem Unterbefehl
//! [`PDF_WORKER_FLAG`] (Verzweigung in `main.rs` vor Tauri) die Datei: ein Absturz, eine
//! Endlosschleife oder zu viel Speicher trifft nur den Kindprozess (Zeitlimit [`TIMEOUT`],
//! Speichergrenze [`MAX_WORKER_MEMORY`]; Windows: Job-Objekt, Unix: eigene Prozessgruppe +
//! `RLIMIT_AS` – über [`AddonProcess`]). Arbeitsordner ist ein benutzereigener Temp-Ordner.
//!
//! **Protokoll:** eine JSON-Zeile auf stdin (`{"app": …, "path": …}`), eine JSON-Zeile auf stdout
//! ([`WorkerReply`], mit derselben App-/Protokollversion – eine während des Laufs ersetzte EXE wird
//! erkannt). Der Dienst liest nur die übergebene, gewöhnliche Datei (Größengrenze [`MAX_PDF_BYTES`],
//! keine Geräte/Pipes) und schreibt nichts. Unlesbare oder fremde Antworten, Absturz, Zeitlimit und
//! Überlauf gelten als „PDF nicht lesbar“.
//!
//! **Kein Rückfall im Release** (Review M6 M-2): Startet der Kindprozess nicht, liest das Release das
//! PDF **nicht** im App-Prozess (dort gäbe es weder Speicher- noch Absturzschutz), sondern meldet es.
//! Nur Debug-Builds (Unit-Tests, `tauri dev`) lesen dann im App-Prozess (`catch_unwind` wirkt dort).

use crate::addon_runtime::process::{AddonProcess, Limits, ProcessEvent, SpawnSpec, VisutexVars};
use crate::core::pdf_notes::PdfNotes;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Unterbefehl der EXE.
pub const PDF_WORKER_FLAG: &str = "--pdf-notizen";
/// Version des Protokolls (steht mit der App-Version in Auftrag und Antwort, Review M6 N5).
pub const PROTOCOL_VERSION: u32 = 2;
/// Höchstgröße eines kommentierten PDFs (nicht vertrauenswürdige Eingabe).
pub const MAX_PDF_BYTES: u64 = 300 * 1024 * 1024;
/// Längste Lesezeit im Kindprozess.
pub const TIMEOUT: Duration = Duration::from_secs(60);
/// Speichergrenze des Kindprozesses (Review M6 M-1: Bomben in Objekt-/Querverweisströmen).
pub const MAX_WORKER_MEMORY: u64 = 2 * 1024 * 1024 * 1024;
/// Größte Antwortzeile. Notiztext ist auf `pdf_notes::MAX_TOTAL_TEXT_BYTES` (8 MiB, als JSON höchstens
/// doppelt so lang), Fingerabdrücke auf `pdf::FOREIGN_MAX_FINGERPRINT_PAGES` Seiten begrenzt.
const MAX_REPLY_BYTES: usize = 32 * 1024 * 1024;
/// Größte Auftragszeile.
const MAX_JOB_BYTES: u64 = 64 * 1024;
/// So viele letzte stderr-Zeilen des Kindprozesses werden ausgewertet.
const STDERR_LINES: usize = 8;

const BROKEN: &str = "Das PDF konnte nicht ausgewertet werden (beschädigt oder nicht unterstützt).";
const TOO_LARGE: &str = "Das PDF ist größer als 300 MB und wird nicht gelesen.";
const NOT_A_FILE: &str =
    "Das ist keine gewöhnliche Datei (z. B. ein Gerät oder eine Pipe) und wird nicht gelesen.";
const OUT_OF_MEMORY: &str =
    "Das PDF braucht beim Lesen zu viel Speicher (über 2 GB) und wurde übersprungen.";

/// Rückfall in den App-Prozess, wenn der Kindprozess nicht startet: nur Debug-Builds (M-2).
const IN_PROCESS_FALLBACK: bool = cfg!(debug_assertions);

/// App- und Protokollversion in Auftrag und Antwort.
fn app_version() -> String {
    format!("{}+pdf{PROTOCOL_VERSION}", env!("CARGO_PKG_VERSION"))
}

/// Gelesene PDF-Notizen mit Seiten-Fingerabdrücken des kommentierten PDFs.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PdfNotesFile {
    #[serde(flatten)]
    pub notes: PdfNotes,
    pub fingerprints: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct WorkerJob {
    /// App-/Protokollversion des Auftraggebers ([`app_version`])
    #[serde(default)]
    app: String,
    path: String,
    /// Nur Debug-Builds: Fehlverhalten für die Integrationstests (`tests/pdf_worker.rs`).
    #[cfg(debug_assertions)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    probe: Option<String>,
}

/// Antwort des Kindprozesses.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "result")]
enum WorkerReply {
    Ok { app: String, file: PdfNotesFile },
    Error { message: String },
}

/// Prüft den Pfad vor dem Lesen: gewöhnliche Datei (keine Geräte wie `/dev/zero`, keine Pipes),
/// höchstens [`MAX_PDF_BYTES`] groß.
fn check_file(path: &Path) -> Result<u64, String> {
    let meta = std::fs::metadata(path).map_err(|error| format!("PDF nicht lesbar: {error}"))?;
    if !meta.is_file() {
        return Err(NOT_A_FILE.into());
    }
    if meta.len() > MAX_PDF_BYTES {
        return Err(TOO_LARGE.into());
    }
    Ok(meta.len())
}

/// Liest die Datei höchstens bis [`MAX_PDF_BYTES`] (+1, um Wachsen während des Lesens zu erkennen).
fn read_limited(path: &Path) -> Result<Vec<u8>, String> {
    let size = check_file(path)?;
    let file = std::fs::File::open(path).map_err(|error| format!("PDF nicht lesbar: {error}"))?;
    // Zwischen Prüfung und Öffnen ausgetauscht (z. B. gegen ein Gerät)?
    if !file.metadata().is_ok_and(|meta| meta.is_file()) {
        return Err(NOT_A_FILE.into());
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(MAX_PDF_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("PDF nicht lesbar: {error}"))?;
    if bytes.len() as u64 > MAX_PDF_BYTES {
        return Err(TOO_LARGE.into());
    }
    Ok(bytes)
}

/// Liest Notizen und Fingerabdrücke im **aktuellen** Prozess (Grenzen wie im Kindprozess). Das PDF
/// wird einmal geladen und für beides benutzt (Review M6 N4).
pub fn read_here(path: &str) -> Result<PdfNotesFile, String> {
    let bytes = read_limited(Path::new(path))?;
    let stored = crate::pdf::load_foreign(bytes)?;
    let notes = crate::core::pdf_notes::notes_of(stored.document());
    let fingerprints = crate::pdf::foreign_page_fingerprints(&stored);
    Ok(PdfNotesFile {
        notes,
        fingerprints,
    })
}

/// Im App-Prozess lesen; eine Panik (nur Debug-Builds abfangbar) wird zur Fehlermeldung.
fn read_guarded(path: &str) -> Result<PdfNotesFile, String> {
    let path = path.to_string();
    std::panic::catch_unwind(move || read_here(&path)).map_err(|_| BROKEN.to_string())?
}

/// Windows: kein Fehlerdialog („… funktioniert nicht mehr“), wenn der Kindprozess abbricht (Review
/// M6 N8) – die App meldet den Fehler selbst.
fn quiet_crash_dialogs() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn SetErrorMode(mode: u32) -> u32;
        }
        const SEM_FAILCRITICALERRORS: u32 = 0x0001;
        const SEM_NOGPFAULTERRORBOX: u32 = 0x0002;
        const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;
        // SAFETY: SetErrorMode ändert nur den Fehlermodus dieses Prozesses, keine Zeiger.
        unsafe {
            SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
        }
    }
}

fn write_reply(reply: &WorkerReply) -> i32 {
    let Ok(text) = serde_json::to_string(reply) else {
        return 1;
    };
    let mut stdout = std::io::stdout().lock();
    if writeln!(stdout, "{text}")
        .and_then(|_| stdout.flush())
        .is_err()
    {
        return 1;
    }
    0
}

/// Nur Debug-Builds: Fehlverhalten des Kindprozesses für die Integrationstests. `Some(code)` = Prozess
/// mit diesem Code beenden, `None` = normal weiterlesen.
#[cfg(debug_assertions)]
fn run_probe(probe: &str) -> Option<i32> {
    let mut stdout = std::io::stdout().lock();
    match probe {
        // Absturz (wie eine Panik im Release mit `panic = "abort"`)
        "abbruch" => std::process::abort(),
        // Endlosschleife
        "haengen" => loop {
            std::thread::sleep(Duration::from_secs(1));
        },
        // Antwortzeile über der Grenze
        "flut" => {
            let mut line = String::with_capacity(MAX_REPLY_BYTES + 16);
            line.push_str("{\"result\":\"");
            line.push_str(&"a".repeat(MAX_REPLY_BYTES + 1));
            line.push_str("\"}");
            let _ = writeln!(stdout, "{line}");
            let _ = stdout.flush();
            Some(0)
        }
        // Fremde Ausgabe: JSON-artig, aber keine Antwort – bzw. reiner Text
        "fremd" => {
            let _ = writeln!(stdout, "{{\"fremd\":true}}");
            let _ = stdout.flush();
            Some(0)
        }
        "text" => {
            let _ = writeln!(stdout, "Hallo, ich bin ein anderes Programm.");
            let _ = stdout.flush();
            Some(0)
        }
        // Antwort einer anderen Version (EXE während des Laufs ersetzt)
        "version" => {
            drop(stdout);
            let file = PdfNotesFile {
                notes: PdfNotes {
                    notes: Vec::new(),
                    page_count: 0,
                    truncated: false,
                },
                fingerprints: Vec::new(),
            };
            Some(write_reply(&WorkerReply::Ok {
                app: "0.0.0+pdf0".into(),
                file,
            }))
        }
        // Mehr Speicher anfordern als erlaubt (die Grenze lässt das scheitern → Abbruch)
        "speicher" => {
            drop(stdout);
            let size = (MAX_WORKER_MEMORY * 3) as usize;
            let block = vec![0u8; size];
            std::hint::black_box(&block);
            None
        }
        _ => None,
    }
}

/// Einstieg des Kindprozesses (aus `main.rs`): Auftrag lesen, Ergebnis als eine Zeile schreiben.
pub fn worker_main() -> i32 {
    quiet_crash_dialogs();
    let mut line = String::new();
    let read = std::io::stdin()
        .lock()
        .take(MAX_JOB_BYTES)
        .read_line(&mut line);
    let reply = match read {
        Ok(_) => match serde_json::from_str::<WorkerJob>(line.trim()) {
            Ok(job) if job.app != app_version() => WorkerReply::Error {
                message: format!(
                    "Der Prüfdienst für PDFs gehört zu einer anderen VisuTeX-Version ({} statt {}). Bitte VisuTeX neu starten.",
                    app_version(),
                    job.app
                ),
            },
            Ok(job) => {
                #[cfg(debug_assertions)]
                if let Some(code) = job.probe.as_deref().and_then(run_probe) {
                    return code;
                }
                match read_guarded(&job.path) {
                    Ok(file) => WorkerReply::Ok {
                        app: app_version(),
                        file,
                    },
                    Err(message) => WorkerReply::Error { message },
                }
            }
            Err(error) => WorkerReply::Error {
                message: format!("Ungültiger Auftrag: {error}"),
            },
        },
        Err(error) => WorkerReply::Error {
            message: format!("Auftrag nicht lesbar: {error}"),
        },
    };
    write_reply(&reply)
}

/// Kindprozess nicht verfügbar (Start scheitert) bzw. Lesen gescheitert.
enum WorkerError {
    Unavailable(String),
    Failed(String),
}

/// EXE für den Kindprozess: die eingeschaltete EXE (App: eigene EXE). Linux: ist das die laufende
/// EXE, über `/proc/self/exe` – so startet genau dieses Programm, auch wenn die Datei während des
/// Laufs (Update) ersetzt wurde (Review M6 M-2).
fn worker_program() -> Option<PathBuf> {
    let program = crate::tex_worker::program()?;
    #[cfg(target_os = "linux")]
    {
        let own = Path::new("/proc/self/exe");
        if own.exists()
            && std::env::current_exe()
                .ok()
                .is_some_and(|current| is_same_exe(&current, &program))
        {
            return Some(own.to_path_buf());
        }
    }
    Some(program)
}

/// Ist `current` (aus `current_exe`) die EXE `program`? Linux hängt nach dem Ersetzen der Datei (Update)
/// „ (deleted)“ an den Pfad der laufenden EXE – der Vergleich ignoriert das (Review-Nachprüfung N-3).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_same_exe(current: &Path, program: &Path) -> bool {
    if current == program {
        return true;
    }
    current
        .to_str()
        .and_then(|text| text.strip_suffix(" (deleted)"))
        .is_some_and(|text| Path::new(text) == program)
}

/// Meldung nach einem unerwarteten Ende des Kindprozesses (stderr verrät Speichermangel).
fn crash_message(stderr: &VecDeque<String>) -> String {
    if stderr
        .iter()
        .any(|line| line.contains("memory allocation of"))
    {
        OUT_OF_MEMORY.into()
    } else {
        BROKEN.into()
    }
}

fn read_in_worker(
    program: PathBuf,
    path: &str,
    timeout: Duration,
    #[cfg_attr(not(debug_assertions), allow(unused_variables))] probe: Option<&str>,
) -> Result<PdfNotesFile, WorkerError> {
    let job = WorkerJob {
        app: app_version(),
        path: path.to_string(),
        #[cfg(debug_assertions)]
        probe: probe.map(str::to_string),
    };
    let line =
        serde_json::to_string(&job).map_err(|error| WorkerError::Unavailable(error.to_string()))?;
    let (process, events) = AddonProcess::spawn(SpawnSpec {
        addon_id: "pdf-notizen".into(),
        program,
        args: vec![PDF_WORKER_FLAG.into()],
        // Benutzereigener Arbeitsordner statt des gemeinsamen Temp-Ordners (Review M6 N3)
        cwd: crate::tex_worker::private_dir_or_unique("visutex-pdf"),
        env: crate::tex_worker::unicode_env(std::env::vars_os()),
        vars: VisutexVars::default(),
        limits: Limits {
            max_line_bytes: MAX_REPLY_BYTES,
            forward_stderr: true,
            max_memory_bytes: Some(MAX_WORKER_MEMORY),
            ..Limits::default()
        },
        log: None,
    })
    .map_err(|error| WorkerError::Unavailable(error.to_string()))?;
    process
        .send(&line)
        .map_err(|error| WorkerError::Unavailable(error.to_string()))?;
    process.close_stdin();
    let deadline = Instant::now() + timeout;
    let mut stderr: VecDeque<String> = VecDeque::new();
    // Ohne Abfrageschleife: bis zur nächsten Meldung bzw. bis zum Zeitlimit warten (Review M6 N6).
    // Verwerfen von `process` beendet den Prozessbaum in jedem Fall.
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            process.kill();
            return Err(WorkerError::Failed(format!(
                "Das PDF konnte nicht innerhalb von {} s gelesen werden und wurde übersprungen.",
                timeout.as_secs()
            )));
        }
        let event = match events.recv_timeout(remaining) {
            Ok(event) => event,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Err(WorkerError::Failed(BROKEN.into()))
            }
        };
        match event {
            ProcessEvent::Line(text) => {
                return match serde_json::from_str::<WorkerReply>(&text) {
                    Ok(WorkerReply::Ok { app, file }) if app == app_version() => Ok(file),
                    Ok(WorkerReply::Ok { .. }) => Err(WorkerError::Failed(
                        "Der Prüfdienst für PDFs gehört zu einer anderen VisuTeX-Version. Bitte VisuTeX neu starten.".into(),
                    )),
                    Ok(WorkerReply::Error { message }) => Err(WorkerError::Failed(message)),
                    // Unlesbare oder fremde Antwort: nicht im App-Prozess nachlesen (Review M6 M-2)
                    Err(_) => Err(WorkerError::Failed(BROKEN.into())),
                };
            }
            ProcessEvent::Overflow => {
                process.kill();
                return Err(WorkerError::Failed(
                    "Das PDF enthält zu viele oder zu lange Notizen.".into(),
                ));
            }
            ProcessEvent::Stderr(line) => {
                stderr.push_back(line);
                while stderr.len() > STDERR_LINES {
                    stderr.pop_front();
                }
            }
            // Abgestürzt (Panik = Abbruch im Release, Speichergrenze) oder ohne Antwort beendet
            ProcessEvent::Exit(_) => return Err(WorkerError::Failed(crash_message(&stderr))),
            ProcessEvent::Garbage { .. } => {}
        }
    }
}

/// Kindprozess startet nicht: Debug-Builds lesen im App-Prozess, das Release meldet es (M-2).
fn without_worker(path: &str, reason: &str) -> Result<PdfNotesFile, String> {
    if IN_PROCESS_FALLBACK {
        eprintln!("VisuTeX: PDF-Notizen im App-Prozess gelesen ({reason})");
        return read_guarded(path);
    }
    Err(format!(
        "Der Prüfdienst für PDFs ließ sich nicht starten ({reason}). Aus Sicherheitsgründen liest VisuTeX fremde PDFs nicht im Programm selbst – bitte VisuTeX neu starten (oder neu installieren)."
    ))
}

/// Liest ein vom Nutzer gewähltes PDF im Kindprozess (siehe Dateikopf).
pub fn read(path: &str) -> Result<PdfNotesFile, String> {
    // Größe/Dateiart vorab prüfen: klare Meldung ohne Kindprozess
    check_file(Path::new(path))?;
    match worker_program() {
        Some(program) => match read_in_worker(program, path, TIMEOUT, None) {
            Ok(file) => Ok(file),
            Err(WorkerError::Failed(message)) => Err(message),
            Err(WorkerError::Unavailable(reason)) => without_worker(path, &reason),
        },
        None => without_worker(path, "nicht eingeschaltet"),
    }
}

/// Nur Debug-Builds (Integrationstest `tests/pdf_worker.rs`): liest im Kindprozess `program` mit
/// Testverhalten `probe` und eigenem Zeitlimit, ohne Rückfall in den App-Prozess.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn read_in_worker_for_tests(
    program: PathBuf,
    path: &str,
    probe: Option<&str>,
    timeout: Duration,
) -> Result<PdfNotesFile, String> {
    match read_in_worker(program, path, timeout, probe) {
        Ok(file) => Ok(file),
        Err(WorkerError::Failed(message)) => Err(message),
        Err(WorkerError::Unavailable(reason)) => Err(format!("nicht verfügbar: {reason}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review-Nachprüfung N-3: Nach einem Update meldet Linux die laufende EXE als „… (deleted)“.
    #[test]
    fn same_exe_ignores_deleted_suffix() {
        let program = Path::new("/opt/visutex/visutex");
        assert!(is_same_exe(Path::new("/opt/visutex/visutex"), program));
        assert!(is_same_exe(
            Path::new("/opt/visutex/visutex (deleted)"),
            program
        ));
        assert!(!is_same_exe(Path::new("/opt/andere/visutex"), program));
        assert!(!is_same_exe(
            Path::new("/opt/andere/visutex (deleted)"),
            program
        ));
    }

    #[test]
    fn reads_notes_without_worker_and_round_trips_reply() {
        let objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Annots [4 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Text /Rect [1 1 2 2] /Contents (Hallo) >>".to_string(),
        ];
        let dir = std::env::temp_dir().join(format!("visutex-pdf-worker-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("Ordner");
        let path = dir.join("notizen.pdf");
        std::fs::write(&path, crate::core::pdf_notes::tests::pdf_with(&objects))
            .expect("schreiben");
        let path = path.to_string_lossy().to_string();
        // In Unit-Tests ist kein Kindprozess eingeschaltet → Lesen im aktuellen Prozess (nur Debug)
        let file = read(&path).expect("lesbar");
        assert_eq!(file.notes.notes.len(), 1);
        assert_eq!(file.notes.notes[0].contents, "Hallo");
        assert_eq!(file.fingerprints.len(), 1);
        // Antwortzeile des Kindprozesses übersteht Serialisieren/Lesen unverändert
        let line = serde_json::to_string(&WorkerReply::Ok {
            app: app_version(),
            file: file.clone(),
        })
        .expect("json");
        match serde_json::from_str::<WorkerReply>(&line).expect("json") {
            WorkerReply::Ok { file: back, app } => {
                assert_eq!(back, file);
                assert_eq!(app, app_version());
            }
            WorkerReply::Error { .. } => panic!("Fehler statt Ergebnis"),
        }
        assert!(read(&dir.join("fehlt.pdf").to_string_lossy()).is_err());
        // Ordner statt Datei: keine gewöhnliche Datei (M-1)
        assert_eq!(read(&dir.to_string_lossy()).unwrap_err(), NOT_A_FILE);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review M6 M-1: Geräte (`/dev/zero`) werden nicht gelesen.
    #[cfg(unix)]
    #[test]
    fn devices_are_not_read() {
        assert_eq!(read_here("/dev/zero").unwrap_err(), NOT_A_FILE);
        assert_eq!(read("/dev/zero").unwrap_err(), NOT_A_FILE);
    }

    #[test]
    fn crash_message_recognises_out_of_memory() {
        let mut lines = VecDeque::new();
        assert_eq!(crash_message(&lines), BROKEN);
        lines.push_back("memory allocation of 6442450944 bytes failed".to_string());
        assert_eq!(crash_message(&lines), OUT_OF_MEMORY);
    }
}
