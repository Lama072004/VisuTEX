//! Präambel teilen (R3-2): fester Teil (wird einmal zu einem TeX-Format vorkompiliert) und
//! dynamischer Rest (bleibt im Dokument).
//!
//! Rein und ohne Dateizugriffe. Der feste Teil reicht von `\documentclass` bis vor die erste
//! „unsichere“ Zeile – eine Zeile, deren Ergebnis von Dateien, Uhrzeit, Schriftmaßen oder
//! Schriftauswahl abhängt und deshalb nicht in ein Format eingefroren werden darf
//! (`\setmainfont`, `\input`, `\settowidth`, `unicode-math` …). Der Schnitt liegt immer an einem
//! Zeilenanfang mit ausgeglichenen Klammern, `\makeatletter`/`\makeatother` und Umgebungen.
//!
//! Die Zeilennummern bleiben erhalten: [`PreambleSplit::stripped`] ersetzt den festen Teil durch
//! Leerzeilen (SyncTeX und Fehlermeldungen zeigen weiter auf die richtigen Zeilen).

/// Ergebnis der Teilung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreambleSplit {
    /// Fester Teil (endet mit Zeilenumbruch), `fixed + rest == latex`.
    pub fixed: String,
    /// Alles ab dem Schnitt: dynamischer Teil der Präambel und der Dokumentkörper.
    pub rest: String,
    /// Anzahl Zeilen des festen Teils.
    pub fixed_lines: usize,
}

impl PreambleSplit {
    /// Dokument ohne den festen Teil; Leerzeilen halten die Zeilennummern.
    pub fn stripped(&self) -> String {
        let mut text = String::with_capacity(self.fixed_lines + self.rest.len());
        for _ in 0..self.fixed_lines {
            text.push('\n');
        }
        text.push_str(&self.rest);
        text
    }
}

/// Befehle, deren Wirkung nicht in ein Format eingefroren werden darf.
const UNSAFE_COMMANDS: &[&str] = &[
    // Schriftwahl und Schriftmaße (native Schriften lassen sich nicht in ein Format schreiben,
    // gemessene Breiten würden mit der Ersatzschrift berechnet)
    "setmainfont",
    "setsansfont",
    "setmonofont",
    "newfontfamily",
    "newfontface",
    "setmathfont",
    "babelfont",
    "babelprovide",
    "DeclareFixedFont",
    "font",
    "newfontscript",
    "setCJKmainfont",
    "setCJKsansfont",
    "setCJKmonofont",
    "setCJKfamilyfont",
    "setmainlanguage",
    "setotherlanguage",
    "setotherlanguages",
    "settowidth",
    "settoheight",
    "settodepth",
    "setbox",
    "sbox",
    "savebox",
    "widthof",
    "heightof",
    "depthof",
    "totalheightof",
    "includegraphics",
    // Dateizugriffe
    "input",
    "include",
    "includeonly",
    "InputIfFileExists",
    "IfFileExists",
    "openin",
    "openout",
    "read",
    "readline",
    "write",
    "immediate",
    "DocumentMetadata",
    "directlua",
    "luaexec",
    // Zustand, der sich zwischen den Läufen ändert
    "year",
    "month",
    "day",
    "time",
    "catcode",
];

/// Pakete, die beim Laden native Schriften öffnen oder sonst nicht formatfähig sind.
const UNSAFE_PACKAGES: &[&str] = &[
    "unicode-math",
    "polyglossia",
    "xeCJK",
    "luatexja",
    "fontawesome",
    "fontawesome5",
    "fontawesome6",
    "mathspec",
    "xltxtra",
    "xunicode",
    "luacode",
    "pythontex",
    "minted",
    "svg",
    "import",
    "subfiles",
    "currfile",
    "catchfile",
    "filecontents",
    "datatool",
    "gitinfo2",
];

/// Teil einer Zeile vor dem ersten nicht maskierten `%`.
fn code_part(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            b'%' => return &line[..index],
            _ => index += 1,
        }
    }
    line
}

/// Steuerwort-Namen einer Zeile (`\foo` → `foo`; Steuersymbole werden übersprungen).
fn control_words(code: &str) -> Vec<&str> {
    let bytes = code.as_bytes();
    let mut words = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' {
            let start = index + 1;
            let mut end = start;
            while end < bytes.len() && (bytes[end].is_ascii_alphabetic() || bytes[end] == b'@') {
                end += 1;
            }
            if end > start {
                words.push(&code[start..end]);
                index = end;
            } else {
                index = start + 1;
            }
        } else {
            index += 1;
        }
    }
    words
}

/// Namen aus `\usepackage[opt]{a,b}` / `\RequirePackage` / `\documentclass` (alle Gruppen der Zeile).
fn package_names(code: &str) -> Vec<String> {
    let mut names = Vec::new();
    for command in ["usepackage", "RequirePackage", "documentclass"] {
        let marker = format!("\\{command}");
        let mut rest = code;
        while let Some(at) = rest.find(&marker) {
            let after = &rest[at + marker.len()..];
            rest = after;
            if after.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            let mut tail = after.trim_start();
            if tail.starts_with('[') {
                match tail.find(']') {
                    Some(end) => tail = tail[end + 1..].trim_start(),
                    None => continue,
                }
            }
            if let Some(group) = tail.strip_prefix('{') {
                if let Some(end) = group.find('}') {
                    for name in group[..end].split(',') {
                        let name = name.trim();
                        if !name.is_empty() {
                            names.push(name.to_string());
                        }
                    }
                }
            }
        }
    }
    names
}

/// Ist diese Zeile nicht formatfähig?
fn is_unsafe_line(code: &str) -> bool {
    let words = control_words(code);
    if words.iter().any(|word| UNSAFE_COMMANDS.contains(word)) {
        return true;
    }
    // `\edef` mit dem Datum würde das heutige Datum einfrieren
    let expands_now = words
        .iter()
        .any(|word| matches!(*word, "edef" | "xdef" | "protected@edef" | "protected@xdef"));
    if expands_now && words.contains(&"today") {
        return true;
    }
    if code.contains("\\begin{filecontents") || code.contains("\\begin{verbatim") {
        return true;
    }
    package_names(code)
        .iter()
        .any(|name| UNSAFE_PACKAGES.contains(&name.as_str()))
}

#[derive(Default)]
struct Balance {
    braces: i64,
    environments: i64,
    at_letter: bool,
    class_seen: bool,
    packages: usize,
}

impl Balance {
    fn is_balanced(&self) -> bool {
        self.braces == 0 && self.environments == 0 && !self.at_letter && self.class_seen
    }

    fn feed(&mut self, code: &str) {
        let bytes = code.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                b'\\' => index += 2,
                b'{' => {
                    self.braces += 1;
                    index += 1;
                }
                b'}' => {
                    self.braces -= 1;
                    index += 1;
                }
                _ => index += 1,
            }
        }
        for word in control_words(code) {
            match word {
                "makeatletter" => self.at_letter = true,
                "makeatother" => self.at_letter = false,
                "documentclass" => self.class_seen = true,
                "usepackage" | "RequirePackage" => self.packages += 1,
                "begin" => self.environments += 1,
                "end" => self.environments -= 1,
                _ => {}
            }
        }
    }
}

/// Zeile, in der `\begin{document}` steht (außerhalb von Kommentaren).
fn begin_document_line(lines: &[&str]) -> Option<usize> {
    lines
        .iter()
        .position(|line| code_part(line).contains("\\begin{document}"))
}

/// Teilt ein vollständiges Dokument. `None`, wenn es sich nicht lohnt oder nicht möglich ist
/// (kein `\begin{document}`, keine Dokumentklasse im festen Teil, kein einziges Paket).
pub fn split_preamble(latex: &str) -> Option<PreambleSplit> {
    let lines: Vec<&str> = latex.split_inclusive('\n').collect();
    let doc_line = begin_document_line(&lines)?;
    let mut state = Balance::default();
    let mut best: Option<usize> = None; // Zeilenindex des Schnitts
    for (index, line) in lines.iter().enumerate().take(doc_line) {
        let code = code_part(line);
        if state.is_balanced() && state.packages > 0 {
            best = Some(index);
        }
        if is_unsafe_line(code) {
            break;
        }
        state.feed(code);
        if index + 1 == doc_line && state.is_balanced() && state.packages > 0 {
            best = Some(doc_line);
        }
    }
    let cut = best?;
    let mut fixed = String::new();
    for line in &lines[..cut] {
        fixed.push_str(line);
    }
    // Der feste Teil muss mit Zeilenumbruch enden (sonst klebt der Rest an der letzten Zeile).
    if !fixed.ends_with('\n') {
        return None;
    }
    let rest: String = lines[cut..].concat();
    Some(PreambleSplit {
        fixed,
        rest,
        fixed_lines: cut,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(preamble: &str) -> String {
        format!("{preamble}\\begin{{document}}\nText\n\\end{{document}}\n")
    }

    #[test]
    fn splits_before_font_selection() {
        let latex = doc("\\documentclass{scrreprt}\n\\usepackage{fontspec}\n\\usepackage{amsmath}\n\\setmainfont{Foo}\n\\usepackage{xcolor}\n");
        let split = split_preamble(&latex).expect("Schnitt");
        assert_eq!(split.fixed_lines, 3);
        assert!(split.fixed.ends_with("\\usepackage{amsmath}\n"));
        assert!(split.rest.starts_with("\\setmainfont{Foo}"));
        assert_eq!(format!("{}{}", split.fixed, split.rest), latex);
        let stripped = split.stripped();
        assert!(stripped.starts_with("\n\n\n\\setmainfont"));
        assert_eq!(stripped.lines().count(), latex.lines().count());
    }

    #[test]
    fn whole_preamble_fixed_when_everything_is_safe() {
        let latex = doc("\\documentclass{article}\n\\usepackage{amsmath}\n% Kommentar\n");
        let split = split_preamble(&latex).expect("Schnitt");
        assert_eq!(split.fixed_lines, 3);
        assert!(split.rest.starts_with("\\begin{document}"));
    }

    #[test]
    fn nothing_to_gain_without_packages_or_class() {
        assert!(split_preamble(&doc("\\documentclass{article}\n")).is_none());
        assert!(split_preamble(&doc("\\usepackage{amsmath}\n")).is_none());
        assert!(split_preamble("kein Dokument\n").is_none());
        // \setmainfont vor jedem Paket
        let latex = doc("\\documentclass{article}\n\\setmainfont{X}\n\\usepackage{amsmath}\n");
        assert!(split_preamble(&latex).is_none());
    }

    #[test]
    fn cuts_before_unbalanced_construct() {
        let latex = doc("\\documentclass{article}\n\\usepackage{amsmath}\n\\newcommand{\\a}{\n  \\input{x}\n}\n\\usepackage{xcolor}\n");
        let split = split_preamble(&latex).expect("Schnitt");
        // \input steht in einer offenen Klammer → Schnitt davor, vor `\newcommand`
        assert_eq!(split.fixed_lines, 2);
        assert!(split.rest.starts_with("\\newcommand{\\a}{"));
    }

    #[test]
    fn makeatletter_blocks_cut_until_closed() {
        let latex = doc("\\documentclass{article}\n\\usepackage{amsmath}\n\\makeatletter\n\\def\\x{1}\n\\makeatother\n\\usepackage{a}\n\\input{b}\n");
        let split = split_preamble(&latex).expect("Schnitt");
        assert_eq!(split.fixed_lines, 6);
        let latex = doc("\\documentclass{article}\n\\usepackage{amsmath}\n\\makeatletter\n\\input{b}\n\\makeatother\n");
        let split = split_preamble(&latex).expect("Schnitt");
        assert_eq!(split.fixed_lines, 2);
    }

    #[test]
    fn unsafe_commands_and_packages_are_detected() {
        for line in [
            "\\setmainfont{X}",
            "\\input{kopf}",
            "\\settowidth{\\a}{Text}",
            "\\usepackage{unicode-math}",
            "\\usepackage[a]{xcolor,polyglossia}",
            "\\newfontfamily\\a{B}",
            "\\edef\\d{\\today}",
            "\\IfFileExists{logo.png}{}{}",
            "\\DocumentMetadata{}",
        ] {
            assert!(is_unsafe_line(line), "{line}");
        }
        for line in [
            "\\usepackage{fontspec}",
            "\\usepackage[ngerman]{babel}",
            "\\newcommand{\\datum}{\\today}",
            "\\geometry{a4paper}",
            "% \\setmainfont{X}",
            "\\usepackage{inputenc}",
            "\\setlength{\\parindent}{0pt}",
            "\\hypersetup{pdftitle={Das Gelesene}}",
        ] {
            assert!(!is_unsafe_line(code_part(line)), "{line}");
        }
    }

    #[test]
    fn comments_do_not_trigger_or_break() {
        let latex = doc("\\documentclass{article}\n\\usepackage{amsmath} % \\input{x} {\n% \\setmainfont{A}\n\\usepackage{xcolor}\n");
        let split = split_preamble(&latex).expect("Schnitt");
        assert_eq!(split.fixed_lines, 4);
        // maskiertes Prozentzeichen ist kein Kommentar
        assert_eq!(code_part("a \\% b % c"), "a \\% b ");
    }

    #[test]
    fn begin_document_in_comment_is_ignored() {
        let latex = "\\documentclass{article}\n\\usepackage{a}\n% \\begin{document}\n\\usepackage{b}\n\\begin{document}\nx\n\\end{document}\n";
        let split = split_preamble(latex).expect("Schnitt");
        assert_eq!(split.fixed_lines, 4);
    }

    #[test]
    fn foreign_fixtures_split_consistently() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/fremd");
        let mut checked = 0;
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        fn collect(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        collect(&path, files);
                    } else if path.extension().is_some_and(|ext| ext == "tex") {
                        files.push(path);
                    }
                }
            }
        }
        collect(&dir, &mut files);
        for path in files {
            let latex = std::fs::read_to_string(&path).unwrap();
            if let Some(split) = split_preamble(&latex) {
                assert_eq!(
                    format!("{}{}", split.fixed, split.rest),
                    latex,
                    "{}",
                    path.display()
                );
                assert_eq!(
                    split.stripped().lines().count(),
                    latex.lines().count(),
                    "{}",
                    path.display()
                );
                assert!(split.fixed.contains("\\documentclass"));
                assert!(!split.fixed.contains("\\begin{document}"));
                checked += 1;
            }
        }
        assert!(checked >= 1, "keine Fixture teilbar");
    }
}
