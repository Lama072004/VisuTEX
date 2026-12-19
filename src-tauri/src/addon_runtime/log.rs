//! Protokolldatei je Add-on (Plan R1, A.6.4): `<Basisordner>/addons/<id>.log`, rollierend
//! (`<id>.log` + `<id>.log.1`), Rotation nach Größe **und** Alter.
//!
//! Regeln:
//! - Der Ordner liegt **immer** unter dem übergebenen Basisordner (App-Log-/Datenordner); die Add-on-ID
//!   wird streng geprüft (`[A-Za-z0-9._-]`, kein `..`), ein Verweis (Symlink) nach außen wird abgelehnt.
//! - Geschrieben wird von einem **eigenen Thread** (`addon-log`), der die Datei allein besitzt; Aufrufer
//!   reihen nur in eine begrenzte Warteschlange ein (`try_send`, nie blockierend, nie unter einer Sperre
//!   über Datei-E/A). Ist die Warteschlange voll, werden Zeilen gezählt und verworfen; der Zähler erscheint
//!   als Zeile „… Zeilen verworfen“.
//! - Zeilen werden bereinigt (Steuerzeichen → Leerzeichen), auf höchstens [`LogConfig::max_line_bytes`]
//!   gekürzt und von **Geheimnissen** befreit: alle Zeichenfolgen aus [`LogConfig::redact`] werden vor dem
//!   Kürzen durch `***` ersetzt. Die Umgebung des Add-ons wird nie protokolliert.
//! - Schreibfehler (Platte voll, gesperrt) werden verschluckt – das Protokoll darf nie etwas anderes stören.

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Herkunft einer Protokollzeile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogSource {
    /// VisuTeX selbst (Start, Ende, Neustart, Hinweise).
    Host,
    /// Standardfehlerausgabe des Add-ons.
    Stderr,
    /// Zeile auf der Standardausgabe, die kein JSON-RPC war.
    Stdout,
    /// `$/log` des Add-ons.
    Addon,
    /// Mitschnitt (Entwicklermodus): Nachricht vom Add-on an VisuTeX.
    TraceIn,
    /// Mitschnitt (Entwicklermodus): Nachricht von VisuTeX an das Add-on.
    TraceOut,
}

impl LogSource {
    fn label(self) -> &'static str {
        match self {
            LogSource::Host => "host",
            LogSource::Stderr => "stderr",
            LogSource::Stdout => "stdout",
            LogSource::Addon => "addon",
            LogSource::TraceIn => "in",
            LogSource::TraceOut => "out",
        }
    }
}

/// Einstellungen des Protokolls.
#[derive(Clone, Debug)]
pub struct LogConfig {
    /// Ab dieser Dateigröße wird rotiert (Vorgabe 1 MB).
    pub max_bytes: u64,
    /// Ab diesem Dateialter (seit Anlegen) wird rotiert (Vorgabe 14 Tage).
    pub max_age: Duration,
    /// Längste Zeile in Bytes (Vorgabe 8 KB); Längeres wird gekürzt.
    pub max_line_bytes: usize,
    /// Größe der Warteschlange (Zeilen) zum Schreib-Thread.
    pub queue: usize,
    /// Zeichenfolgen, die nie in die Datei gelangen dürfen (Werte von Einstellungen des Typs `secret`).
    /// Zu kurze (< 3 Zeichen) werden ignoriert.
    pub redact: Vec<String>,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            max_bytes: 1024 * 1024,
            max_age: Duration::from_secs(14 * 24 * 3600),
            max_line_bytes: 8 * 1024,
            queue: 4096,
            redact: Vec::new(),
        }
    }
}

/// Fehler beim Öffnen des Protokolls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogError(pub String);

impl std::fmt::Display for LogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LogError {}

enum Message {
    Entry {
        time: SystemTime,
        source: LogSource,
        text: String,
    },
    Flush(SyncSender<()>),
}

/// Handle auf das Protokoll eines Add-ons. Billig kopierbar (`Clone`); der Schreib-Thread endet, sobald
/// die letzte Kopie verworfen ist (nach dem Leeren der Warteschlange).
#[derive(Clone, Debug)]
pub struct AddonLog {
    tx: SyncSender<Message>,
    dropped: Arc<AtomicU64>,
    path: PathBuf,
    /// Zu schwärzende Zeichenfolgen (auch nachträglich ergänzbar: [`AddonLog::add_secret`])
    redact: Arc<Mutex<Vec<String>>>,
    max_line_bytes: usize,
}

/// Ein Geheimnis in allen Schreibweisen, in denen es in einer JSON-Zeile stehen kann: unverändert,
/// JSON-maskiert (`\"`, `\\`, Steuerzeichen) und mit `\uXXXX` für Nicht-ASCII (Encoder wie Pythons
/// `ensure_ascii`). Zu kurze Geheimnisse (< 3 Zeichen) ergeben nichts.
fn secret_forms(secret: &str) -> Vec<String> {
    if secret.chars().count() < 3 {
        return Vec::new();
    }
    let mut plain_escaped = String::new();
    let mut ascii_escaped = String::new();
    for c in secret.chars() {
        let mut buffer = [0u16; 2];
        match c {
            '"' => {
                plain_escaped.push_str("\\\"");
                ascii_escaped.push_str("\\\"");
            }
            '\\' => {
                plain_escaped.push_str("\\\\");
                ascii_escaped.push_str("\\\\");
            }
            '/' => {
                // manche Encoder maskieren auch den Schrägstrich
                plain_escaped.push('/');
                ascii_escaped.push('/');
            }
            c if (c as u32) < 0x20 => {
                let code = format!("\\u{:04x}", c as u32);
                plain_escaped.push_str(&code);
                ascii_escaped.push_str(&code);
            }
            c if c.is_ascii() => {
                plain_escaped.push(c);
                ascii_escaped.push(c);
            }
            c => {
                plain_escaped.push(c);
                for unit in c.encode_utf16(&mut buffer) {
                    ascii_escaped.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    let mut forms = vec![secret.to_string()];
    for form in [plain_escaped, ascii_escaped] {
        if !forms.contains(&form) {
            forms.push(form);
        }
    }
    // zusätzlich mit Schrägstrich-Maskierung (`\/`)
    if secret.contains('/') {
        let slash = forms
            .iter()
            .map(|form| form.replace('/', "\\/"))
            .collect::<Vec<_>>();
        for form in slash {
            if !forms.contains(&form) {
                forms.push(form);
            }
        }
    }
    forms
}

impl AddonLog {
    /// Öffnet (legt an) `<base>/addons/<addon_id>.log`.
    pub fn open(base: &Path, addon_id: &str, config: LogConfig) -> Result<AddonLog, LogError> {
        Self::open_named(base, addon_id, &format!("{addon_id}.log"), config)
    }

    /// Öffnet `<base>/addons/<addon_id>.trace.jsonl`: der Mitschnitt aller Nachrichten im
    /// Entwicklermodus (Plan A.6.4), eine JSON-Zeile je Nachricht (`time`, `dir`, `msg`), jede auf
    /// 4 KB gekürzt, Geheimnisse geschwärzt. Mit [`AddonLog::trace`] beschreiben.
    pub fn open_trace(
        base: &Path,
        addon_id: &str,
        config: LogConfig,
    ) -> Result<AddonLog, LogError> {
        let config = LogConfig {
            max_line_bytes: 4096,
            ..config
        };
        Self::open_named(base, addon_id, &format!("{addon_id}.trace.jsonl"), config)
    }

    /// Eine Nachricht des Mitschnitts schreiben (`incoming`: Add-on → VisuTeX).
    pub fn trace(&self, incoming: bool, raw: &str) {
        let source = if incoming {
            LogSource::TraceIn
        } else {
            LogSource::TraceOut
        };
        self.log(source, raw);
    }

    fn open_named(
        base: &Path,
        addon_id: &str,
        file_name: &str,
        config: LogConfig,
    ) -> Result<AddonLog, LogError> {
        check_addon_id(addon_id)?;
        let dir = base.join("addons");
        fs::create_dir_all(&dir)
            .map_err(|error| LogError(format!("Protokollordner nicht anlegbar: {error}")))?;
        // Ein Verweis, der aus dem Basisordner herausführt, ist nicht erlaubt.
        let canonical_base = fs::canonicalize(base)
            .map_err(|error| LogError(format!("Protokollordner nicht lesbar: {error}")))?;
        let canonical_dir = fs::canonicalize(&dir)
            .map_err(|error| LogError(format!("Protokollordner nicht lesbar: {error}")))?;
        if !canonical_dir.starts_with(&canonical_base) {
            return Err(LogError(
                "Protokollordner liegt außerhalb des App-Ordners.".to_string(),
            ));
        }
        let path = canonical_dir.join(file_name);
        let sink = Sink::open(path.clone(), config.max_bytes, config.max_age)?;

        let (tx, rx) = mpsc::sync_channel::<Message>(config.queue.max(16));
        let dropped = Arc::new(AtomicU64::new(0));
        let writer_dropped = Arc::clone(&dropped);
        thread::Builder::new()
            .name("addon-log".to_string())
            .spawn(move || writer_loop(rx, sink, writer_dropped))
            .map_err(|error| LogError(format!("Protokoll-Thread nicht startbar: {error}")))?;
        Ok(AddonLog {
            tx,
            dropped,
            path,
            redact: Arc::new(Mutex::new(
                config
                    .redact
                    .iter()
                    .flat_map(|secret| secret_forms(secret))
                    .collect(),
            )),
            max_line_bytes: config.max_line_bytes.max(64),
        })
    }

    /// Pfad der aktuellen Protokolldatei.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Pfad der vorigen (rotierten) Datei.
    pub fn rotated_path(&self) -> PathBuf {
        rotated(&self.path)
    }

    /// Ergänzt ein Geheimnis, das erst jetzt bekannt wird (neu gespeicherte `secret`-Einstellung, eine
    /// Eingabe aus `ui.input` mit Feld `secret`): ab sofort geschwärzt, ohne Neustart (Review 2, N5).
    pub fn add_secret(&self, secret: &str) {
        let forms = secret_forms(secret);
        if forms.is_empty() {
            return;
        }
        let mut list = self
            .redact
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for form in forms {
            if !list.contains(&form) {
                list.push(form);
            }
        }
    }

    /// Eine Zeile protokollieren. Blockiert nie; bei voller Warteschlange wird die Zeile gezählt und
    /// verworfen. Mehrzeiliger Text wird zu einer Zeile zusammengezogen.
    pub fn log(&self, source: LogSource, text: &str) {
        let mut clean = sanitize(text);
        {
            let list = self
                .redact
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Längste zuerst: ein Geheimnis, das in einem anderen steckt, zerlegt es sonst
            let mut ordered: Vec<&String> = list.iter().collect();
            ordered.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
            for secret in ordered {
                if clean.contains(secret.as_str()) {
                    clean = clean.replace(secret.as_str(), "***");
                }
            }
        }
        let clean = truncate_utf8(&clean, self.max_line_bytes);
        let message = Message::Entry {
            time: SystemTime::now(),
            source,
            text: clean,
        };
        match self.tx.try_send(message) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    /// Wartet (höchstens `timeout`), bis alles bisher Eingereihte in der Datei steht. Für Tests und
    /// vor dem Anzeigen des Protokolls.
    pub fn flush(&self, timeout: Duration) -> bool {
        let (ack_tx, ack_rx) = mpsc::sync_channel::<()>(1);
        let deadline = std::time::Instant::now() + timeout;
        // Die Warteschlange kann voll sein: einreihen mit Wiederholung bis zur Frist.
        let mut message = Message::Flush(ack_tx);
        loop {
            match self.tx.try_send(message) {
                Ok(()) => break,
                Err(TrySendError::Full(back)) => {
                    if std::time::Instant::now() >= deadline {
                        return false;
                    }
                    message = back;
                    thread::sleep(Duration::from_millis(2));
                }
                Err(TrySendError::Disconnected(_)) => return false,
            }
        }
        ack_rx
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .is_ok()
    }
}

/// `<id>.log` → `<id>.log.1`
fn rotated(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".1");
    PathBuf::from(name)
}

fn check_addon_id(id: &str) -> Result<(), LogError> {
    let valid = !id.is_empty()
        && id.len() <= 100
        && !id.starts_with('.')
        && !id.contains("..")
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if valid {
        Ok(())
    } else {
        Err(LogError(format!(
            "Ungültige Add-on-ID für das Protokoll: „{id}“"
        )))
    }
}

/// Steuerzeichen (auch Zeilenumbrüche) durch Leerzeichen ersetzen.
fn sanitize(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Auf höchstens `max` Bytes an einer Zeichengrenze kürzen; Gekürztes wird markiert.
fn truncate_utf8(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let head = text.get(..end).unwrap_or("");
    format!("{head} …[gekürzt]")
}

// ------------------------------------------------------------------ Schreib-Thread

struct Sink {
    path: PathBuf,
    file: Option<BufWriter<File>>,
    size: u64,
    born: SystemTime,
    max_bytes: u64,
    max_age: Duration,
}

impl Sink {
    fn open(path: PathBuf, max_bytes: u64, max_age: Duration) -> Result<Sink, LogError> {
        let (file, size, born) = open_file(&path)
            .map_err(|error| LogError(format!("Protokolldatei nicht öffnbar: {error}")))?;
        Ok(Sink {
            path,
            file: Some(BufWriter::with_capacity(16 * 1024, file)),
            size,
            born,
            max_bytes: max_bytes.max(1024),
            max_age,
        })
    }

    fn write(&mut self, line: &str) {
        let age = SystemTime::now()
            .duration_since(self.born)
            .unwrap_or(Duration::ZERO);
        if self.size >= self.max_bytes || (self.size > 0 && age >= self.max_age) {
            self.rotate();
        }
        if let Some(file) = self.file.as_mut() {
            if file.write_all(line.as_bytes()).is_ok() {
                self.size = self.size.saturating_add(line.len() as u64);
            }
        }
    }

    fn flush(&mut self) {
        if let Some(file) = self.file.as_mut() {
            let _ = file.flush();
        }
    }

    fn rotate(&mut self) {
        if let Some(mut file) = self.file.take() {
            let _ = file.flush();
        }
        let backup = rotated(&self.path);
        let _ = fs::remove_file(&backup);
        let _ = fs::rename(&self.path, &backup);
        match open_file(&self.path) {
            Ok((file, size, _)) => {
                self.file = Some(BufWriter::with_capacity(16 * 1024, file));
                self.size = size;
                // Nicht die Erstellungszeit der Datei: NTFS übernimmt sie beim sofortigen Neuanlegen
                // unter gleichem Namen von der umbenannten Datei („Tunneling“) → sonst Dauerrotation.
                self.born = SystemTime::now();
            }
            Err(_) => {
                self.size = 0;
                self.born = SystemTime::now();
            }
        }
    }
}

fn open_file(path: &Path) -> std::io::Result<(File, u64, SystemTime)> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let meta = file.metadata()?;
    let born = meta
        .created()
        .or_else(|_| meta.modified())
        .unwrap_or_else(|_| SystemTime::now());
    Ok((file, meta.len(), born))
}

fn writer_loop(rx: mpsc::Receiver<Message>, mut sink: Sink, dropped: Arc<AtomicU64>) {
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(Message::Entry { time, source, text }) => {
                let missed = dropped.swap(0, Ordering::Relaxed);
                if missed > 0 {
                    sink.write(&format_line(
                        SystemTime::now(),
                        LogSource::Host,
                        &format!("{missed} Protokollzeilen verworfen (zu schnell)"),
                    ));
                }
                sink.write(&format_line(time, source, &text));
            }
            Ok(Message::Flush(ack)) => {
                sink.flush();
                let _ = ack.try_send(());
            }
            Err(RecvTimeoutError::Timeout) => sink.flush(),
            Err(RecvTimeoutError::Disconnected) => {
                sink.flush();
                return;
            }
        }
    }
}

fn format_line(time: SystemTime, source: LogSource, text: &str) -> String {
    if matches!(source, LogSource::TraceIn | LogSource::TraceOut) {
        // JSON-Zeile; Gekürztes ist kein JSON mehr und steht dann als Text.
        let msg = serde_json::from_str::<serde_json::Value>(text)
            .unwrap_or_else(|_| serde_json::Value::String(text.to_string()));
        let line = serde_json::json!({
            "time": format_time(time),
            "dir": source.label(),
            "msg": msg,
        });
        return format!(
            "{line}
"
        );
    }
    format!("{} [{}] {}\n", format_time(time), source.label(), text)
}

/// `JJJJ-MM-TT HH:MM:SS.mmmZ` (UTC) ohne zusätzliche Abhängigkeit.
fn format_time(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);
    let secs = since.as_secs();
    let millis = since.subsec_millis();
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rest = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{millis:03}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

/// Tage seit 1970-01-01 → (Jahr, Monat, Tag), proleptisch gregorianisch (Algorithmus von H. Hinnant).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn temp_base(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "visutex-log-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn zeitformat_stimmt() {
        assert_eq!(format_time(UNIX_EPOCH), "1970-01-01 00:00:00.000Z");
        // 2026-11-21 12:34:56.789 UTC
        let t = UNIX_EPOCH + Duration::from_millis(1_795_264_496_789);
        assert_eq!(format_time(t), "2026-11-21 12:34:56.789Z");
        // Schalttag
        let t = UNIX_EPOCH + Duration::from_secs(1_709_164_800); // 2024-02-29
        assert!(format_time(t).starts_with("2024-02-29"));
    }

    #[test]
    fn id_wird_streng_geprueft() {
        for bad in [
            "",
            "..",
            "../x",
            "a/b",
            "a\\b",
            ".versteckt",
            "a b",
            "a..b",
            "ä",
        ] {
            assert!(check_addon_id(bad).is_err(), "{bad}");
        }
        for good in ["mein-addon", "a.b_c-1", "Visutex.MCP"] {
            assert!(check_addon_id(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn schreibt_unter_dem_basisordner() {
        let base = temp_base("basis");
        let log = AddonLog::open(&base, "demo", LogConfig::default()).unwrap();
        log.log(LogSource::Host, "Start");
        log.log(LogSource::Stderr, "zeile 1\nzeile 2\u{7}");
        assert!(log.flush(Duration::from_secs(5)));
        let text = fs::read_to_string(log.path()).unwrap();
        assert!(text.contains("[host] Start"));
        assert!(text.contains("[stderr] zeile 1 zeile 2 "));
        assert!(log.path().starts_with(fs::canonicalize(&base).unwrap()));
        assert_eq!(text.lines().count(), 2);
        drop(log);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn mitschnitt_schreibt_json_zeilen_und_schwaerzt_geheimnisse() {
        let base = temp_base("trace");
        let config = LogConfig {
            redact: vec!["geheim123".to_string()],
            ..LogConfig::default()
        };
        let trace = AddonLog::open_trace(&base, "demo", config).unwrap();
        assert!(trace
            .path()
            .file_name()
            .is_some_and(|name| name == "demo.trace.jsonl"));
        trace.trace(false, r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#);
        trace.trace(
            true,
            r#"{"jsonrpc":"2.0","id":1,"result":{"token":"geheim123"}}"#,
        );
        trace.trace(true, &"x".repeat(10_000));
        assert!(trace.flush(Duration::from_secs(5)));
        let text = fs::read_to_string(trace.path()).unwrap();
        assert!(!text.contains("geheim123"));
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0]["dir"], "out");
        assert_eq!(lines[0]["msg"]["method"], "initialize");
        assert_eq!(lines[1]["dir"], "in");
        assert_eq!(lines[1]["msg"]["result"]["token"], "***");
        // zu lang: gekürzt (als Text), die Zeile bleibt gültiges JSON
        assert!(lines[2]["msg"].as_str().unwrap().len() < 4200);
        drop(trace);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn geheimnisse_werden_auch_json_maskiert_und_nachtraeglich_geschwaerzt() {
        let base = temp_base("geheim");
        let config = LogConfig {
            redact: vec![r#"pa"ss\wört/1"#.to_string()],
            ..LogConfig::default()
        };
        let trace = AddonLog::open_trace(&base, "demo", config).unwrap();
        // wie ein JSON-Encoder es schreibt: maskiert, mit \u-Maskierung der Umlaute, mit \/
        let raw = serde_json::json!({"a": r#"pa"ss\wört/1"#}).to_string();
        assert!(raw.contains(r#"pa\"ss\\wört/1"#), "{raw}");
        trace.trace(true, &raw);
        trace.trace(true, r#"{"a":"pa\"ss\\wört/1"}"#);
        trace.trace(true, r#"{"a":"pa\"ss\\wört\/1"}"#);
        // erst jetzt bekannt (ui.input mit Feld `secret`, neu gespeicherte Einstellung)
        trace.add_secret("Spaeter-bekannt");
        trace.add_secret("ab");
        trace.trace(false, r#"{"values":{"k":"Spaeter-bekannt","x":"ab"}}"#);
        assert!(trace.flush(Duration::from_secs(5)));
        let text = fs::read_to_string(trace.path()).unwrap();
        for leaked in ["wört", "u00f6", "ss\\\\w", "Spaeter"] {
            assert!(!text.contains(leaked), "{leaked}: {text}");
        }
        assert!(text.contains(r#""x":"ab""#), "zu kurz: bleibt");
        for line in text.lines() {
            serde_json::from_str::<serde_json::Value>(line).unwrap();
        }
        drop(trace);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn id_mit_pfad_wird_abgelehnt() {
        let base = temp_base("pfad");
        assert!(AddonLog::open(&base, "../aus", LogConfig::default()).is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn rotiert_nach_groesse() {
        let base = temp_base("groesse");
        let config = LogConfig {
            max_bytes: 2048,
            ..LogConfig::default()
        };
        let log = AddonLog::open(&base, "demo", config).unwrap();
        for index in 0..200 {
            log.log(
                LogSource::Stderr,
                &format!("Zeile {index:04} {}", "x".repeat(40)),
            );
            if index % 20 == 0 {
                assert!(log.flush(Duration::from_secs(5)));
            }
        }
        assert!(log.flush(Duration::from_secs(5)));
        let current = fs::metadata(log.path()).unwrap().len();
        let backup = fs::metadata(log.rotated_path()).unwrap().len();
        assert!(current <= 2048 + 200, "aktuelle Datei {current}");
        assert!(backup > 0 && backup <= 2048 + 200, "Sicherung {backup}");
        // Die jüngste Zeile steht in der aktuellen Datei.
        assert!(fs::read_to_string(log.path())
            .unwrap()
            .contains("Zeile 0199"));
        drop(log);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn rotiert_nach_alter() {
        let base = temp_base("alter");
        let config = LogConfig {
            max_age: Duration::from_millis(40),
            ..LogConfig::default()
        };
        let log = AddonLog::open(&base, "demo", config).unwrap();
        log.log(LogSource::Host, "alt");
        assert!(log.flush(Duration::from_secs(5)));
        thread::sleep(Duration::from_millis(120));
        log.log(LogSource::Host, "neu");
        assert!(log.flush(Duration::from_secs(5)));
        assert!(fs::read_to_string(log.rotated_path())
            .unwrap()
            .contains("alt"));
        let current = fs::read_to_string(log.path()).unwrap();
        assert!(current.contains("neu") && !current.contains("alt"));
        drop(log);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn kuerzt_lange_zeilen_und_schwaerzt_geheimnisse() {
        let base = temp_base("geheim");
        let config = LogConfig {
            max_line_bytes: 100,
            redact: vec!["s3kret-wert".to_string(), "ab".to_string()],
            ..LogConfig::default()
        };
        let log = AddonLog::open(&base, "demo", config).unwrap();
        log.log(LogSource::Stderr, "Schlüssel s3kret-wert benutzt, ab");
        log.log(LogSource::Stderr, &"ü".repeat(500));
        assert!(log.flush(Duration::from_secs(5)));
        let text = fs::read_to_string(log.path()).unwrap();
        assert!(!text.contains("s3kret-wert"));
        assert!(text.contains("Schlüssel *** benutzt, ab"), "{text}");
        assert!(text.contains("…[gekürzt]"));
        for line in text.lines() {
            // Zeitstempel + Quelle + höchstens 100 Byte Text + Kürzungsmarke
            assert!(line.len() < 200, "{}", line.len());
        }
        drop(log);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn truncate_trifft_zeichengrenze() {
        let text = "ääää";
        let short = truncate_utf8(text, 3);
        assert!(short.starts_with('ä') && short.contains("gekürzt"));
        assert_eq!(truncate_utf8("kurz", 10), "kurz");
    }
}
