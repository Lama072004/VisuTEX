//! Fremde Beamer-Dokumente im Folien-Editor öffnen (R9).
//!
//! Ein Beamer-Dokument wird in seine Folien (`\begin{frame}…\end{frame}`) zerlegt. Alles andere – die
//! Präambel, `\section`, `\maketitle`, Kommentare und Text zwischen den Folien – bleibt **wörtlich** erhalten:
//! ohne Änderung schreibt `deck_to_latex` genau den Originaltext zurück. Jede Folie ist dabei der Code ihres
//! Rahmens (`Slide::frame`); er wird im Folien-Editor als LaTeX bearbeitet (frei platzierte Elemente gibt es
//! in solchen Präsentationen nicht, ihr Layout bestimmt das Beamer-Thema der Datei).

use super::export::{find_in_code, split_document};
use super::import::read_group;
use super::slides::{BeamerSource, Slide, SlideDeck};

/// Wörtlicher Rahmen einer neuen Folie.
pub const NEW_FRAME: &str = "\\begin{frame}{Titel}\n  \n\\end{frame}";

/// Ist `source` ein Beamer-Dokument (`\documentclass[…]{beamer}`)?
pub fn is_beamer(source: &str) -> bool {
    let Some((preamble, _, _)) = split_document(source) else {
        return false;
    };
    let Some(start) = find_in_code(&preamble, "\\documentclass", 0) else {
        return false;
    };
    let after = preamble[start + "\\documentclass".len()..].trim_start();
    let after = if after.starts_with('[') {
        match after.find(']') {
            Some(end) => after[end + 1..].trim_start(),
            None => return false,
        }
    } else {
        after
    };
    after.starts_with("{beamer}")
}

/// Titel einer Folie: `\begin{frame}{Titel}` bzw. `\frametitle{Titel}` (zur Anzeige; der Rahmen bleibt unverändert).
pub fn frame_title(frame: &str) -> String {
    let body = frame.strip_prefix("\\begin{frame}").unwrap_or(frame);
    let mut rest = body;
    // Überlagerungsangabe <…> und Optionen […] überspringen
    loop {
        let trimmed = rest.trim_start_matches([' ', '\t']);
        if trimmed.starts_with('<') {
            match trimmed.find('>') {
                Some(end) => rest = &trimmed[end + 1..],
                None => break,
            }
        } else if trimmed.starts_with('[') {
            match read_group(trimmed, 0, b'[', b']') {
                Some((_, end)) => rest = &trimmed[end..],
                None => break,
            }
        } else {
            rest = trimmed;
            break;
        }
    }
    if rest.starts_with('{') {
        if let Some((title, _)) = read_group(rest, 0, b'{', b'}') {
            if !title.trim().is_empty() {
                return clean(title);
            }
        }
    }
    if let Some(at) = find_in_code(frame, "\\frametitle", 0) {
        let after = frame[at + "\\frametitle".len()..].trim_start();
        let after = if after.starts_with('[') {
            read_group(after, 0, b'[', b']')
                .map(|(_, end)| after[end..].trim_start())
                .unwrap_or(after)
        } else {
            after
        };
        if let Some((title, _)) = read_group(after, 0, b'{', b'}') {
            return clean(title);
        }
    }
    String::new()
}

/// Titel ohne Zeilenumbrüche und überflüssige Leerzeichen.
fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Wert von `\befehl{…}` in der Präambel (nur zur Anzeige).
fn preamble_value(preamble: &str, command: &str) -> String {
    let needle = format!("\\{command}");
    let mut from = 0;
    while let Some(at) = find_in_code(preamble, &needle, from) {
        from = at + needle.len();
        let after = preamble[from..].trim_start();
        let after = if after.starts_with('[') {
            match read_group(after, 0, b'[', b']') {
                Some((_, end)) => after[end..].trim_start(),
                None => continue,
            }
        } else {
            after
        };
        if let Some((value, _)) = read_group(after, 0, b'{', b'}') {
            return clean(value);
        }
    }
    String::new()
}

/// Beamer-Dokument → Präsentation (verlustfrei, siehe Modulbeschreibung). `source_dir`: Ordner der Datei
/// (relative Bilder und eingebundene Dateien beim Setzen).
pub fn import(source: &str, source_dir: &str) -> Result<SlideDeck, String> {
    if !is_beamer(source) {
        return Err("Das Dokument ist keine Beamer-Präsentation (\\documentclass{beamer}).".into());
    }
    let (before, body, after) = split_document(source)
        .ok_or_else(|| "Das Dokument hat kein \\begin{document} … \\end{document}.".to_string())?;
    let body_start = source.len() - after.len() - "\\end{document}".len() - body.len();
    let preamble = &source[..body_start];
    debug_assert!(preamble.len() >= before.len());
    let mut slides = Vec::new();
    let mut cursor = 0usize;
    let mut from = 0usize;
    while let Some(start) = find_in_code(&body, "\\begin{frame}", from) {
        let Some(end_at) = find_in_code(&body, "\\end{frame}", start) else {
            break;
        };
        let end = end_at + "\\end{frame}".len();
        let frame = &body[start..end];
        slides.push(Slide {
            id: format!("b{}", slides.len() + 1),
            before: body[cursor..start].to_string(),
            frame: frame.to_string(),
            ..Slide::default()
        });
        cursor = end;
        from = end;
    }
    if slides.is_empty() {
        return Err(
            "Die Präsentation enthält keine Folien (\\begin{frame} … \\end{frame}).".into(),
        );
    }
    let tail = format!("{}\\end{{document}}{}", &body[cursor..], after);
    let mut deck = SlideDeck {
        title: preamble_value(preamble, "title"),
        subtitle: preamble_value(preamble, "subtitle"),
        author: preamble_value(preamble, "author"),
        date: preamble_value(preamble, "date"),
        slides,
        ..SlideDeck::default()
    };
    if preamble.contains("aspectratio=43") || preamble.contains("aspectratio = 43") {
        deck.aspect = "4:3".into();
    }
    deck.language = if preamble.contains("{english}") || preamble.contains("{american}") {
        "english".into()
    } else {
        "ngerman".into()
    };
    deck.beamer = Some(BeamerSource {
        preamble: preamble.to_string(),
        tail,
        source_dir: source_dir.to_string(),
    });
    Ok(deck)
}

/// Präsentation eines Beamer-Dokuments → LaTeX: Präambel, je Folie der Text davor und der Rahmen, Rest.
/// Ausgeblendete Folien entfallen (ihr Text davor bleibt).
pub fn deck_to_latex(deck: &SlideDeck, source: &BeamerSource) -> String {
    let mut latex = source.preamble.clone();
    for slide in &deck.slides {
        latex.push_str(&slide.before);
        if !slide.hidden {
            latex.push_str(&slide.frame);
        }
    }
    latex.push_str(&source.tail);
    latex
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "% Kommentar\n\\documentclass[aspectratio=169,11pt]{beamer}\n\\usetheme{Madrid}\n\\usepackage[ngerman]{babel}\n\\title{Mein \\emph{Vortrag}}\n\\author{Ada}\n\\begin{document}\n\n\\begin{frame}\n  \\titlepage\n\\end{frame}\n\n\\section{Einleitung}\n% \\begin{frame}{Auskommentiert}\\end{frame}\n\\begin{frame}[fragile]{Erste Folie}\n  \\begin{itemize}\n    \\item Eins\n    \\item<2-> Zwei\n  \\end{itemize}\n\\end{frame}\n\\begin{frame}<1>[t]\n  \\frametitle{Zweite \\textbf{Folie}}\n  Text\n\\end{frame}\n\n\\end{document}\n";

    #[test]
    fn detects_beamer_documents() {
        assert!(is_beamer(SOURCE));
        assert!(!is_beamer(
            "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n"
        ));
        assert!(!is_beamer("% \\documentclass{beamer}\n\\documentclass{article}\n\\begin{document}\n\\end{document}\n"));
        assert!(!is_beamer("kein Dokument"));
    }

    #[test]
    fn splits_into_frames_and_keeps_everything_else() {
        let deck = import(SOURCE, "/tmp").unwrap();
        assert_eq!(deck.slides.len(), 3);
        assert_eq!(deck.title, "Mein \\emph{Vortrag}");
        assert_eq!(deck.author, "Ada");
        assert_eq!(deck.aspect, "16:9");
        assert!(deck.slides[0]
            .frame
            .starts_with("\\begin{frame}\n  \\titlepage"));
        // Text zwischen den Folien (Abschnitt, auskommentierte Folie) hängt an der folgenden Folie
        assert!(deck.slides[1].before.contains("\\section{Einleitung}"));
        assert!(deck.slides[1]
            .before
            .contains("% \\begin{frame}{Auskommentiert}"));
        assert_eq!(frame_title(&deck.slides[1].frame), "Erste Folie");
        assert_eq!(frame_title(&deck.slides[2].frame), "Zweite \\textbf{Folie}");
        assert_eq!(frame_title(&deck.slides[0].frame), "");
    }

    #[test]
    fn unchanged_deck_is_written_back_byte_for_byte() {
        let deck = import(SOURCE, "/tmp").unwrap();
        let latex = deck_to_latex(&deck, deck.beamer.as_ref().unwrap());
        assert_eq!(latex, SOURCE);
    }

    #[test]
    fn edits_reordering_and_hiding_change_only_what_they_touch() {
        let mut deck = import(SOURCE, "/tmp").unwrap();
        deck.slides[2].frame = "\\begin{frame}{Neu}\nNeuer Text\n\\end{frame}".into();
        deck.slides[0].hidden = true;
        let latex = deck_to_latex(&deck, deck.beamer.as_ref().unwrap());
        assert!(!latex.contains("\\titlepage"));
        assert!(latex.contains("\\begin{frame}{Neu}\nNeuer Text\n\\end{frame}"));
        assert!(latex.contains("\\section{Einleitung}") && latex.starts_with("% Kommentar"));
        assert!(latex.ends_with("\\end{document}\n"));
    }

    #[test]
    fn rejects_documents_without_frames() {
        let source = "\\documentclass{beamer}\n\\begin{document}\nText\n\\end{document}\n";
        assert!(import(source, "").unwrap_err().contains("keine Folien"));
        assert!(import(
            "\\documentclass{article}\n\\begin{document}\n\\end{document}",
            ""
        )
        .is_err());
    }
}
