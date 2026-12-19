//! Auswertung von TeX-Logs: Fehler und Warnungen mit Zeile, Spalte, Datei und stabiler Art.
//!
//! Rust erkennt, die Oberfläche formuliert (`src/latex/texErrors.ts`, Texte über i18n):
//! - `kind` ist eine stabile Art (z. B. `undefined-command`), `args` sind die Parameter für den Text,
//! - `file` ist `None` für das Hauptdokument (dort ist ein Sprung möglich), sonst der Dateiname,
//! - `column` (1-basiert, Zeichen) kommt aus der TeX-Kontextzeile `l.<n> <Text bis zur Stelle>`.
//!
//! Der Parser verfolgt den Dateistapel des Logs (`(./datei.tex` … `)`), damit Fehler in Paketen oder
//! per `\input` geladenen Dateien nicht einer Zeile des Hauptdokuments zugeordnet werden. Im Zweifel
//! gilt: lieber Zeile ohne Spalte als eine falsche Datei. Panikfrei bei beliebiger Eingabe,
//! linear in der Loglänge, höchstens [`MAX_MESSAGES`] Meldungen.

use serde::Serialize;

/// Name des Hauptdokuments bei der eingebauten Engine (ohne Endung).
const MAIN_STEM: &str = "dokument";
/// Obergrenze der Meldungen eines Laufs.
pub const MAX_MESSAGES: usize = 500;
/// Obergrenze für den Code-Ausschnitt (Zeichen).
const MAX_CONTEXT: usize = 120;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TexMessage {
    /// Zeile im Quelltext (1-basiert), sofern im Log angegeben.
    pub line: Option<u32>,
    pub message: String,
    /// error | warning
    pub severity: String,
    /// Spalte (1-basiert, Zeichen) in der Zeile des Hauptdokuments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    /// `None` = Hauptdokument; sonst die Datei (Paket, `\input`-Datei), in der die Meldung entstand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Stabile Art der Meldung (siehe Tabelle in `src/latex/texErrors.ts`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Parameter für den Alltagstext (`{0}`, `{1}` …).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Code-Ausschnitt um die Stelle (zwei Zeilen: Text bis zur Stelle, Rest).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Text der Kontextzeile bis zur Fehlerstelle (für die Spaltenermittlung).
    #[serde(skip)]
    before: Option<String>,
    /// Länge des fehlerhaften Befehls unmittelbar vor der Stelle (Spalte zeigt auf dessen Anfang).
    #[serde(skip)]
    back: usize,
    /// Dateizuordnung sicher? (Dateistapel stimmte durchgehend)
    #[serde(skip)]
    reliable: bool,
}

impl TexMessage {
    pub fn new(line: Option<u32>, message: impl Into<String>, severity: &str) -> Self {
        Self {
            line,
            message: message.into(),
            severity: severity.into(),
            column: None,
            file: None,
            kind: None,
            args: Vec::new(),
            context: None,
            before: None,
            back: 0,
            reliable: true,
        }
    }

    /// Meldung mit Art und Parametern (z. B. aus BibTeX oder der Vorbereitung).
    pub fn with_kind(mut self, kind: &str, args: Vec<String>) -> Self {
        self.kind = Some(kind.into());
        self.args = args;
        self
    }
}

// ---------------------------------------------------------------- Dateistapel

#[derive(Clone, Debug)]
enum Entry {
    Main,
    File(String),
    /// Klammer ohne Dateinamen (Text in Klammern).
    Other,
}

#[derive(Default)]
struct FileStack {
    entries: Vec<Entry>,
    unsure: bool,
}

const FILE_EXTENSIONS: &[&str] = &[
    "tex", "sty", "cls", "def", "cfg", "fd", "clo", "bbx", "cbx", "lbx", "ldf", "aux", "bbl",
    "bib", "code", "dbx", "mkii", "mkiv", "lua",
];

fn is_path_like(token: &str) -> bool {
    if token.is_empty() || token.chars().count() > 300 {
        return false;
    }
    let bytes = token.as_bytes();
    if token.starts_with("./")
        || token.starts_with("../")
        || token.starts_with('/')
        || token.starts_with(".\\")
    {
        return true;
    }
    if bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    match token.rsplit_once('.') {
        Some((stem, extension)) => {
            !stem.is_empty()
                && FILE_EXTENSIONS
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(extension))
        }
        None => token.eq_ignore_ascii_case(MAIN_STEM),
    }
}

fn is_main_name(token: &str) -> bool {
    let name = token
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(token)
        .trim_end_matches(".tex");
    name == MAIN_STEM
}

impl FileStack {
    /// Klammern einer „normalen“ Logzeile verarbeiten.
    fn scan(&mut self, line: &str) {
        let mut chars = line.char_indices().peekable();
        while let Some((index, character)) = chars.next() {
            match character {
                '(' => {
                    let rest = &line[index + 1..];
                    let end = rest
                        .find(|c: char| c.is_whitespace() || c == '(' || c == ')')
                        .unwrap_or(rest.len());
                    let token = &rest[..end];
                    if is_path_like(token) {
                        if is_main_name(token) {
                            self.entries.push(Entry::Main);
                        } else {
                            let name = token.trim_start_matches("./").to_string();
                            self.entries.push(Entry::File(name));
                        }
                    } else {
                        self.entries.push(Entry::Other);
                    }
                }
                ')' => {
                    if self.entries.pop().is_none() {
                        self.unsure = true;
                    }
                }
                _ => {}
            }
        }
        // Tiefe begrenzen (kaputtes Log aus Zufallsbytes)
        if self.entries.len() > 400 {
            self.entries.drain(..self.entries.len() - 200);
            self.unsure = true;
        }
    }

    /// (Datei, sicher): `None` = Hauptdokument.
    fn current(&self) -> (Option<String>, bool) {
        for entry in self.entries.iter().rev() {
            match entry {
                Entry::Main => return (None, !self.unsure),
                Entry::File(name) => return (Some(name.clone()), !self.unsure),
                Entry::Other => {}
            }
        }
        (None, !self.unsure)
    }
}

// ---------------------------------------------------------------- Erkennung

/// Text zwischen `start` und `end` (erstes Vorkommen).
fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let rest = &text[from..];
    let to = rest.find(end)?;
    Some(&rest[..to])
}

/// Letzter Befehl (`\name`, `\name*`) in `text`.
fn last_command(text: &str) -> Option<String> {
    let mut found: Option<String> = None;
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '\\' {
            let mut end = index + 1;
            while end < chars.len() && (chars[end].is_ascii_alphabetic() || chars[end] == '@') {
                end += 1;
            }
            if end > index + 1 {
                if end < chars.len() && chars[end] == '*' {
                    end += 1;
                }
                found = Some(chars[index..end].iter().collect());
                index = end;
                continue;
            }
            // `\\`, `\%` …: zwei Zeichen überspringen
            index += 2;
            continue;
        }
        index += 1;
    }
    found
}

/// Art und Parameter eines Fehlers (`head` = Text nach „! “).
fn classify_error(head: &str, context: &[&str]) -> Option<(&'static str, Vec<String>)> {
    let head = head.trim();
    let latex_error = head.strip_prefix("LaTeX Error: ").unwrap_or(head);
    let cmd = || {
        context
            .iter()
            .rev()
            .find_map(|line| last_command(line))
            .unwrap_or_else(|| "?".to_string())
    };
    if head.starts_with("Undefined control sequence") {
        return Some(("undefined-command", vec![cmd()]));
    }
    if let Some(name) = latex_error
        .strip_prefix("Environment ")
        .and_then(|rest| rest.split(" undefined").next())
        .filter(|_| latex_error.contains(" undefined"))
    {
        return Some(("undefined-environment", vec![name.trim().to_string()]));
    }
    if latex_error.starts_with("\\begin{") && latex_error.contains("ended by") {
        let begin = between(latex_error, "\\begin{", "}").unwrap_or("?");
        let line = between(latex_error, "on input line ", " ").unwrap_or("?");
        let end = between(latex_error, "\\end{", "}").unwrap_or("?");
        return Some((
            "begin-end-mismatch",
            vec![begin.to_string(), line.to_string(), end.to_string()],
        ));
    }
    if latex_error.starts_with("Missing \\begin{document}") {
        return Some(("missing-begin-document", Vec::new()));
    }
    if latex_error.starts_with("Can be used only in preamble") {
        return Some(("preamble-only", vec![cmd()]));
    }
    if head.starts_with("Missing $ inserted") {
        return Some(("missing-dollar", Vec::new()));
    }
    if head.starts_with("Missing } inserted") {
        return Some(("missing-brace", vec!["}".into()]));
    }
    if head.starts_with("Missing { inserted") {
        return Some(("missing-brace", vec!["{".into()]));
    }
    if head.starts_with("Too many }") || head.starts_with("Extra }, or forgotten") {
        return Some(("extra-brace", Vec::new()));
    }
    if head.starts_with("Paragraph ended before") || head.starts_with("File ended while scanning") {
        let name = last_command(head).unwrap_or_else(|| "?".to_string());
        return Some(("runaway-argument", vec![name]));
    }
    if latex_error.starts_with("Something's wrong--perhaps a missing \\item") {
        return Some(("missing-item", Vec::new()));
    }
    if latex_error.starts_with("There's no line here to end") {
        return Some(("no-line-to-end", Vec::new()));
    }
    if head.starts_with("Misplaced alignment tab character") {
        return Some(("misplaced-ampersand", Vec::new()));
    }
    if head.starts_with("Extra alignment tab has been changed") {
        return Some(("extra-column", Vec::new()));
    }
    if head.starts_with("Illegal unit of measure") {
        return Some(("illegal-unit", Vec::new()));
    }
    if head.starts_with("Missing number, treated as zero") {
        return Some(("missing-number", Vec::new()));
    }
    if head.starts_with("Double superscript") {
        return Some(("double-script", vec!["^".into()]));
    }
    if head.starts_with("Double subscript") {
        return Some(("double-script", vec!["_".into()]));
    }
    if (head.contains("Unicode char") && head.contains("(U+"))
        || latex_error.contains("Unicode char")
    {
        let after = head
            .find("Unicode character ")
            .map(|index| &head[index + "Unicode character ".len()..])
            .or_else(|| {
                head.find("Unicode char ")
                    .map(|index| &head[index + "Unicode char ".len()..])
            })
            .unwrap_or("");
        let character = after.split(" (U+").next().unwrap_or("?").trim();
        let code = between(head, "(U+", ")").unwrap_or("?");
        return Some((
            "unicode-char",
            vec![character.to_string(), code.to_string()],
        ));
    }
    if let Some(name) = between(latex_error, "File `", "'") {
        if latex_error.contains("not found") {
            return Some(("file-not-found", vec![name.to_string()]));
        }
    }
    if let Some(name) = head
        .strip_prefix("I can't find file `")
        .and_then(|rest| rest.split('\'').next())
    {
        return Some(("file-not-found", vec![name.to_string()]));
    }
    if latex_error.starts_with("Option clash for package") {
        let name = latex_error
            .trim_start_matches("Option clash for package")
            .trim()
            .trim_end_matches('.');
        return Some(("option-clash", vec![name.to_string()]));
    }
    if head.starts_with("Emergency stop") || head.starts_with("==> Fatal error occurred") {
        return Some(("job-aborted", Vec::new()));
    }
    if latex_error.starts_with("Too many unprocessed floats") {
        return Some(("too-many-floats", Vec::new()));
    }
    None
}

/// Art und Parameter einer Warnung (zusammengezogener Text).
fn classify_warning(text: &str) -> Option<(&'static str, Vec<String>)> {
    if text.contains("Reference `") && text.contains("undefined") {
        let name = between(text, "Reference `", "'")?;
        return Some(("undefined-reference", vec![name.to_string()]));
    }
    if text.contains("Citation `") && text.contains("undefined") {
        let name = between(text, "Citation `", "'")?;
        return Some(("undefined-citation", vec![name.to_string()]));
    }
    if text.contains("Label `") && text.contains("multiply defined") {
        let name = between(text, "Label `", "'")?;
        return Some(("multiply-defined-label", vec![name.to_string()]));
    }
    if text.contains("Label(s) may have changed") {
        return Some(("rerun", Vec::new()));
    }
    if text.contains("Font shape `") && text.contains("undefined") {
        let shape = between(text, "Font shape `", "'")?;
        return Some(("font-shape", vec![shape.to_string()]));
    }
    None
}

/// „Missing character: There is no X in font F!“ (Zeile ohne „Warning:“).
fn missing_character(line: &str) -> Option<(String, String)> {
    let rest = line.strip_prefix("Missing character: There is no ")?;
    let (character, font) = rest.split_once(" in font ")?;
    Some((
        character.trim().to_string(),
        font.trim().trim_end_matches('!').to_string(),
    ))
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let cut: String = text.chars().take(max).collect();
        format!("{cut}…")
    }
}

/// Fehler und Warnungen aus einem TeX-Log.
pub fn parse_log(log: &str) -> Vec<TexMessage> {
    let lines: Vec<&str> = log.lines().collect();
    let mut messages: Vec<TexMessage> = Vec::new();
    let mut stack = FileStack::default();
    let mut in_error_block = false;
    let mut index = 0;
    while index < lines.len() && messages.len() < MAX_MESSAGES {
        let line = lines[index];
        if in_error_block {
            // Fehlerblock (Kontext, Hilfetext) endet mit einer Leerzeile
            if line.trim().is_empty() {
                in_error_block = false;
            }
            index += 1;
            continue;
        }
        if let Some(error) = line.strip_prefix("! ") {
            in_error_block = true;
            let (file, reliable) = stack.current();
            let mut text = error.trim().trim_end_matches('.').to_string();
            text.push('.');
            let mut source_line = None;
            let mut before: Option<String> = None;
            let mut context: Option<String> = None;
            let mut context_lines: Vec<&str> = Vec::new();
            for (offset, follow) in lines.iter().enumerate().skip(index + 1).take(12) {
                if let Some(rest) = follow.strip_prefix("l.") {
                    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                    source_line = digits.parse().ok();
                    let raw = &rest[digits.len()..];
                    let shown = raw.strip_prefix(' ').unwrap_or(raw);
                    let trimmed = raw.trim();
                    if !trimmed.is_empty() {
                        text.push_str(&format!(" – bei „{trimmed}“"));
                    }
                    context_lines.push(shown);
                    before = Some(shown.to_string());
                    let remainder = lines
                        .get(offset + 1)
                        .map(|next| next.trim())
                        .filter(|next| !next.is_empty() && !next.starts_with("! "))
                        .unwrap_or("");
                    context = Some(truncate_chars(
                        &format!("{shown}\n{remainder}").trim_end().to_string(),
                        MAX_CONTEXT,
                    ));
                    break;
                }
                context_lines.push(follow);
            }
            let mut message = TexMessage::new(source_line, text, "error");
            message.file = file;
            message.reliable = reliable;
            message.context = context;
            if let Some((kind, args)) = classify_error(error, &context_lines) {
                if kind == "undefined-command" {
                    if let Some(command) = args.first() {
                        message.back = command.chars().count();
                    }
                }
                message.kind = Some(kind.into());
                message.args = args;
            }
            message.before = before;
            messages.push(message);
            index += 1;
            continue;
        }
        if line.contains("Warning:")
            && (line.starts_with("LaTeX")
                || line.starts_with("Package")
                || line.starts_with("Class"))
        {
            // Mehrzeilige Warnungen zusammenfassen: Fortsetzungszeilen von Paketen
            // beginnen mit „(paket)   “, umbrochene Zeilen folgen auf volle 79 Zeichen.
            let (file, reliable) = stack.current();
            let mut text = line.trim().to_string();
            let mut next = index + 1;
            while next < lines.len() && next - index <= 6 {
                let follow = lines[next];
                let package_continuation = follow.starts_with('(')
                    && follow
                        .find(')')
                        .is_some_and(|end| follow[end + 1..].starts_with("  "));
                let wrapped = lines[next - 1].chars().count() >= 79 && !follow.trim().is_empty();
                if !(package_continuation || wrapped) {
                    break;
                }
                let content = if package_continuation {
                    follow[follow.find(')').unwrap_or(0) + 1..].trim()
                } else {
                    follow.trim()
                };
                if wrapped && !package_continuation {
                    text.push_str(content);
                } else {
                    text.push(' ');
                    text.push_str(content);
                }
                next += 1;
            }
            let source_line = text
                .rsplit_once("on input line ")
                .and_then(|(_, rest)| rest.trim_end_matches('.').trim().parse().ok());
            let mut message = TexMessage::new(source_line, text.clone(), "warning");
            message.file = file;
            message.reliable = reliable;
            if let Some((kind, args)) = classify_warning(&text) {
                message.kind = Some(kind.into());
                message.args = args;
            }
            messages.push(message);
            index = next;
            continue;
        }
        if let Some((character, font)) = missing_character(line) {
            let (file, reliable) = stack.current();
            let mut message = TexMessage::new(None, line.trim().to_string(), "warning")
                .with_kind("unicode-char", vec![character, font]);
            message.file = file;
            message.reliable = reliable;
            messages.push(message);
            index += 1;
            continue;
        }
        // Überlange Zeilen/Boxen und Informationszeilen enthalten Klammern, die keine Dateien sind.
        let package_continuation = line.starts_with('(')
            && line
                .find(')')
                .is_some_and(|end| line[end + 1..].starts_with("  "));
        if !(package_continuation
            || line.starts_with("Overfull")
            || line.starts_with("Underfull")
            || line.contains("Info:")
            || line.starts_with("Package")
            || line.starts_with("LaTeX"))
        {
            stack.scan(line);
        }
        index += 1;
    }
    messages.dedup();
    messages
}

// ---------------------------------------------------------------- Spalten

/// Zeile `number` (1-basiert) ohne Zeilenende.
fn nth_line(source: &str, number: u32) -> Option<&str> {
    source.lines().nth(number.checked_sub(1)? as usize)
}

/// Spalten ergänzen. `engine_source` ist der Text, der an die Engine ging (mit Vorspann in Zeile 1),
/// `user_source` der Text der Code-Ansicht. Ohne sichere Zuordnung bleibt die Spalte leer.
pub fn locate_columns(messages: &mut [TexMessage], engine_source: &str, user_source: &str) {
    // Vorspann in Zeile 1 (Schrifthinweis, ohne Zeilenumbruch vor dem Dokument)
    let engine_first = engine_source.lines().next().unwrap_or("");
    let user_first = user_source.lines().next().unwrap_or("");
    let prefix_chars = if engine_first.ends_with(user_first) {
        engine_first
            .chars()
            .count()
            .saturating_sub(user_first.chars().count())
    } else {
        usize::MAX
    };
    for message in messages.iter_mut() {
        message.column = None;
        if message.file.is_some() || !message.reliable {
            continue;
        }
        let (Some(line), Some(before)) = (message.line, message.before.as_deref()) else {
            continue;
        };
        let Some(user_line) = nth_line(user_source, line) else {
            continue;
        };
        // Vorspann in Zeile 1 vom Kontext abziehen
        let adjusted: String = if line == 1 {
            if prefix_chars == usize::MAX {
                continue;
            }
            before.chars().skip(prefix_chars).collect()
        } else {
            before.to_string()
        };
        // TeX kürzt lange Kontexte vorn mit „...“
        let end_chars = if let Some(tail) = adjusted.strip_prefix("...") {
            if tail.is_empty() {
                continue;
            }
            match user_line.find(tail) {
                Some(byte) => user_line[..byte].chars().count() + tail.chars().count(),
                None => continue,
            }
        } else if user_line.starts_with(adjusted.as_str()) {
            adjusted.chars().count()
        } else {
            continue;
        };
        let start = end_chars.saturating_sub(message.back);
        message.column = u32::try_from(start + 1).ok();
    }
}

/// Gleiche Art + gleiche Parameter zusammenfassen: (Index der ersten Meldung, Anzahl).
pub fn group(messages: &[TexMessage]) -> Vec<(usize, usize)> {
    let mut groups: Vec<(usize, usize)> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        let existing = if message.kind.is_some() {
            groups.iter().position(|(first, _)| {
                let other = &messages[*first];
                other.kind == message.kind
                    && other.args == message.args
                    && other.severity == message.severity
            })
        } else {
            None
        };
        match existing {
            Some(position) => groups[position].1 += 1,
            None => groups.push((index, 1)),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(log: &str) -> TexMessage {
        let messages = parse_log(log);
        assert!(!messages.is_empty(), "keine Meldung in {log:?}");
        messages.into_iter().next().unwrap()
    }

    #[test]
    fn parses_errors_and_warnings_from_log() {
        let log = "This is XeTeX\n! Undefined control sequence.\nl.42 \\foo\n          bar\n\nLaTeX Warning: Reference `fig:x' on page 1 undefined on input line 17.\n\nPackage natbib Warning: Citation `abc' on page 1 undefined on input line 20.\n";
        let messages = parse_log(log);
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0].line, Some(42));
        assert_eq!(messages[0].severity, "error");
        assert!(messages[0].message.contains("\\foo"));
        assert_eq!(messages[0].kind.as_deref(), Some("undefined-command"));
        assert_eq!(messages[0].args, vec!["\\foo".to_string()]);
        assert_eq!(messages[1].line, Some(17));
        assert_eq!(messages[1].kind.as_deref(), Some("undefined-reference"));
        assert_eq!(messages[1].args, vec!["fig:x".to_string()]);
        assert_eq!(messages[2].line, Some(20));
        assert_eq!(messages[2].kind.as_deref(), Some("undefined-citation"));
    }

    #[test]
    fn message_text_stays_compatible() {
        let m = first("! Undefined control sequence.\nl.42 \\foo\n   bar\n");
        assert_eq!(m.message, "Undefined control sequence. – bei „\\foo“");
        assert_eq!(m.severity, "error");
    }

    #[test]
    fn rule_table_recognises_each_kind() {
        // (Log, erwartete Art, erwartete Parameter)
        let cases: Vec<(&str, &str, Vec<&str>)> = vec![
            (
                "! Undefined control sequence.\nl.3 \\foo",
                "undefined-command",
                vec!["\\foo"],
            ),
            (
                "! LaTeX Error: Environment tabelle undefined.\nl.3 \\begin{tabelle}",
                "undefined-environment",
                vec!["tabelle"],
            ),
            (
                "! LaTeX Error: \\begin{itemize} on input line 5 ended by \\end{enumerate}.\nl.9 x",
                "begin-end-mismatch",
                vec!["itemize", "5", "enumerate"],
            ),
            (
                "! LaTeX Error: Missing \\begin{document}.\nl.1 x",
                "missing-begin-document",
                vec![],
            ),
            (
                "! LaTeX Error: Can be used only in preamble.\nl.4 \\usepackage{x}",
                "preamble-only",
                vec!["\\usepackage"],
            ),
            ("! Missing $ inserted.\nl.4 x", "missing-dollar", vec![]),
            ("! Missing } inserted.\nl.4 x", "missing-brace", vec!["}"]),
            ("! Missing { inserted.\nl.4 x", "missing-brace", vec!["{"]),
            ("! Too many }'s.\nl.4 x", "extra-brace", vec![]),
            ("! Extra }, or forgotten $.\nl.4 x", "extra-brace", vec![]),
            (
                "! Paragraph ended before \\textbf was complete.\nl.4 x",
                "runaway-argument",
                vec!["\\textbf"],
            ),
            (
                "! LaTeX Error: Something's wrong--perhaps a missing \\item.\nl.4 x",
                "missing-item",
                vec![],
            ),
            (
                "! LaTeX Error: There's no line here to end.\nl.4 x",
                "no-line-to-end",
                vec![],
            ),
            (
                "! Misplaced alignment tab character &.\nl.4 x",
                "misplaced-ampersand",
                vec![],
            ),
            (
                "! Extra alignment tab has been changed to \\cr.\nl.4 x",
                "extra-column",
                vec![],
            ),
            (
                "! Illegal unit of measure (pt inserted).\nl.4 x",
                "illegal-unit",
                vec![],
            ),
            (
                "! Missing number, treated as zero.\nl.4 x",
                "missing-number",
                vec![],
            ),
            ("! Double superscript.\nl.4 x", "double-script", vec!["^"]),
            ("! Double subscript.\nl.4 x", "double-script", vec!["_"]),
            (
                "! LaTeX Error: Unicode character ✓ (U+2713)\nl.4 x",
                "unicode-char",
                vec!["✓", "2713"],
            ),
            (
                "! LaTeX Error: File `siunitx.sty' not found.\nl.4 x",
                "file-not-found",
                vec!["siunitx.sty"],
            ),
            (
                "! LaTeX Error: Option clash for package xcolor.\nl.4 x",
                "option-clash",
                vec!["xcolor"],
            ),
            ("! Emergency stop.\nl.4 x", "job-aborted", vec![]),
            (
                "! LaTeX Error: Too many unprocessed floats.\nl.4 x",
                "too-many-floats",
                vec![],
            ),
            (
                "LaTeX Warning: Reference `fig:a' on page 2 undefined on input line 7.",
                "undefined-reference",
                vec!["fig:a"],
            ),
            (
                "Package natbib Warning: Citation `knuth' on page 1 undefined on input line 9.",
                "undefined-citation",
                vec!["knuth"],
            ),
            (
                "LaTeX Warning: Label `eq:1' multiply defined.",
                "multiply-defined-label",
                vec!["eq:1"],
            ),
            (
                "LaTeX Warning: Label(s) may have changed. Rerun to get cross-references right.",
                "rerun",
                vec![],
            ),
            (
                "LaTeX Font Warning: Font shape `OT1/cmr/m/n' undefined",
                "font-shape",
                vec!["OT1/cmr/m/n"],
            ),
            (
                "Missing character: There is no ä in font cmr10!",
                "unicode-char",
                vec!["ä", "cmr10"],
            ),
        ];
        for (log, kind, args) in cases {
            let m = first(log);
            assert_eq!(m.kind.as_deref(), Some(kind), "Log: {log}");
            let expected: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            assert_eq!(m.args, expected, "Log: {log}");
        }
    }

    #[test]
    fn unknown_message_has_no_kind() {
        let m = first("! Dimension too large.\nl.4 x");
        assert_eq!(m.kind, None);
        assert!(m.args.is_empty());
    }

    #[test]
    fn undefined_command_takes_command_before_the_error_point() {
        let m = first("! Undefined control sequence.\nl.7 Text \\textbf{a} und \\foo\n   bar\n");
        assert_eq!(m.args, vec!["\\foo".to_string()]);
    }

    #[test]
    fn file_stack_assigns_package_errors_to_their_file() {
        let log = "(./dokument.tex (./praeambel.tex\n! Undefined control sequence.\nl.3 \\bar\n\n) \n! Undefined control sequence.\nl.9 \\foo\n\n)";
        let messages = parse_log(log);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].file.as_deref(), Some("praeambel.tex"));
        assert_eq!(messages[0].line, Some(3));
        assert_eq!(messages[1].file, None);
        assert_eq!(messages[1].line, Some(9));
    }

    #[test]
    fn parentheses_in_texts_do_not_move_the_stack() {
        let log = "(./dokument.tex\nPackage siunitx Info: Something (nested\n(siunitx)       more text) here.\nOverfull \\hbox (3.0pt too wide) in paragraph at lines 3--4\n(see the transcript file)\n! Missing $ inserted.\nl.5 x\n";
        let m = parse_log(log)
            .into_iter()
            .find(|m| m.kind.as_deref() == Some("missing-dollar"))
            .unwrap();
        assert_eq!(m.file, None);
    }

    #[test]
    fn parentheses_inside_error_context_are_ignored() {
        let log = "(./dokument.tex\n! Missing $ inserted.\nl.5 a (b\n    c) d)\n\n! Undefined control sequence.\nl.6 \\x\n";
        let messages = parse_log(log);
        assert_eq!(messages.len(), 2);
        assert!(messages.iter().all(|m| m.file.is_none()));
    }

    #[test]
    fn unbalanced_closing_makes_file_unsure() {
        let log = "(./dokument.tex)\n)\n! Undefined control sequence.\nl.5 \\x\n";
        let m = first(log);
        assert_eq!(m.file, None);
        assert!(!m.reliable);
        let mut messages = vec![m];
        locate_columns(&mut messages, "ab\n\n\n\n\\x", "ab\n\n\n\n\\x");
        assert_eq!(messages[0].column, None);
    }

    #[test]
    fn column_from_context() {
        let source = "a\nb\nc\nd\nText \\foo und mehr\n";
        let mut messages =
            parse_log("! Undefined control sequence.\nl.5 Text \\foo\n           und mehr\n");
        locate_columns(&mut messages, source, source);
        // Spalte zeigt auf den Anfang von \foo (1-basiert)
        assert_eq!(messages[0].column, Some(6));
        let mut other = parse_log("! Missing $ inserted.\nl.5 Text \\foo\n   und mehr\n");
        locate_columns(&mut other, source, source);
        assert_eq!(other[0].column, Some(10));
    }

    #[test]
    fn column_with_truncated_context() {
        let source = "1\n2\n3\n4\n5\n6\n0123456789 abcdefghij \\foo und\n";
        let mut messages = parse_log(
            "! Undefined control sequence.\nl.7 ...456789 abcdefghij \\foo\n           und\n",
        );
        locate_columns(&mut messages, source, source);
        let expected = "0123456789 abcdefghij ".chars().count() as u32 + 1;
        assert_eq!(messages[0].column, Some(expected));
    }

    #[test]
    fn column_corrects_prefix_in_line_one() {
        let user = "\\foo bar\n";
        let engine = "\\PREFIX{x}\\foo bar\n";
        let mut messages =
            parse_log("! Undefined control sequence.\nl.1 \\PREFIX{x}\\foo\n   bar\n");
        locate_columns(&mut messages, engine, user);
        assert_eq!(messages[0].column, Some(1));
    }

    #[test]
    fn column_is_empty_when_source_differs() {
        let mut messages = parse_log("! Undefined control sequence.\nl.1 \\foo\n");
        locate_columns(&mut messages, "ganz anders\n", "ganz anders\n");
        assert_eq!(messages[0].column, None);
        // Zeile außerhalb des Textes
        let mut far = parse_log("! Undefined control sequence.\nl.99 \\foo\n");
        locate_columns(&mut far, "x", "x");
        assert_eq!(far[0].column, None);
    }

    #[test]
    fn column_not_set_for_other_files() {
        let log = "(./praeambel.tex\n! Undefined control sequence.\nl.1 \\foo\n)";
        let mut messages = parse_log(log);
        assert_eq!(messages[0].file.as_deref(), Some("praeambel.tex"));
        locate_columns(&mut messages, "\\foo", "\\foo");
        assert_eq!(messages[0].column, None);
    }

    #[test]
    fn empty_and_garbage_logs_do_not_panic() {
        assert!(parse_log("").is_empty());
        let garbage: String = (0..5000u32)
            .map(|i| char::from_u32(0x20 + (i * 7919) % 0x2000).unwrap_or('x'))
            .collect();
        let _ = parse_log(&garbage);
        let _ = parse_log("))))((((\n! \nl.\nl.99999999999999999999 x\n(\n)");
        let mut messages = parse_log("! Missing $ inserted.\nl.2 ä€ö...\n");
        locate_columns(&mut messages, "", "");
        locate_columns(&mut messages, "ä", "a\näö€ ...");
    }

    #[test]
    fn huge_log_is_fast_and_bounded() {
        let mut log = String::new();
        for i in 0..100_000 {
            log.push_str(&format!(
                "(./f{i}.tex\n! Undefined control sequence.\nl.{i} \\x\n\n)\nLaTeX Warning: Reference `a{i}' on page 1 undefined on input line 3.\n"
            ));
        }
        let started = std::time::Instant::now();
        let messages = parse_log(&log);
        assert!(messages.len() <= MAX_MESSAGES);
        assert!(started.elapsed().as_millis() < 2000);
    }

    #[test]
    fn grouping_merges_same_kind_and_args() {
        let log = "LaTeX Warning: Reference `a' on page 1 undefined on input line 3.\n\nLaTeX Warning: Reference `a' on page 2 undefined on input line 9.\n\nLaTeX Warning: Reference `b' on page 2 undefined on input line 9.\n";
        let messages = parse_log(log);
        assert_eq!(group(&messages), vec![(0, 2), (2, 1)]);
    }
}
