//! Beim Start übergebene Dateien – Doppelklick im Explorer bzw. Dateimanager oder „Öffnen mit“ –
//! und die Entscheidung, ob diese Instanz die einzige sein soll (Single-Instance, F41).
//! Add-on-Dateien (`.vtxaddon`) bietet die Oberfläche zur Installation an, Dokumente und
//! Präsentationen öffnet sie.
//!
//! Übergebene Dateien liegen **je Fenster** bereit (`remember_for`/`take_for`): das erste Fenster
//! heißt `main`, weitere Fenster `dok-<n>` (siehe `fenster.rs`). Ein Fenster holt sie genau einmal ab.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Dateiendungen, die VisuTeX beim Start annimmt.
const EXTENSIONS: &[&str] = &["vtxaddon", "visutex", "vtxslides", "tex"];

/// Schalter beim Neustart nach Einrichtung/Update. `--neustart=<pid>`: die alte Instanz (Prozess
/// `<pid>`) beendet sich gerade – erst nach ihrem Ende Single-Instance übernehmen. Ohne `=<pid>`
/// (Update-Skript nach dem Beenden der alten Instanz): sofort.
pub const RESTART_FLAG: &str = "--neustart";

/// Umgebungsvariable, mit der Debug-Builds Single-Instance einschalten (sonst würde
/// `npm run tauri dev` an eine installierte VisuTeX übergeben).
pub const SINGLE_INSTANCE_ENV: &str = "VISUTEX_EINZELINSTANZ";

/// Wie lange ein Neustart höchstens auf das Ende der alten Instanz wartet.
const RESTART_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// Neues Dokument in einem neuen Fenster (Datei › Neu aus einem belegten Fenster) bzw.
/// Übernahme einer Wiederherstellung (`recovery` = Schlüssel im Speicher der Oberfläche).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NewDocument {
    pub template: Option<String>,
    pub addon: Option<String>,
    pub recovery: Option<String>,
}

/// Was ein Fenster beim Start (bzw. auf das Ereignis `open-files`) erledigen soll.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowStart {
    pub files: Vec<PathBuf>,
    pub new_document: Option<NewDocument>,
}

static PENDING: Mutex<Option<HashMap<String, WindowStart>>> = Mutex::new(None);

fn with_pending<T>(work: impl FnOnce(&mut HashMap<String, WindowStart>) -> T) -> T {
    let mut guard = PENDING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    work(guard.get_or_insert_with(HashMap::new))
}

/// Vorhandene Dateien mit bekannter Endung aus der Befehlszeile (ohne Programmpfad und Schalter
/// wie `--uninstall`), als absolute Pfade – relative Pfade gelten relativ zum eigenen Arbeitsordner.
pub fn file_arguments(args: impl IntoIterator<Item = OsString>) -> Vec<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_default();
    file_arguments_in(args, &cwd)
}

/// Wie `file_arguments`, relative Pfade aber relativ zu `cwd` (Arbeitsordner einer zweiten
/// Instanz, die ihre Argumente weiterreicht). Die Argumente stammen aus einem anderen Prozess:
/// Schalter werden verworfen (nie ausgeführt), nur vorhandene Dateien mit bekannter Endung.
pub fn file_arguments_in(args: impl IntoIterator<Item = OsString>, cwd: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    for path in args.into_iter().skip(1).map(PathBuf::from) {
        if path.as_os_str().is_empty() || path.to_string_lossy().starts_with('-') {
            continue;
        }
        let known = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()));
        if !known {
            continue;
        }
        let joined = if path.is_absolute() {
            path
        } else {
            cwd.join(path)
        };
        if !joined.is_absolute() || !joined.is_file() {
            continue;
        }
        let absolute = std::path::absolute(&joined).unwrap_or(joined);
        if !files.contains(&absolute) {
            files.push(absolute);
        }
    }
    files
}

/// Beim Programmstart aufrufen: Dateien für das erste Fenster (`main`) merken.
pub fn remember(args: impl IntoIterator<Item = OsString>) {
    remember_for("main", file_arguments(args));
}

/// Dateien für ein Fenster bereitlegen (an bereits wartende angehängt).
pub fn remember_for(label: &str, files: Vec<PathBuf>) {
    with_pending(|pending| {
        let entry = pending.entry(label.to_string()).or_default();
        for file in files {
            if !entry.files.contains(&file) {
                entry.files.push(file);
            }
        }
    });
}

/// Neues Dokument für ein (neues) Fenster bereitlegen.
pub fn remember_new_document(label: &str, request: NewDocument) {
    with_pending(|pending| {
        pending.entry(label.to_string()).or_default().new_document = Some(request);
    });
}

/// Bereitliegende Dateien eines Fensters – nur einmal (ein Neuladen öffnet sie nicht erneut).
pub fn take_for(label: &str) -> WindowStart {
    with_pending(|pending| pending.remove(label).unwrap_or_default())
}

/// Liegt für das Fenster etwas bereit?
pub fn has_pending(label: &str) -> bool {
    with_pending(|pending| {
        pending
            .get(label)
            .is_some_and(|start| !start.files.is_empty() || start.new_document.is_some())
    })
}

/// Bereitliegendes eines geschlossenen Fensters verwerfen.
pub fn forget(label: &str) {
    with_pending(|pending| {
        pending.remove(label);
    });
}

/// Übergebene Dateien des ersten Fensters (wie früher `take`).
pub fn take() -> Vec<PathBuf> {
    take_for("main").files
}

/// Wie diese Instanz mit Single-Instance umgeht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SingleInstance {
    /// Nicht registrieren (Deinstallation, Debug ohne Umgebungsvariable, kaputtes D-Bus).
    Off,
    /// Registrieren – eine bereits laufende Instanz übernimmt dann die Dateien.
    On,
    /// Neustart nach Einrichtung/Update: erst warten, bis die alte Instanz (`pid`) beendet ist,
    /// dann registrieren; endet sie nicht rechtzeitig, ohne Single-Instance weiterlaufen.
    AfterExitOf(u32),
}

/// Reine Entscheidung (getestet): `debug` = Debug-Build, `env_enabled` = `VISUTEX_EINZELINSTANZ=1`.
pub fn single_instance_mode(args: &[String], debug: bool, env_enabled: bool) -> SingleInstance {
    // Deinstallation: läuft immer als eigene Instanz (sonst übernähme die laufende App den Aufruf)
    if args.iter().skip(1).any(|arg| arg == "--uninstall") {
        return SingleInstance::Off;
    }
    if debug && !env_enabled {
        return SingleInstance::Off;
    }
    let restart = args.iter().skip(1).find_map(|arg| {
        if arg == RESTART_FLAG {
            Some(None)
        } else {
            arg.strip_prefix(RESTART_FLAG)
                .and_then(|rest| rest.strip_prefix('='))
                // ungültige Nummer → 0 (unten: ohne Single-Instance)
                .map(|pid| Some(pid.trim().parse::<u32>().unwrap_or(0)))
        }
    });
    match restart {
        Some(Some(pid)) if pid != 0 => SingleInstance::AfterExitOf(pid),
        // `--neustart=` ohne gültige Nummer: sicherheitshalber ohne Single-Instance
        Some(Some(_)) => SingleInstance::Off,
        Some(None) | None => SingleInstance::On,
    }
}

/// Entscheidung für diesen Prozess (Befehlszeile, Build-Art, Umgebung).
pub fn single_instance_for_this_process() -> SingleInstance {
    // Das Plugin liest in der zweiten Instanz `std::env::args()` – das bricht bei Argumenten ab,
    // die kein gültiges UTF-8 sind (Linux-Dateinamen). Dann lieber ohne Single-Instance.
    if !all_arguments_utf8(std::env::args_os()) {
        return SingleInstance::Off;
    }
    let args: Vec<String> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let env_enabled = std::env::var(SINGLE_INSTANCE_ENV).is_ok_and(|value| value.trim() == "1");
    let mode = single_instance_mode(&args, cfg!(debug_assertions), env_enabled);
    if mode != SingleInstance::Off && !session_bus_usable() {
        return SingleInstance::Off;
    }
    mode
}

/// Sind alle Befehlszeilenargumente gültiges UTF-8?
pub fn all_arguments_utf8(args: impl IntoIterator<Item = OsString>) -> bool {
    args.into_iter().all(|arg| arg.to_str().is_some())
}

/// Linux: Das Plugin bricht bei einer unlesbaren `DBUS_SESSION_BUS_ADDRESS` ab (unwrap im
/// Plugin; Release mit `panic = "abort"`). Geprüft wird genau wie dort (`zbus::Address`, gleiche
/// Version): ist die Variable gesetzt (UTF-8), muss sie sich lesen lassen. Fehlt sie, versucht das
/// Plugin den Standard-Socket und läuft ohne D-Bus einfach ohne Single-Instance weiter.
fn session_bus_usable() -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::str::FromStr;
        match std::env::var("DBUS_SESSION_BUS_ADDRESS") {
            Ok(value) => zbus::Address::from_str(&value).is_ok(),
            // nicht gesetzt bzw. kein UTF-8: zbus nimmt dann ebenfalls den Standard-Socket
            Err(_) => true,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Schalter für den Neustart aus dieser Instanz heraus (`--neustart=<eigene pid>`).
pub fn restart_argument() -> String {
    format!("{RESTART_FLAG}={}", std::process::id())
}

/// Wartet, bis der Prozess `pid` beendet ist (höchstens `RESTART_WAIT`). `true` = beendet.
pub fn wait_for_exit(pid: u32) -> bool {
    if pid == std::process::id() {
        return false;
    }
    wait_for_exit_platform(pid, RESTART_WAIT)
}

#[cfg(windows)]
fn wait_for_exit_platform(pid: u32, timeout: std::time::Duration) -> bool {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    // SAFETY: Handle wird nur hier benutzt und immer geschlossen.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            // Prozess gibt es nicht mehr (oder kein Zugriff – dann gehört er nicht zu uns)
            return true;
        };
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        let result = WaitForSingleObject(handle, millis);
        let _ = CloseHandle(handle);
        result == WAIT_OBJECT_0
    }
}

#[cfg(target_os = "linux")]
fn wait_for_exit_platform(pid: u32, timeout: std::time::Duration) -> bool {
    let proc_dir = PathBuf::from(format!("/proc/{pid}"));
    let started = std::time::Instant::now();
    while started.elapsed() < timeout {
        // Zombie zählt als beendet (Eltern-Prozess ist die alte Instanz, die gerade endet)
        let state = std::fs::read_to_string(proc_dir.join("stat")).ok();
        match state {
            None => return true,
            Some(stat) => {
                let running = stat
                    .rsplit_once(')')
                    .and_then(|(_, rest)| rest.split_whitespace().next())
                    .is_some_and(|state| state != "Z" && state != "X");
                if !running {
                    return true;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

#[cfg(not(any(windows, target_os = "linux")))]
fn wait_for_exit_platform(_pid: u32, _timeout: std::time::Duration) -> bool {
    // macOS (später): ohne Prozessabfrage kurz warten, dann ohne Single-Instance weiter
    std::thread::sleep(std::time::Duration::from_millis(1500));
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("visutex-start-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn keeps_existing_files_with_known_extensions() {
        let dir = temp_dir("bekannt");
        let addon = dir.join("Mein Add-on.VTXADDON");
        let document = dir.join("bericht.visutex");
        let other = dir.join("bild.png");
        for file in [&addon, &document, &other] {
            std::fs::write(file, "x").unwrap();
        }
        let args = [
            OsString::from("visutex.exe"),
            OsString::from("--uninstall"),
            addon.clone().into_os_string(),
            document.clone().into_os_string(),
            other.into_os_string(),
            dir.join("fehlt.vtxaddon").into_os_string(),
            document.clone().into_os_string(),
        ];
        let files = file_arguments(args.clone());
        assert_eq!(files, vec![addon, document], "doppelte Angaben nur einmal");
        assert!(files.iter().all(|file| file.is_absolute()));

        remember_for("test-bekannt", file_arguments(args));
        assert_eq!(take_for("test-bekannt").files.len(), 2);
        assert!(take_for("test-bekannt").files.is_empty(), "nur einmal");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn relative_paths_use_the_forwarded_working_directory() {
        let dir = temp_dir("relativ");
        std::fs::create_dir_all(dir.join("unter")).unwrap();
        std::fs::write(dir.join("unter").join("a.tex"), "x").unwrap();
        std::fs::write(dir.join("b.vtxslides"), "x").unwrap();
        let args = [
            OsString::from("C:\\anderer\\visutex.exe"),
            OsString::from("--neustart=12"),
            OsString::from("-x"),
            OsString::from(""),
            OsString::from(Path::new("unter").join("a.tex").into_os_string()),
            OsString::from("b.vtxslides"),
            OsString::from("fehlt.tex"),
        ];
        let files = file_arguments_in(args, &dir);
        assert_eq!(files.len(), 2);
        assert!(files[0].ends_with(Path::new("unter").join("a.tex")));
        assert!(files[1].ends_with("b.vtxslides"));
        assert!(files
            .iter()
            .all(|file| file.is_absolute() && file.starts_with(&dir)));
        // relativer „Arbeitsordner“ einer fremden Instanz zählt nicht
        let none = file_arguments_in(
            [OsString::from("x"), OsString::from("b.vtxslides")],
            Path::new("relativ"),
        );
        assert!(none.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pending_files_are_kept_per_window() {
        let a = PathBuf::from("a.tex");
        let b = PathBuf::from("b.tex");
        remember_for("test-fenster-1", vec![a.clone()]);
        remember_for("test-fenster-2", vec![b.clone()]);
        remember_for("test-fenster-1", vec![a.clone(), b.clone()]);
        remember_new_document(
            "test-fenster-2",
            NewDocument {
                template: Some("artikel".into()),
                addon: None,
                recovery: None,
            },
        );
        assert_eq!(take_for("test-fenster-1").files, vec![a, b.clone()]);
        let second = take_for("test-fenster-2");
        assert_eq!(second.files, vec![b]);
        assert_eq!(
            second.new_document.unwrap().template.as_deref(),
            Some("artikel")
        );
        assert_eq!(take_for("test-fenster-2"), WindowStart::default());
        remember_for("test-fenster-3", vec![PathBuf::from("c.tex")]);
        forget("test-fenster-3");
        assert!(take_for("test-fenster-3").files.is_empty());
    }

    #[test]
    fn decides_single_instance() {
        let args = |list: &[&str]| -> Vec<String> {
            std::iter::once("visutex")
                .chain(list.iter().copied())
                .map(String::from)
                .collect()
        };
        use SingleInstance::*;
        assert_eq!(single_instance_mode(&args(&[]), false, false), On);
        assert_eq!(single_instance_mode(&args(&["a.tex"]), false, false), On);
        assert_eq!(
            single_instance_mode(&args(&["--uninstall"]), false, true),
            Off
        );
        assert_eq!(
            single_instance_mode(&args(&[]), true, false),
            Off,
            "Debug ohne Variable"
        );
        assert_eq!(single_instance_mode(&args(&[]), true, true), On);
        assert_eq!(
            single_instance_mode(&args(&["--neustart=4711"]), false, false),
            AfterExitOf(4711)
        );
        assert_eq!(
            single_instance_mode(&args(&["--neustart"]), false, false),
            On
        );
        assert_eq!(
            single_instance_mode(&args(&["--neustart=abc"]), false, false),
            Off
        );
        assert_eq!(
            single_instance_mode(&args(&["--neustart=0"]), false, false),
            Off
        );
        assert_eq!(
            single_instance_mode(&args(&["--neustart=4711", "--uninstall"]), false, false),
            Off
        );
        // der Programmpfad selbst zählt nicht als Schalter
        assert_eq!(
            single_instance_mode(&["--uninstall".to_string()], false, false),
            On
        );
        assert!(restart_argument().starts_with("--neustart="));
    }

    #[test]
    fn detects_arguments_that_are_not_utf8() {
        assert!(all_arguments_utf8([
            OsString::from("visutex"),
            OsString::from("Bericht ä.tex")
        ]));
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let broken = OsString::from_vec(vec![b'a', 0xff, b'.', b't', b'e', b'x']);
            assert!(!all_arguments_utf8([OsString::from("visutex"), broken]));
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            // einzelnes Surrogat: kein gültiges Unicode
            let broken = OsString::from_wide(&[0x61, 0xD800, 0x2E, 0x74]);
            assert!(!all_arguments_utf8([OsString::from("visutex"), broken]));
        }
    }

    #[test]
    fn waits_for_finished_processes() {
        // eigener Prozess: nie „beendet“ (sonst warteten wir auf uns selbst)
        assert!(!wait_for_exit(std::process::id()));
        // ein bereits beendeter Kindprozess gilt als beendet
        let mut child = if cfg!(windows) {
            std::process::Command::new("cmd")
                .args(["/C", "exit"])
                .spawn()
                .unwrap()
        } else {
            std::process::Command::new("true").spawn().unwrap()
        };
        let pid = child.id();
        child.wait().unwrap();
        assert!(wait_for_exit_platform(
            pid,
            std::time::Duration::from_secs(2)
        ));
    }
}
