//! Regelbasierte Prüfung von Stil (F11) sowie Formeln und Einheiten (F12) für den Abgabe-Check.
//! Nur nachvollziehbare Regeln, keine Statistik und keine KI. Wortlisten je Sprache stehen als
//! Daten unten; geprüft wird Fließtext – Code, Formelquelltext und Roh-LaTeX bleiben außen vor.

use super::export::{attr_str, children, node_type};
use serde_json::Value;

/// Ein Fund: Code (die Oberfläche übersetzt), Ausschnitt bzw. Wort und oberster Block.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub severity: &'static str,
    pub code: &'static str,
    pub detail: String,
    pub block: usize,
}

/// Sätze mit mehr Wörtern gelten als schwer lesbar.
const LONG_SENTENCE: usize = 40;
/// Platzhalter für Formeln, Zitate und andere Inline-Elemente.
const ATOM: char = '\u{fffc}';

const FILLERS_DE: &[&str] = &[
    "eigentlich",
    "quasi",
    "irgendwie",
    "irgendwann",
    "sozusagen",
    "gewissermaßen",
    "halt",
    "natürlich",
    "offensichtlich",
    "selbstverständlich",
    "bekanntlich",
    "regelrecht",
    "durchaus",
    "ziemlich",
    "einfach nur",
    "an und für sich",
    "im Grunde genommen",
];
const FILLERS_EN: &[&str] = &[
    "basically",
    "actually",
    "obviously",
    "clearly",
    "very",
    "really",
    "quite",
    "somewhat",
    "of course",
    "in order to",
    "needless to say",
];
/// Abkürzungen, deren Punkt keinen Satz beendet.
const ABBREVIATIONS: &[&str] = &[
    "bzw", "ca", "etc", "vgl", "Abb", "Tab", "Nr", "Dr", "Prof", "ggf", "evtl", "inkl", "exkl",
    "sog", "Kap", "Gl", "Fig", "Eq", "Sec", "vs", "cf", "resp", "Hrsg", "Aufl", "Bd", "St",
];
/// Einheiten, die nach einer Zahl mit Leerzeichen stehen müssen.
const UNITS: &[&str] = &[
    "mm", "cm", "dm", "m", "km", "µm", "nm", "mg", "g", "kg", "t", "ms", "s", "min", "h", "Hz",
    "kHz", "MHz", "GHz", "V", "mV", "kV", "A", "mA", "µA", "W", "mW", "kW", "MW", "Ω", "kΩ", "MΩ",
    "F", "µF", "nF", "pF", "H", "mH", "µH", "J", "kJ", "N", "kN", "Pa", "hPa", "kPa", "MPa", "bar",
    "K", "°C", "°F", "l", "ml", "mol", "lm", "lx", "cd", "kB", "MB", "GB", "TB",
];
/// Falsche Schreibweisen von Einheiten.
const WRONG_UNITS: &[(&str, &str)] = &[
    ("KG", "kg"),
    ("Kg", "kg"),
    ("KM", "km"),
    ("Km", "km"),
    ("sec", "s"),
    ("Sek", "s"),
    ("sek", "s"),
    ("gr", "g"),
    ("ltr", "l"),
    ("HZ", "Hz"),
    ("hz", "Hz"),
    ("Khz", "kHz"),
    ("Mhz", "MHz"),
    ("kw", "kW"),
    ("KW", "kW"),
    ("qm", "m²"),
    ("Ohm", "Ω"),
];
const FUNCTIONS: &[&str] = &[
    "sin", "cos", "tan", "cot", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "log", "ln",
    "lg", "exp", "lim", "max", "min", "sup", "inf", "det",
];

/// Fließtext eines Blocks (Absatz, Überschrift, Zelle …).
struct Unit {
    block: usize,
    text: String,
}

fn collect(node: &Value, block: usize, units: &mut Vec<Unit>, math: &mut Vec<(usize, String)>) {
    let kind = node_type(node);
    match kind {
        "codeBlock" | "rawLatexBlock" | "tikzBlock" => return,
        "mathBlock" => {
            math.push((block, attr_str(node, "latex")));
            return;
        }
        _ => {}
    }
    if matches!(kind, "paragraph" | "heading") {
        let mut text = String::new();
        for child in children(node) {
            match node_type(child) {
                "text" => {
                    let code = child
                        .get("marks")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .any(|mark| node_type(mark) == "code");
                    if code {
                        text.push(ATOM);
                    } else {
                        text.push_str(child.get("text").and_then(Value::as_str).unwrap_or(""));
                    }
                }
                "hardBreak" => text.push(' '),
                "inlineMath" => {
                    math.push((block, attr_str(child, "latex")));
                    text.push(ATOM);
                }
                _ => text.push(ATOM),
            }
        }
        if !text.trim().is_empty() {
            units.push(Unit { block, text });
        }
        return;
    }
    for child in children(node) {
        collect(child, block, units, math);
    }
}

/// Ausschnitt rund um eine Stelle (Zeichenindex), für die Anzeige.
fn excerpt(chars: &[char], at: usize, length: usize) -> String {
    let start = at.saturating_sub(15);
    let end = (at + length + 15).min(chars.len());
    let mut text: String = chars[start..end]
        .iter()
        .map(|&c| if c == ATOM { '…' } else { c })
        .collect();
    if start > 0 {
        text.insert(0, '…');
    }
    if end < chars.len() {
        text.push('…');
    }
    text
}

fn word_count(sentence: &str) -> usize {
    sentence
        .split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .count()
}

/// Sätze eines Absatzes; Punkte in Abkürzungen und Zahlen trennen nicht.
fn sentences(text: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if !matches!(c, '.' | '!' | '?') {
            continue;
        }
        let followed_by_space = chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if !followed_by_space {
            continue;
        }
        if c == '.' {
            let word = text[start..at]
                .rsplit(|c: char| !c.is_alphanumeric())
                .next()
                .unwrap_or("");
            let next = text[at + 1..].trim_start().chars().next();
            // Kein Satzende: es geht klein weiter, „z.“, „S. 5“, „3.“ oder eine bekannte Abkürzung
            if next.is_some_and(char::is_lowercase)
                || (word.chars().count() == 1 && word.chars().all(char::is_lowercase))
                || (word.chars().count() == 1 && next.is_some_and(|c| c.is_ascii_digit()))
                || (!word.is_empty() && word.chars().all(|c| c.is_ascii_digit()))
                || ABBREVIATIONS.contains(&word)
            {
                continue;
            }
        }
        let end = at + c.len_utf8();
        result.push(&text[start..end]);
        start = end;
    }
    if start < text.len() {
        result.push(&text[start..]);
    }
    result
}

fn style(unit: &Unit, german: bool, issues: &mut Vec<Issue>) {
    let chars: Vec<char> = unit.text.chars().collect();
    let mut add = |code: &'static str, severity: &'static str, detail: String| {
        issues.push(Issue {
            severity,
            code,
            detail,
            block: unit.block,
        });
    };
    for sentence in sentences(&unit.text) {
        let words = word_count(sentence);
        if words > LONG_SENTENCE {
            let start: String = sentence.trim().chars().take(40).collect();
            add("style-long-sentence", "info", format!("{words}: {start}…"));
        }
    }
    let lower = unit.text.to_lowercase();
    let fillers = if german { FILLERS_DE } else { FILLERS_EN };
    for filler in fillers {
        let needle = filler.to_lowercase();
        let found = lower.match_indices(&needle).any(|(at, _)| {
            let before = lower[..at].chars().next_back();
            let after = lower[at + needle.len()..].chars().next();
            !before.is_some_and(char::is_alphabetic) && !after.is_some_and(char::is_alphabetic)
        });
        if found {
            add("style-filler", "info", (*filler).to_string());
        }
    }
    // Doppeltes Wort („der der“), außer bei Sätzen wie „die, die …“
    let words: Vec<&str> = unit.text.split_whitespace().collect();
    for pair in words.windows(2) {
        let letters = pair[0].chars().all(char::is_alphabetic) && pair[0].chars().count() > 1;
        if letters && pair[0].eq_ignore_ascii_case(pair[1].trim_end_matches([',', '.', ';', ':'])) {
            add("style-double-word", "warning", format!("{0} {0}", pair[0]));
        }
    }
    for (at, window) in chars.windows(3).enumerate() {
        match window {
            [a, ' ', p] if a.is_alphanumeric() && matches!(p, ',' | ';' | '!' | '?') => {
                add(
                    "style-space-before-punctuation",
                    "warning",
                    excerpt(&chars, at, 3),
                );
            }
            [' ', '-', ' '] => add("style-hyphen-as-dash", "info", excerpt(&chars, at, 3)),
            ['.', '.', '.'] => add("style-ellipsis", "info", excerpt(&chars, at, 3)),
            _ => {}
        }
    }
    if unit.text.contains('"') {
        add("style-straight-quotes", "info", String::new());
    }
    if german {
        for (wrong, right) in [("z.B.", "z. B."), ("d.h.", "d. h."), ("u.a.", "u. a.")] {
            if unit.text.contains(wrong) {
                add(
                    "style-abbreviation-space",
                    "warning",
                    format!("{wrong} → {right}"),
                );
            }
        }
    }
    // „Abbildung 3“ als Text statt Querverweis
    let names: &[&str] = if german {
        &[
            "Abbildung",
            "Abb.",
            "Tabelle",
            "Gleichung",
            "Kapitel",
            "Abschnitt",
        ]
    } else {
        &["Figure", "Fig.", "Table", "Equation", "Chapter", "Section"]
    };
    for name in names {
        for (at, _) in unit.text.match_indices(name) {
            let rest = &unit.text[at + name.len()..];
            let digits: String = rest
                .trim_start_matches([' ', '\u{a0}'])
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if rest.starts_with([' ', '\u{a0}']) && digits.starts_with(|c: char| c.is_ascii_digit())
            {
                add(
                    "style-manual-reference",
                    "info",
                    format!("{name} {}", digits.trim_end_matches('.')),
                );
            }
        }
    }
}

fn units_in_text(unit: &Unit, german: bool, issues: &mut Vec<Issue>) {
    let mut add = |code: &'static str, severity: &'static str, detail: String| {
        issues.push(Issue {
            severity,
            code,
            detail,
            block: unit.block,
        });
    };
    // Wörter samt Vorgänger: „5kg“, „5 sec“, „3.5 V“ in deutschem Text
    let words: Vec<&str> = unit.text.split_whitespace().collect();
    for (index, raw) in words.iter().enumerate() {
        let word = raw.trim_matches(['(', ')', '[', ']', ',', ';', ':', '!', '?', '.']);
        let number_end = word
            .char_indices()
            .find(|(_, c)| !(c.is_ascii_digit() || matches!(c, ',' | '.' | '-' | '−')))
            .map_or(word.len(), |(at, _)| at);
        let (number, rest) = word.split_at(number_end);
        let has_digit = number.chars().any(|c| c.is_ascii_digit());
        if has_digit && !rest.is_empty() && UNITS.contains(&rest) && rest != "t" && rest != "h" {
            add("unit-no-space", "warning", word.to_string());
        }
        let unit_word = if has_digit && !rest.is_empty() {
            Some((number, rest))
        } else {
            let previous = index
                .checked_sub(1)
                .map(|i| words[i].trim_start_matches('('));
            previous
                .filter(|p| {
                    p.chars()
                        .all(|c| c.is_ascii_digit() || matches!(c, ',' | '.'))
                })
                .filter(|p| p.chars().any(|c| c.is_ascii_digit()))
                .map(|p| (p, word))
        };
        let Some((number, symbol)) = unit_word else {
            continue;
        };
        if let Some((_, right)) = WRONG_UNITS.iter().find(|(wrong, _)| *wrong == symbol) {
            add("unit-spelling", "warning", format!("{symbol} → {right}"));
        }
        if !UNITS.contains(&symbol) {
            continue;
        }
        // falsches Dezimalzeichen (nur bei genau einem, um Versionsnummern zu übergehen)
        let separator = if german { '.' } else { ',' };
        let parts: Vec<&str> = number.split(separator).collect();
        if parts.len() == 2
            && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
            // „1.000 m“ ist im Deutschen ein Tausenderpunkt
            && parts[1].len() != 3
        {
            add(
                "unit-decimal-separator",
                "warning",
                format!("{number} {symbol}"),
            );
        }
    }
}

/// Fehler in einem Formelquelltext.
fn formula(latex: &str, block: usize, issues: &mut Vec<Issue>) {
    let mut add = |code: &'static str, severity: &'static str, detail: String| {
        issues.push(Issue {
            severity,
            code,
            detail,
            block,
        });
    };
    let short: String = latex.trim().chars().take(40).collect();
    if latex.trim().is_empty() {
        add("formula-empty", "warning", String::new());
        return;
    }
    let chars: Vec<char> = latex.chars().collect();
    let mut depth: i32 = 0;
    let mut broken = false;
    let mut index = 0;
    let (mut left, mut right) = (0usize, 0usize);
    let mut text_depth: Option<i32> = None;
    while index < chars.len() {
        let c = chars[index];
        if c == '\\' {
            let name: String = chars[index + 1..]
                .iter()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect();
            match name.as_str() {
                "left" => left += 1,
                "right" => right += 1,
                // Text in Formeln darf Wörter wie „min“ enthalten
                "text" | "mathrm" | "operatorname" | "textrm" => {
                    text_depth.get_or_insert(depth);
                }
                _ => {}
            }
            index += 1 + name.len().max(1);
            continue;
        }
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                broken |= depth < 0;
                if text_depth.is_some_and(|start| depth <= start) {
                    text_depth = None;
                }
            }
            c if c.is_ascii_alphabetic() && text_depth.is_none() => {
                let word: String = chars[index..]
                    .iter()
                    .take_while(|c| c.is_ascii_alphabetic())
                    .collect();
                if FUNCTIONS.contains(&word.as_str()) {
                    add(
                        "formula-function-italic",
                        "warning",
                        format!("{word} → \\{word}"),
                    );
                }
                index += word.len();
                continue;
            }
            _ => {}
        }
        index += 1;
    }
    if broken || depth != 0 {
        add("formula-braces", "error", short.clone());
    }
    if left != right {
        add("formula-left-right", "error", short);
    }
}

/// Prüft das Dokument; `language` ist die ID der Dokumentsprache.
pub fn check(document: &Value, language: &str) -> Vec<Issue> {
    let code = super::languages::get(language).bcp47.as_str();
    let german = code.starts_with("de");
    // Wortregeln nur für Deutsch und Englisch; Formeln werden immer geprüft
    let words = german || code.starts_with("en");
    let mut units = Vec::new();
    let mut math = Vec::new();
    for (block, node) in children(document).iter().enumerate() {
        collect(node, block, &mut units, &mut math);
    }
    let mut issues = Vec::new();
    for unit in &units {
        if words {
            style(unit, german, &mut issues);
            units_in_text(unit, german, &mut issues);
        }
    }
    for (block, latex) in &math {
        formula(latex, *block, &mut issues);
    }
    issues.sort_by_key(|issue| issue.block);
    // gleiche Funde je Block nur einmal
    let mut seen = std::collections::BTreeSet::new();
    issues.retain(|issue| seen.insert((issue.block, issue.code, issue.detail.clone())));
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn codes(text: &str, language: &str) -> Vec<&'static str> {
        let document = json!({ "type": "doc", "content": [
            { "type": "paragraph", "content": [{ "type": "text", "text": text }] }
        ] });
        check(&document, language)
            .iter()
            .map(|issue| issue.code)
            .collect()
    }

    #[test]
    fn style_rules_hit_and_stay_quiet() {
        assert_eq!(
            codes("Das ist eigentlich gut.", "ngerman"),
            ["style-filler"]
        );
        assert_eq!(
            codes("Das ist der der Fall.", "ngerman"),
            ["style-double-word"]
        );
        assert_eq!(
            codes("Gut , sehr gut", "ngerman"),
            ["style-space-before-punctuation"]
        );
        assert_eq!(
            codes("So - oder so...", "ngerman"),
            ["style-hyphen-as-dash", "style-ellipsis"]
        );
        assert_eq!(
            codes("Siehe z.B. dort.", "ngerman"),
            ["style-abbreviation-space"]
        );
        assert_eq!(
            codes("Wie Abbildung 3 zeigt.", "ngerman"),
            ["style-manual-reference"]
        );
        assert_eq!(codes("It is basically done.", "english"), ["style-filler"]);
        assert!(codes("Ein Haltepunkt ist klar erkennbar, z. B. hier.", "ngerman").is_empty());
        let long = format!("{}Ende.", "Wort und ".repeat(22));
        assert_eq!(codes(&long, "ngerman"), ["style-long-sentence"]);
        // Abkürzungen und Zahlen trennen keine Sätze
        assert_eq!(
            sentences("Siehe Abb. 3, z. B. bei 2.5 V. Danach folgt mehr.").len(),
            2
        );
    }

    #[test]
    fn units_in_running_text() {
        assert_eq!(codes("Es wiegt 5kg.", "ngerman"), ["unit-no-space"]);
        assert_eq!(codes("Nach 5 sec fertig", "ngerman"), ["unit-spelling"]);
        assert_eq!(
            codes("Gemessen 3.5 V heute", "ngerman"),
            ["unit-decimal-separator"]
        );
        assert_eq!(
            codes("We measured 3,5 V today", "english"),
            ["unit-decimal-separator"]
        );
        assert!(codes(
            "1.000 m, Version 1.2.3, 2026 h, 3,5 V, Kapitel zwei um 12.30 Uhr",
            "ngerman"
        )
        .is_empty());
    }

    #[test]
    fn formulas_are_checked_in_every_language() {
        let formula = |latex: &str| {
            let document = json!({ "type": "doc", "content": [
                { "type": "mathBlock", "attrs": { "latex": latex } }
            ] });
            check(&document, "french")
                .iter()
                .map(|issue| issue.code)
                .collect::<Vec<_>>()
        };
        assert_eq!(formula("sin(x) + \\cos x"), ["formula-function-italic"]);
        assert_eq!(formula("\\frac{1}{2"), ["formula-braces"]);
        assert_eq!(formula("\\left( x"), ["formula-left-right"]);
        assert_eq!(formula(""), ["formula-empty"]);
        assert!(formula("x_{\\text{max}} + \\mathrm{min} \\{ a \\} \\left. b \\right|").is_empty());
        // beliebige Eingaben ohne Panik
        for text in ["\\", "{{{", "}}}", "\\text{", "ä^ö_{", ""] {
            formula(text);
        }
    }
}
