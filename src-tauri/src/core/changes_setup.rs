//! Paket `changes` (Änderungen nachverfolgen) in der Präambel: Ladezeilen, unter welchen Namen die
//! Befehle stehen (`\added` oder `\chadded` …), Rückfall-Aliasse (`\providecommand{\chadded}{\added}`)
//! und Autorendefinitionen – für die erzeugte Präambel, fremde Präambeln und Teildateien.
//!
//! Aus `preamble.rs` ausgelagert (Review R2_M6-Nachprüfung M-1/N-1); `preamble` exportiert die Namen
//! weiter, bestehende Aufrufe (`preamble::changes_names` …) bleiben gültig.

use super::escape::escape_latex;
use super::preamble::{strip_comments, Usage};
use super::settings::DocumentSettings;
use std::collections::BTreeSet;

/// Ladezeile für das Paket `changes` (mit `final`, wenn das PDF nur die Endfassung zeigen soll).
/// `commandnameprefix=ifneeded`: Befehle, die schon jemand definiert (z. B. `\comment` durch andere
/// Pakete), heißen dann `\chcomment` usw. statt mit „Command … is already defined“ abzubrechen –
/// `\added`/`\deleted`/`\replaced` sind in der erzeugten Präambel sonst nirgends definiert.
/// `always` (fremde Präambel mit eigenem `\added`/`\deleted`/`\replaced`): alle Befehle heißen
/// `\chadded` usw., die eigenen Makros bleiben unberührt.
/// `commentmarkup=margin`: Kommentare als Randnotiz – sonst lädt `changes` `todonotes` (und damit TikZ),
/// was fremde Dokumente mit eigenem `\todo`/`\missingfigure` bricht und das Kompilieren verlangsamt.
pub fn changes_package_line(settings: &DocumentSettings, always: bool) -> String {
    format!(
        "\\usepackage[{}]{{changes}}",
        changes_options(settings, always)
    )
}

/// Optionen für `changes` (siehe `changes_package_line`).
fn changes_options(settings: &DocumentSettings, always: bool) -> String {
    let prefix = if always { "always" } else { "ifneeded" };
    let mut options = Vec::new();
    if settings.review.markup == "final" {
        options.push("final".to_string());
    }
    options.push(format!("commandnameprefix={prefix}"));
    options.push("commentmarkup=margin".to_string());
    options.join(",")
}

/// Ladezeilen für eine fremde Präambel: Optionen über `\PassOptionsToPackage`, dann `\usepackage{changes}`
/// ohne Optionen – lädt ein anderes Paket `changes` schon (für VisuTeX unsichtbar), gibt es so keinen
/// „Option clash“.
/// Mit `always` zusätzlich `\providecommand{\chadded}{\added}` usw.: Hat z. B. `\input{makros}` das
/// Paket schon ohne Präfix geladen, wirken die übergebenen Optionen nicht mehr und `\chadded` fehlte
/// sonst (Review M6 H-1). Hat `changes` die Befehle mit Präfix angelegt, ändern die Zeilen nichts.
pub fn changes_package_lines_for_custom(settings: &DocumentSettings, always: bool) -> Vec<String> {
    let mut lines = vec![
        format!(
            "\\PassOptionsToPackage{{{}}}{{changes}}",
            changes_options(settings, always)
        ),
        "\\usepackage{changes}".to_string(),
    ];
    if always {
        lines.extend(CHANGES_COMMANDS.iter().map(|base| alias_line(base)));
    }
    lines
}

/// Rückfallzeile `\providecommand{\chadded}{\added}`: legt `changes` den Befehl mit Präfix an, ändert sie
/// nichts; sonst ist `\chadded` ein anderer Name für `\added` des Pakets.
pub fn alias_line(base: &str) -> String {
    format!("\\providecommand{{\\ch{base}}}{{\\{base}}}")
}

/// Grundnamen der `changes`-Befehle, die VisuTeX schreibt und liest.
pub const CHANGES_COMMANDS: [&str; 3] = ["added", "deleted", "replaced"];

/// Unter welchen Namen die `changes`-Befehle Änderungen sind. `prefixed` bestimmt den Namen, den
/// VisuTeX schreibt (und liest); `aliased` = zusätzlich gilt auch der andere Name (die Präambel enthält
/// den Rückfall `\providecommand{\chadded}{\added}`, beide Namen meinen dann das Paket).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChangesNames {
    /// Je Eintrag von `CHANGES_COMMANDS`: `true` = Name mit `ch`-Präfix.
    pub prefixed: [bool; 3],
    /// Je Eintrag: auch der jeweils andere Name ist eine Änderung (nur beim Lesen).
    pub aliased: [bool; 3],
}

impl ChangesNames {
    pub const ALL_PREFIXED: ChangesNames = ChangesNames {
        prefixed: [true; 3],
        aliased: [false; 3],
    };

    /// Befehlsname ohne Backslash für einen Grundnamen (`added` → `added` oder `chadded`).
    pub fn command(&self, base: &str) -> String {
        match CHANGES_COMMANDS.iter().position(|name| *name == base) {
            Some(index) if self.prefixed[index] => format!("ch{base}"),
            _ => base.to_string(),
        }
    }

    /// Grundname (`added` …) zu einem Befehlsnamen im Dokument, wenn er hier eine Änderung bedeutet.
    pub fn base_of(&self, name: &str) -> Option<&'static str> {
        CHANGES_COMMANDS
            .iter()
            .enumerate()
            .find(|(index, base)| {
                let prefixed = name.strip_prefix("ch") == Some(**base);
                let plain = name == **base;
                if self.aliased[*index] {
                    prefixed || plain
                } else if self.prefixed[*index] {
                    prefixed
                } else {
                    plain
                }
            })
            .map(|(_, base)| *base)
    }
}

/// Paketoption `commandnameprefix` von `changes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefixMode {
    /// Standard: Befehle ohne Präfix (`\added`).
    None,
    /// Alle Befehle mit Präfix (`\chadded`).
    Always,
    /// Präfix nur für vorher schon definierte Befehle.
    IfNeeded,
}

/// Wie eine Präambel das Paket `changes` lädt (nur der sichtbare Text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangesLoad {
    pub mode: PrefixMode,
    /// Je Eintrag von `CHANGES_COMMANDS`: vor dem Laden sichtbar definiert (`\newcommand` …).
    pub defined_before: [bool; 3],
    /// Vor dem Laden werden Dateien eingelesen (`\input`, `\include`, `\import` …) – deren Definitionen
    /// sind unsichtbar (Review-Nachprüfung N-1).
    pub reads_files_before: bool,
    /// Je Eintrag: Rückfallzeile `\providecommand{\chX}{\X}` steht in der Präambel.
    pub aliases: [bool; 3],
}

impl ChangesLoad {
    /// Gibt es `\chX` sicher (ohne Rückfallzeile)? `always` immer; `ifneeded` nur, wenn `\X` vorher
    /// sichtbar definiert war.
    fn prefixed_guaranteed(&self, index: usize) -> bool {
        match self.mode {
            PrefixMode::Always => true,
            PrefixMode::IfNeeded => self.defined_before[index],
            PrefixMode::None => false,
        }
    }
}

/// Steht `\name` (gefolgt von einem Nicht-Buchstaben oder dem Ende) im Text?
pub fn has_command(text: &str, name: &str) -> bool {
    let needle = format!("\\{name}");
    text.match_indices(&needle).any(|(index, _)| {
        text[index + needle.len()..]
            .chars()
            .next()
            .is_none_or(|next| !next.is_ascii_alphabetic() && next != '@')
    })
}

/// Befehle, mit denen eine Präambel weitere Dateien einliest (Definitionen dort sind unsichtbar).
const FILE_COMMANDS: [&str; 6] = [
    "input",
    "include",
    "InputIfFileExists",
    "import",
    "subimport",
    "subfile",
];

/// Liest die Präambel weitere Dateien ein (`\input{makros}` …)? Was dort steht, sieht VisuTeX nicht.
pub fn reads_files(preamble: &str) -> bool {
    let text = strip_comments(preamble);
    FILE_COMMANDS
        .iter()
        .any(|command| has_command(&text, command))
}

/// Lädt die Präambel `changes` (sichtbar)? Dann wie (Option, vorher definierte Befehle, Rückfallzeilen).
pub fn changes_load(preamble: &str) -> Option<ChangesLoad> {
    let text = strip_comments(preamble);
    let mut found: Option<(usize, String)> = None;
    for command in ["\\usepackage", "\\RequirePackage"] {
        let mut offset = 0;
        while let Some(index) = text[offset..].find(command) {
            let start = offset + index;
            offset = start + command.len();
            let rest = &text[offset..];
            let mut cursor = rest.trim_start();
            let mut options = String::new();
            if cursor.starts_with('[') {
                match super::import::read_group(cursor, 0, b'[', b']') {
                    Some((value, end)) => {
                        options = value.to_string();
                        cursor = cursor[end..].trim_start();
                    }
                    None => break,
                }
            }
            let Some(inner) = cursor.strip_prefix('{') else {
                continue;
            };
            let Some(end) = inner.find('}') else {
                continue;
            };
            if inner[..end].split(',').any(|name| name.trim() == "changes")
                && found.as_ref().is_none_or(|(position, _)| start < *position)
            {
                found = Some((start, options));
            }
        }
    }
    let (position, mut options) = found?;
    // Vorher per `\PassOptionsToPackage{…}{changes}` übergebene Optionen zählen mit.
    let command = "\\PassOptionsToPackage";
    let mut offset = 0;
    while let Some(index) = text[offset..position].find(command) {
        offset += index + command.len();
        let cursor = text[offset..].trim_start();
        let Some((passed, end)) = super::import::read_group(cursor, 0, b'{', b'}') else {
            continue;
        };
        let names = cursor[end..].trim_start();
        if let Some((names, _)) = super::import::read_group(names, 0, b'{', b'}') {
            if names.split(',').any(|name| name.trim() == "changes") {
                options = format!("{passed},{options}");
            }
        }
    }
    let mode = options
        .split(',')
        .filter_map(|option| option.split_once('='))
        .filter(|(key, _)| key.trim() == "commandnameprefix")
        .map(|(_, value)| value.trim().to_string())
        .last()
        .unwrap_or_default();
    let mode = match mode.as_str() {
        "always" => PrefixMode::Always,
        "ifneeded" => PrefixMode::IfNeeded,
        _ => PrefixMode::None,
    };
    let before = &text[..position];
    let defined = super::signatures::collect(before);
    let mut load = ChangesLoad {
        mode,
        defined_before: [false; 3],
        reads_files_before: FILE_COMMANDS
            .iter()
            .any(|command| has_command(before, command)),
        aliases: [false; 3],
    };
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    for (index, base) in CHANGES_COMMANDS.iter().enumerate() {
        load.defined_before[index] = defined.iter().any(|signature| {
            signature.kind == super::signatures::SignatureKind::Command && signature.name == *base
        });
        load.aliases[index] = compact.contains(&alias_line(base));
    }
    Some(load)
}

/// Lädt die Präambel `changes`? Dann die Befehlsnamen, unter denen das Paket seine Befehle anlegt
/// (`commandnameprefix=always` → alle mit `ch`; `ifneeded` → nur die vorher schon definierten;
/// sonst ohne Präfix). `None` = Paket nicht geladen.
///
/// `ifneeded` nach eingelesenen Dateien (`\input{makros}` …): ob `\added` dort definiert ist, ist
/// unbekannt – VisuTeX schreibt und liest dann nur `\chadded` (mit Rückfallzeile, siehe
/// `missing_alias_lines`); eigene `\added` bleiben Roh-LaTeX (Review-Nachprüfung N-1).
/// Steht eine Rückfallzeile in der Präambel, ist zusätzlich der andere Name eine Änderung.
pub fn changes_names(preamble: &str) -> Option<ChangesNames> {
    let load = changes_load(preamble)?;
    let mut names = ChangesNames::default();
    for index in 0..CHANGES_COMMANDS.len() {
        names.prefixed[index] = match load.mode {
            PrefixMode::Always => true,
            PrefixMode::IfNeeded => load.defined_before[index] || load.reads_files_before,
            PrefixMode::None => false,
        };
        // Nur ohne Präfix: nach `\input{makros}` bleibt ein eigenes `\added` auch mit Rückfallzeile
        // Roh-LaTeX (dort weiß niemand, ob es das Paket meint).
        names.aliased[index] =
            !names.prefixed[index] && !load.prefixed_guaranteed(index) && load.aliases[index];
    }
    Some(names)
}

/// Rückfallzeilen, die eine Präambel mit sichtbar geladenem `changes` für `body` braucht: Benutzt der
/// Körper `\chadded` (VisuTeX-Schreibweise in Teildateien und nach `\input{makros}`, N-1/M-2), das
/// Paket legt aber `\added` an, fehlte `\chadded` sonst. Ohne sichtbares `changes` leer (dafür sorgen
/// `changes_package_lines_for_custom`).
pub fn missing_alias_lines(preamble: &str, body: &str) -> Vec<String> {
    let Some(load) = changes_load(preamble) else {
        return Vec::new();
    };
    CHANGES_COMMANDS
        .iter()
        .enumerate()
        .filter(|(index, base)| {
            !load.prefixed_guaranteed(*index)
                && !load.aliases[*index]
                && has_command(body, &format!("ch{base}"))
        })
        .map(|(_, base)| alias_line(base))
        .collect()
}

/// `\definechangesauthor`-Zeilen für verwendete Kürzel, die nicht in `defined` stehen
/// (ein in `changes` nicht definiertes Kürzel bricht das Kompilieren ab).
///
/// `guarded` (fremde Präambeln): Die Zeile greift nur, wenn das Kürzel noch nicht definiert ist –
/// steht `\definechangesauthor{AB}` z. B. in `\input{makros}` (für VisuTeX unsichtbar), bräche eine
/// zweite Definition mit „Command \c@Changes@addedCountAB already defined“ ab (Review-Nachprüfung M-1).
pub fn author_definitions(
    settings: &DocumentSettings,
    usage: &Usage,
    defined: &BTreeSet<String>,
    guarded: bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    for id in &usage.changes_authors {
        if defined.contains(id) || !super::settings::is_review_author_id(id) {
            continue;
        }
        let author = settings
            .review
            .authors
            .iter()
            .find(|author| author.id == *id);
        let mut options = Vec::new();
        if let Some(author) = author {
            if !author.name.trim().is_empty() {
                options.push(format!("name={{{}}}", escape_latex(author.name.trim())));
            }
            if super::settings::is_review_color(&author.color) {
                options.push(format!("color={}", author.color));
            }
        }
        let definition = if options.is_empty() {
            format!("\\definechangesauthor{{{id}}}")
        } else {
            format!("\\definechangesauthor[{}]{{{id}}}", options.join(", "))
        };
        if guarded {
            lines.push(format!(
                "\\ifcsname c@Changes@addedCount{id}\\endcsname\\else{definition}\\fi"
            ));
        } else {
            lines.push(definition);
        }
    }
    lines
}

/// Kürzel aus `\definechangesauthor[…]{XY}` einer Präambel (ohne Kommentare).
pub fn defined_changes_authors(preamble: &str) -> BTreeSet<String> {
    let text = strip_comments(preamble);
    let mut authors = BTreeSet::new();
    let mut rest = text.as_str();
    let command = "\\definechangesauthor";
    while let Some(index) = rest.find(command) {
        rest = &rest[index + command.len()..];
        let mut cursor = rest.trim_start();
        if cursor.starts_with('[') {
            match super::import::read_group(cursor, 0, b'[', b']') {
                Some((_, end)) => cursor = cursor[end..].trim_start(),
                None => break,
            }
        }
        if let Some(inner) = cursor.strip_prefix('{') {
            if let Some(end) = inner.find('}') {
                authors.insert(inner[..end].trim().to_string());
            }
        }
    }
    authors
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review H1/N12: Namen der `changes`-Befehle aus Paketoption und eigenen Definitionen.
    #[test]
    fn changes_names_follow_prefix_option_and_own_definitions() {
        let plain = ChangesNames::default();
        assert_eq!(changes_names("\\documentclass{article}"), None);
        assert_eq!(
            changes_names("\\documentclass{article}\n\\usepackage{changes}"),
            Some(plain)
        );
        assert_eq!(
            changes_names("\\usepackage[commandnameprefix=none]{changes}"),
            Some(plain)
        );
        let always = changes_names("\\usepackage[final, commandnameprefix = always]{changes}")
            .expect("geladen");
        assert_eq!(always, ChangesNames::ALL_PREFIXED);
        assert_eq!(always.command("added"), "chadded");
        assert_eq!(always.base_of("chreplaced"), Some("replaced"));
        assert_eq!(always.base_of("added"), None);
        // ifneeded: nur die vorher definierten Befehle bekommen das Präfix
        let ifneeded = changes_names(
            "\\newcommand{\\added}[1]{#1}\n\\RequirePackage[commandnameprefix=ifneeded]{changes}\n\\newcommand{\\deleted}[1]{}",
        )
        .expect("geladen");
        assert_eq!(ifneeded.prefixed, [true, false, false]);
        assert_eq!(ifneeded.base_of("chadded"), Some("added"));
        assert_eq!(ifneeded.base_of("deleted"), Some("deleted"));
        assert_eq!(ifneeded.base_of("added"), None);
        // Auskommentierte Ladezeile zählt nicht
        assert_eq!(changes_names("% \\usepackage{changes}"), None);
        assert_eq!(
            changes_package_line(&DocumentSettings::default(), true),
            "\\usepackage[commandnameprefix=always,commentmarkup=margin]{changes}"
        );
        // Optionen über \PassOptionsToPackage (ergänzte Zeilen in fremden Präambeln) zählen mit
        let passed =
            changes_package_lines_for_custom(&DocumentSettings::default(), true).join("\n");
        assert_eq!(
            changes_names(&format!("\\documentclass{{article}}\n{passed}")),
            Some(ChangesNames::ALL_PREFIXED)
        );
        // Review M6 H-1: Rückfall, falls `\input{makros}` das Paket schon ohne Präfix geladen hat
        assert!(passed.ends_with(
            "\\providecommand{\\chadded}{\\added}\n\\providecommand{\\chdeleted}{\\deleted}\n\\providecommand{\\chreplaced}{\\replaced}"
        ));
        assert!(
            !changes_package_lines_for_custom(&DocumentSettings::default(), false)
                .join("\n")
                .contains("providecommand"),
            "ohne Präfix keine Rückfallzeilen"
        );
        assert_eq!(
            changes_names("\\PassOptionsToPackage{commandnameprefix=always}{changes}\n\\usepackage[commandnameprefix=none]{changes}"),
            Some(plain),
            "Optionen der Ladezeile gelten zuletzt"
        );
    }

    /// Review-Nachprüfung N-1: `ifneeded` nach `\input{makros}` – `\added` kann dort definiert sein,
    /// VisuTeX schreibt und liest nur `\chadded`, mit Rückfallzeile. Steht die Rückfallzeile schon da,
    /// fehlt nichts mehr.
    #[test]
    fn ifneeded_after_input_uses_prefix_and_alias() {
        let preamble =
            "\\documentclass{article}\n\\input{makros}\n\\usepackage[commandnameprefix=ifneeded]{changes}\n";
        let names = changes_names(preamble).expect("geladen");
        assert_eq!(names, ChangesNames::ALL_PREFIXED);
        assert_eq!(names.command("added"), "chadded");
        assert_eq!(
            names.base_of("added"),
            None,
            "eigenes \\added bleibt Roh-LaTeX"
        );
        let body = "Text \\chadded[id=AB]{neu} und \\chdeleted{alt}.";
        assert_eq!(
            missing_alias_lines(preamble, body),
            vec![
                "\\providecommand{\\chadded}{\\added}".to_string(),
                "\\providecommand{\\chdeleted}{\\deleted}".to_string()
            ]
        );
        let completed = format!("{preamble}\\providecommand{{\\chadded}}{{\\added}}\n");
        assert_eq!(
            missing_alias_lines(&completed, body),
            vec!["\\providecommand{\\chdeleted}{\\deleted}".to_string()]
        );
        // `\includegraphics`/`\includeonly` lesen keine Präambel-Dateien
        assert!(
            !changes_load("\\includeonly{a}\n\\usepackage[commandnameprefix=ifneeded]{changes}")
                .expect("geladen")
                .reads_files_before
        );
        // Ohne eingelesene Dateien bleibt `ifneeded` wie bisher (erzeugte Präambel)
        let generated = "\\usepackage[commandnameprefix=ifneeded,commentmarkup=margin]{changes}";
        assert_eq!(changes_names(generated), Some(ChangesNames::default()));
        assert!(missing_alias_lines(generated, "\\added{x}").is_empty());
        assert_eq!(
            missing_alias_lines(generated, "\\chadded{x}"),
            vec!["\\providecommand{\\chadded}{\\added}".to_string()]
        );
        // `always` legt `\chadded` selbst an
        assert!(missing_alias_lines(
            "\\usepackage[commandnameprefix=always]{changes}",
            "\\chadded{x}"
        )
        .is_empty());
    }

    /// Mit Rückfallzeile meinen `\added` und `\chadded` beide das Paket (z. B. erzeugte Präambel einer
    /// Teildatei oder Hauptdokument mit `\usepackage{changes}`, das eine VisuTeX-Teildatei einbindet).
    #[test]
    fn alias_lines_make_both_names_changes() {
        let preamble = "\\usepackage{changes}\n\\providecommand{\\chadded}{\\added}\n";
        let names = changes_names(preamble).expect("geladen");
        assert_eq!(names.command("added"), "added");
        assert_eq!(names.base_of("added"), Some("added"));
        assert_eq!(names.base_of("chadded"), Some("added"));
        assert_eq!(names.base_of("chdeleted"), None);
        assert!(has_command("a \\chadded{x}", "chadded"));
        assert!(!has_command("a \\chaddedx{x}", "chadded"));
        assert!(has_command("\\input makros", "input"));
        assert!(!has_command("\\inputenc", "input"));
    }

    /// Review-Nachprüfung M-1: In fremden Präambeln greift die Autordefinition nur, wenn das Kürzel
    /// noch nicht (unsichtbar, z. B. in `\input{makros}`) definiert ist.
    #[test]
    fn guarded_author_definitions() {
        let settings = DocumentSettings::default().with_patch(&serde_json::json!({
            "review": { "authors": [{ "id": "AB", "name": "Anna", "color": "orange" }] }
        }));
        let mut usage = Usage::default();
        usage.changes_authors.insert("AB".into());
        usage.changes_authors.insert("XY".into());
        let plain = author_definitions(&settings, &usage, &BTreeSet::new(), false);
        assert_eq!(
            plain,
            vec![
                "\\definechangesauthor[name={Anna}, color=orange]{AB}".to_string(),
                "\\definechangesauthor{XY}".to_string()
            ]
        );
        let guarded = author_definitions(&settings, &usage, &BTreeSet::new(), true);
        assert_eq!(
            guarded[0],
            "\\ifcsname c@Changes@addedCountAB\\endcsname\\else\\definechangesauthor[name={Anna}, color=orange]{AB}\\fi"
        );
        // Beim Wiederöffnen gilt das Kürzel als definiert (keine dritte Zeile)
        assert_eq!(
            defined_changes_authors(&guarded.join("\n")),
            ["AB".to_string(), "XY".to_string()].into_iter().collect()
        );
    }
}
