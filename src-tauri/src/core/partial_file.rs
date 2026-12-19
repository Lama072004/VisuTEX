//! Teildateien ohne Präambel (Kapitel eines Projekts, allein geöffnet; Review-Nachprüfung M-2).
//!
//! Eine `.tex`-Datei ohne `\documentclass` und `\begin{document}` ist meist ein Kapitel, das ein
//! Hauptdokument mit `\input`/`\include` einbindet. VisuTeX zeigt und setzt sie mit einer erzeugten
//! Präambel (sonst ließe sie sich nicht kompilieren), **gespeichert wird aber nur der Inhalt** – sonst
//! wäre die Datei für `\input` unbrauchbar und die erzeugte Präambel deutete beim nächsten Öffnen eigene
//! Makros (`\added` aus `\input{makros}` des Hauptdokuments) als Änderungen.
//!
//! Änderungen schreibt der Export in Teildateien als `\chadded`/`\chdeleted`/`\chreplaced`
//! (`export::export_with_block_codes_mode`), das Lesen ohne Präambel erkennt nur diese Namen
//! (`import::changes_names`); eigene `\added` bleiben Roh-LaTeX.

use super::export::{self, ExportOptions, ExportResult};
use super::markers::same_latex;
use serde::Serialize;
use serde_json::Value;

/// Ist der Text eine Teildatei (Inhalt ohne Präambel)? Leere Dateien zählen nur, wenn sie ihr
/// Hauptdokument nennen (sonst wird daraus ein neues vollständiges Dokument).
pub fn is_partial_source(text: &str) -> bool {
    if super::preamble::strip_comments(text).trim().is_empty() {
        return text.contains("!TEX root") || text.contains("TeX-master");
    }
    export::split_document(text).is_none() && !declares_class(text)
}

/// Steht `\documentclass` als eigener Befehl am Zeilenanfang (nicht in Kommentaren oder Beispielcode)?
fn declares_class(text: &str) -> bool {
    let mut from = 0;
    while let Some(found) = export::find_in_code(text, "\\documentclass", from) {
        let line_start = text[..found].rfind('\n').map_or(0, |index| index + 1);
        if text[line_start..found].trim().is_empty() {
            return true;
        }
        from = found + 1;
    }
    false
}

/// Export einer Teildatei: vollständiges Dokument (erzeugte Präambel) für Vorschau und Setzen,
/// Änderungen mit Präfix. Den zu speichernden Inhalt liefert `file_text`.
pub fn export_partial(doc: &Value, options: &ExportOptions) -> ExportResult {
    export::export_with_block_codes_mode(doc, options, true).0
}

/// Zu speichernder Text einer Teildatei.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartialText {
    pub text: String,
    /// `false`: Die Präambel weicht von der erzeugten ab (in der Code-Ansicht eine eigene Präambel
    /// geschrieben) – dann wird das vollständige Dokument gespeichert, die Datei ist keine Teildatei
    /// mehr.
    pub partial: bool,
}

/// Inhalt zum Speichern: Aus einem vollständigen Dokument mit der erzeugten Präambel
/// `generated_preamble` wird der Körper (ohne Präambel, `\begin{document}`, `\end{document}`). Ein Text
/// ohne `\begin{document}` ist schon der Inhalt. Eine eigene (abweichende) Präambel oder Text nach
/// `\end{document}` bleiben erhalten.
pub fn file_text(latex: &str, generated_preamble: &str) -> PartialText {
    let Some((preamble, body, rest)) = export::split_document(latex) else {
        return PartialText {
            text: latex.to_string(),
            partial: true,
        };
    };
    if !same_latex(&preamble, generated_preamble) || !rest.trim().is_empty() {
        return PartialText {
            text: latex.to_string(),
            partial: false,
        };
    }
    // Der Export rahmt den Körper mit Leerzeilen ein (`\begin{document}\n\n…\n\n\end{document}`).
    let inner = body.strip_prefix('\n').unwrap_or(&body);
    let inner = inner.strip_prefix('\n').unwrap_or(inner);
    let mut text = inner.trim_end().to_string();
    text.push('\n');
    PartialText {
        text,
        partial: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_partial_sources() {
        assert!(is_partial_source("Kapiteltext mit \\added{x}.\n"));
        assert!(is_partial_source("% Kommentar\n\\section{A}\nText"));
        assert!(!is_partial_source(""));
        assert!(!is_partial_source("% nur Kommentar\n"));
        assert!(!is_partial_source(
            "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n"
        ));
        // Präambel ohne Körper (unvollständig): kein Kapitel
        assert!(!is_partial_source("\\documentclass{article}\n"));
        // Kapitel, das `\documentclass` nur als Beispiel zeigt
        assert!(is_partial_source(
            "So beginnt es: \\verb|\\documentclass|.\n\\begin{verbatim}\n\\documentclass{article}\n\\end{verbatim}\n"
        ));
        // Noch leeres Kapitel, das sein Hauptdokument nennt
        assert!(is_partial_source("% !TEX root = haupt.tex\n"));
    }

    #[test]
    fn file_text_strips_generated_preamble_only() {
        let generated = "\\documentclass{article}\n\\usepackage{changes}\n";
        let full = format!(
            "{generated}\\begin{{document}}\n\nText \\chadded{{neu}}.\n\n\\end{{document}}\n"
        );
        assert_eq!(
            file_text(&full, generated),
            PartialText {
                text: "Text \\chadded{neu}.\n".into(),
                partial: true
            }
        );
        // Schon der Inhalt: unverändert
        assert_eq!(
            file_text("Nur Inhalt", generated),
            PartialText {
                text: "Nur Inhalt".into(),
                partial: true
            }
        );
        // Eigene Präambel geschrieben: vollständiges Dokument bleibt
        let own = full.replace(
            "\\usepackage{changes}",
            "\\usepackage{changes}\n\\usepackage{xcolor}",
        );
        assert_eq!(
            file_text(&own, generated),
            PartialText {
                text: own.clone(),
                partial: false
            }
        );
    }
}
