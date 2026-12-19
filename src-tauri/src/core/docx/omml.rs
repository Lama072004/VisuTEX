//! Office-Formeln (OMML, `m:oMath`) → LaTeX.
//!
//! Abgedeckt ist der häufige Teil: Brüche, Hoch/Tief, Wurzeln, große Operatoren (`m:nary`),
//! Klammern (`m:d`), Matrizen, Akzente, Funktionen, Grenzen, Gleichungssysteme, Text. Unbekanntes
//! wird mit seinem Inhalt übernommen und als Warnung gemeldet (LaTeX-Näherung, nichts still verworfen).

use super::xml::{self, Ns};
use super::Warnings;
use crate::core::escape::{escape_latex, math_command_for};
use roxmltree::Node;

const MAX_DEPTH: usize = 80;

/// Funktionsnamen mit eigenem LaTeX-Befehl.
pub const FUNCTIONS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh",
    "coth", "log", "ln", "lg", "exp", "lim", "max", "min", "sup", "inf", "det", "dim", "ker",
    "deg", "arg", "gcd", "hom", "Pr", "limsup", "liminf",
];

/// Zusätzliche Unicode-Zeichen in Formeln (neben `escape::UNICODE_SYMBOLS`).
pub const EXTRA_SYMBOLS: &[(char, &str)] = &[
    ('−', "-"),
    ('·', "\\cdot"),
    ('∙', "\\cdot"),
    ('…', "\\ldots"),
    ('⋯', "\\cdots"),
    ('⋮', "\\vdots"),
    ('⋱', "\\ddots"),
    ('′', "'"),
    ('″', "''"),
    ('∘', "\\circ"),
    ('≪', "\\ll"),
    ('≫', "\\gg"),
    ('⊥', "\\perp"),
    ('∥', "\\parallel"),
    ('∗', "*"),
    ('ℏ', "\\hbar"),
    ('ℓ', "\\ell"),
    ('ℝ', "\\mathbb{R}"),
    ('ℕ', "\\mathbb{N}"),
    ('ℤ', "\\mathbb{Z}"),
    ('ℚ', "\\mathbb{Q}"),
    ('ℂ', "\\mathbb{C}"),
    ('⟨', "\\langle"),
    ('⟩', "\\rangle"),
    ('↦', "\\mapsto"),
    ('⟶', "\\longrightarrow"),
    ('⟹', "\\Longrightarrow"),
    ('⟺', "\\Longleftrightarrow"),
    ('∖', "\\setminus"),
    ('ϑ', "\\vartheta"),
    ('ϕ', "\\phi"),
    ('ϵ', "\\epsilon"),
    ('ϱ', "\\varrho"),
    ('ς', "\\varsigma"),
    ('°', "^\\circ"),
    ('∮', "\\oint"),
    ('∬', "\\iint"),
    ('∭', "\\iiint"),
    ('∐', "\\coprod"),
    ('⋃', "\\bigcup"),
    ('⋂', "\\bigcap"),
    ('⋁', "\\bigvee"),
    ('⋀', "\\bigwedge"),
    ('⨁', "\\bigoplus"),
    ('⨂', "\\bigotimes"),
    ('⊕', "\\oplus"),
    ('⊗', "\\otimes"),
    ('≅', "\\cong"),
    ('∼', "\\sim"),
    ('≃', "\\simeq"),
    ('≔', "\\coloneqq"),
    ('⊄', "\\not\\subset"),
    ('∤', "\\nmid"),
    ('∣', "\\mid"),
    ('ℑ', "\\Im"),
    ('ℜ', "\\Re"),
    ('℘', "\\wp"),
    ('ℵ', "\\aleph"),
    ('⋆', "\\star"),
    ('†', "\\dagger"),
    ('∎', "\\blacksquare"),
    ('□', "\\square"),
    ('∴', "\\therefore"),
    ('∵', "\\because"),
    ('↗', "\\nearrow"),
    ('↘', "\\searrow"),
    ('⇀', "\\rightharpoonup"),
    ('ϖ', "\\varpi"),
    ('Υ', "\\Upsilon"),
];

/// LaTeX-Befehl eines Unicode-Zeichens in Formeln.
pub fn symbol_command(character: char) -> Option<&'static str> {
    math_command_for(character).or_else(|| {
        EXTRA_SYMBOLS
            .iter()
            .find(|(symbol, _)| *symbol == character)
            .map(|(_, command)| *command)
    })
}

/// Hängt LaTeX an und setzt ein Leerzeichen, wo ein Befehlsname sonst weiterliefe (`\alpha x`).
pub fn push_latex(out: &mut String, piece: &str) {
    if piece.is_empty() {
        return;
    }
    let ends_with_command = {
        let trimmed = out.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        trimmed.len() < out.len() && trimmed.ends_with('\\') && !trimmed.ends_with("\\\\")
    };
    if ends_with_command && piece.starts_with(|c: char| c.is_ascii_alphabetic()) {
        out.push(' ');
    }
    out.push_str(piece);
}

fn single_token(latex: &str) -> bool {
    let mut chars = latex.chars();
    match chars.next() {
        None => false,
        Some('\\') => {
            let rest: String = chars.collect();
            !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphabetic())
        }
        Some(_) => chars.next().is_none(),
    }
}

/// `^2`, `^{n+1}`
fn script(latex: &str) -> String {
    if latex.chars().count() == 1 && latex.chars().all(|c| c.is_ascii_alphanumeric()) {
        latex.to_string()
    } else {
        format!("{{{latex}}}")
    }
}

fn base(latex: &str) -> String {
    if single_token(latex) || latex.is_empty() {
        latex.to_string()
    } else {
        format!("{{{latex}}}")
    }
}

fn delimiter(value: &str, left: bool) -> String {
    match value {
        "" => ".".into(),
        "{" => "\\{".into(),
        "}" => "\\}".into(),
        "⟨" | "〈" => "\\langle".into(),
        "⟩" | "〉" => "\\rangle".into(),
        "‖" => "\\|".into(),
        "⌊" => "\\lfloor".into(),
        "⌋" => "\\rfloor".into(),
        "⌈" => "\\lceil".into(),
        "⌉" => "\\rceil".into(),
        "(" | ")" | "[" | "]" | "|" | "/" => value.into(),
        _ => {
            if left {
                "(".into()
            } else {
                ")".into()
            }
        }
    }
}

fn accent(chr: &str) -> Option<&'static str> {
    Some(match chr {
        "\u{302}" | "^" => "\\hat",
        "\u{304}" | "\u{305}" | "¯" => "\\bar",
        "\u{20D7}" | "\u{20D1}" | "→" => "\\vec",
        "\u{307}" | "˙" => "\\dot",
        "\u{308}" | "¨" => "\\ddot",
        "\u{303}" | "~" | "˜" => "\\tilde",
        "\u{30C}" | "ˇ" => "\\check",
        "\u{301}" | "´" => "\\acute",
        "\u{300}" | "`" => "\\grave",
        "\u{306}" | "˘" => "\\breve",
        _ => return None,
    })
}

fn nary_operator(chr: &str) -> &'static str {
    match chr {
        "∑" => "\\sum",
        "∏" => "\\prod",
        "∐" => "\\coprod",
        "∬" => "\\iint",
        "∭" => "\\iiint",
        "∮" => "\\oint",
        "⋃" => "\\bigcup",
        "⋂" => "\\bigcap",
        "⋁" => "\\bigvee",
        "⋀" => "\\bigwedge",
        "⨁" => "\\bigoplus",
        "⨂" => "\\bigotimes",
        _ => "\\int",
    }
}

fn val<'a>(node: Node<'a, '_>, pr: &str, local: &str) -> Option<&'a str> {
    let properties = xml::child(node, Ns::M, pr)?;
    let element = xml::child(properties, Ns::M, local)?;
    xml::attr_ns(element, Ns::M, "val")
}

fn on(node: Node, pr: &str, local: &str) -> bool {
    let Some(properties) = xml::child(node, Ns::M, pr) else {
        return false;
    };
    let Some(element) = xml::child(properties, Ns::M, local) else {
        return false;
    };
    !matches!(
        xml::attr_ns(element, Ns::M, "val"),
        Some("0" | "off" | "false")
    )
}

struct Converter<'w> {
    warnings: &'w mut Warnings,
    depth: usize,
    in_array: bool,
}

/// Formel (`m:oMath` bzw. dessen Inhalt) → LaTeX.
pub fn to_latex(node: Node, warnings: &mut Warnings) -> String {
    let mut converter = Converter {
        warnings,
        depth: 0,
        in_array: false,
    };
    converter.children(node).trim().to_string()
}

impl Converter<'_> {
    fn children(&mut self, node: Node) -> String {
        let mut out = String::new();
        for child in xml::elements(node) {
            let piece = self.element(child);
            push_latex(&mut out, &piece);
        }
        out
    }

    fn part(&mut self, node: Node, local: &str) -> String {
        xml::child(node, Ns::M, local)
            .map(|child| self.children(child))
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    fn element(&mut self, node: Node) -> String {
        if self.depth >= MAX_DEPTH {
            self.warnings.add("Formel zu tief verschachtelt (gekürzt)");
            return String::new();
        }
        self.depth += 1;
        let result = self.element_inner(node);
        self.depth -= 1;
        result
    }

    fn element_inner(&mut self, node: Node) -> String {
        if xml::is_ns(node, Ns::W) {
            return match node.tag_name().name() {
                // Textlauf aus Word in einer Formel
                "r" => {
                    let text: String = xml::children(node, Ns::W, "t")
                        .filter_map(|t| t.text())
                        .collect();
                    if text.trim().is_empty() {
                        String::new()
                    } else {
                        format!("\\text{{{}}}", escape_latex(&text))
                    }
                }
                "bookmarkStart" | "bookmarkEnd" | "proofErr" | "rPr" => String::new(),
                _ => self.children(node),
            };
        }
        if !xml::is_ns(node, Ns::M) {
            // z. B. mc:AlternateContent oder fremde Erweiterungen: Inhalt übernehmen
            return self.children(node);
        }
        let local = node.tag_name().name();
        if local.ends_with("Pr") {
            return String::new();
        }
        match local {
            "oMath" | "oMathPara" | "e" | "num" | "den" | "sub" | "sup" | "deg" | "fName"
            | "lim" => self.children(node),
            "r" => self.run(node),
            "t" => text_to_latex(node.text().unwrap_or(""), "i", self.in_array),
            "f" => {
                let num = self.part(node, "num");
                let den = self.part(node, "den");
                match val(node, "fPr", "type") {
                    Some("lin") | Some("skw") => format!("{}/{}", base(&num), base(&den)),
                    Some("noBar") => format!("\\genfrac{{}}{{}}{{0pt}}{{}}{{{num}}}{{{den}}}"),
                    _ => format!("\\frac{{{num}}}{{{den}}}"),
                }
            }
            "sSup" => format!(
                "{}^{}",
                base(&self.part(node, "e")),
                script(&self.part(node, "sup"))
            ),
            "sSub" => format!(
                "{}_{}",
                base(&self.part(node, "e")),
                script(&self.part(node, "sub"))
            ),
            "sSubSup" => format!(
                "{}_{}^{}",
                base(&self.part(node, "e")),
                script(&self.part(node, "sub")),
                script(&self.part(node, "sup"))
            ),
            "sPre" => format!(
                "{{}}_{}^{}{}",
                script(&self.part(node, "sub")),
                script(&self.part(node, "sup")),
                base(&self.part(node, "e"))
            ),
            "rad" => {
                let degree = self.part(node, "deg");
                let content = self.part(node, "e");
                if degree.is_empty() || on(node, "radPr", "degHide") {
                    format!("\\sqrt{{{content}}}")
                } else {
                    format!("\\sqrt[{degree}]{{{content}}}")
                }
            }
            "nary" => {
                let chr = val(node, "naryPr", "chr").unwrap_or("∫");
                let operator = nary_operator(chr);
                let mut out = operator.to_string();
                let integral = operator.contains("int");
                if integral && val(node, "naryPr", "limLoc") == Some("undOvr") {
                    out.push_str("\\limits");
                }
                let sub = self.part(node, "sub");
                let sup = self.part(node, "sup");
                if !sub.is_empty() && !on(node, "naryPr", "subHide") {
                    out.push('_');
                    out.push_str(&script(&sub));
                }
                if !sup.is_empty() && !on(node, "naryPr", "supHide") {
                    out.push('^');
                    out.push_str(&script(&sup));
                }
                let content = self.part(node, "e");
                if !content.is_empty() {
                    out.push(' ');
                    out.push_str(&content);
                }
                out
            }
            "d" => self.delimited(node),
            "m" => {
                let rows = self.matrix_rows(node);
                format!("\\begin{{matrix}}{rows}\\end{{matrix}}")
            }
            "acc" => {
                let chr = val(node, "accPr", "chr").unwrap_or("\u{302}");
                let content = self.part(node, "e");
                match accent(chr) {
                    Some(command) => format!("{command}{{{content}}}"),
                    None => {
                        let symbol = text_to_latex(chr, "p", false);
                        format!("\\overset{{{symbol}}}{{{content}}}")
                    }
                }
            }
            "bar" => {
                let content = self.part(node, "e");
                if val(node, "barPr", "pos") == Some("top") {
                    format!("\\overline{{{content}}}")
                } else {
                    format!("\\underline{{{content}}}")
                }
            }
            "groupChr" => {
                let chr = val(node, "groupChrPr", "chr").unwrap_or("\u{23DF}");
                let top = val(node, "groupChrPr", "pos") == Some("top");
                let content = self.part(node, "e");
                match chr {
                    "\u{23DF}" => format!("\\underbrace{{{content}}}"),
                    "\u{23DE}" => format!("\\overbrace{{{content}}}"),
                    other => {
                        let symbol = text_to_latex(other, "p", false);
                        if top {
                            format!("\\overset{{{symbol}}}{{{content}}}")
                        } else {
                            format!("\\underset{{{symbol}}}{{{content}}}")
                        }
                    }
                }
            }
            "limLow" => {
                let content = self.part(node, "e");
                let limit = self.part(node, "lim");
                if single_token(&content)
                    && content.starts_with('\\')
                    && FUNCTIONS.contains(&content.trim_start_matches('\\'))
                {
                    format!("{content}_{}", script(&limit))
                } else {
                    format!("\\underset{{{limit}}}{{{content}}}")
                }
            }
            "limUpp" => {
                let content = self.part(node, "e");
                let limit = self.part(node, "lim");
                format!("\\overset{{{limit}}}{{{content}}}")
            }
            "func" => {
                let name = self.part(node, "fName");
                let content = self.part(node, "e");
                let mut out = name;
                push_latex(&mut out, &content);
                out
            }
            "box" => self.part(node, "e"),
            "borderBox" => format!("\\boxed{{{}}}", self.part(node, "e")),
            "phant" => format!("\\phantom{{{}}}", self.part(node, "e")),
            "eqArr" => {
                let rows = self.array_rows(node);
                let environment = if rows.contains('&') {
                    "aligned"
                } else {
                    "gathered"
                };
                format!("\\begin{{{environment}}}{rows}\\end{{{environment}}}")
            }
            _ => {
                self.warnings
                    .add("Formel-Bestandteil nicht erkannt (als Näherung übernommen)");
                self.children(node)
            }
        }
    }

    fn run(&mut self, node: Node) -> String {
        let text: String = xml::children(node, Ns::M, "t")
            .filter_map(|t| t.text())
            .collect();
        let properties = xml::child(node, Ns::M, "rPr");
        let normal = properties
            .and_then(|pr| xml::child(pr, Ns::M, "nor"))
            .is_some_and(|nor| {
                !matches!(xml::attr_ns(nor, Ns::M, "val"), Some("0" | "off" | "false"))
            });
        if normal {
            return if text.trim().is_empty() {
                String::new()
            } else {
                format!("\\text{{{}}}", escape_latex(&text))
            };
        }
        let style = properties
            .and_then(|pr| xml::child(pr, Ns::M, "sty"))
            .and_then(|sty| xml::attr_ns(sty, Ns::M, "val"))
            .unwrap_or("i");
        let script = properties
            .and_then(|pr| xml::child(pr, Ns::M, "scr"))
            .and_then(|scr| xml::attr_ns(scr, Ns::M, "val"));
        // Schriftart (`\mathbb` …) bestimmt die Darstellung, `sty` ist dann ohne Bedeutung
        let body = text_to_latex(
            &text,
            if script.is_some() { "i" } else { style },
            self.in_array,
        );
        match script {
            Some("double-struck") => format!("\\mathbb{{{body}}}"),
            Some("script") => format!("\\mathcal{{{body}}}"),
            Some("fraktur") => format!("\\mathfrak{{{body}}}"),
            _ => body,
        }
    }

    fn delimited(&mut self, node: Node) -> String {
        let begin = val(node, "dPr", "begChr").unwrap_or("(");
        let end = val(node, "dPr", "endChr").unwrap_or(")");
        let separator = val(node, "dPr", "sepChr").unwrap_or("|");
        let parts: Vec<Node> = xml::children(node, Ns::M, "e").collect();
        // Matrix in Klammern → pmatrix/bmatrix/…
        if parts.len() == 1 {
            let inner: Vec<Node> = xml::elements(parts[0]).collect();
            if inner.len() == 1 && xml::is(inner[0], Ns::M, "m") {
                let environment = match (begin, end) {
                    ("(", ")") => Some("pmatrix"),
                    ("[", "]") => Some("bmatrix"),
                    ("{", "}") => Some("Bmatrix"),
                    ("|", "|") => Some("vmatrix"),
                    ("‖", "‖") => Some("Vmatrix"),
                    _ => None,
                };
                if let Some(environment) = environment {
                    let rows = self.matrix_rows(inner[0]);
                    return format!("\\begin{{{environment}}}{rows}\\end{{{environment}}}");
                }
            }
            if begin == "{"
                && end.is_empty()
                && inner.len() == 1
                && xml::is(inner[0], Ns::M, "eqArr")
            {
                let rows = self.array_rows(inner[0]);
                return format!("\\begin{{cases}}{rows}\\end{{cases}}");
            }
        }
        let mut contents: Vec<String> = Vec::new();
        for part in parts {
            contents.push(self.children(part).trim().to_string());
        }
        let middle = if separator == "|" {
            " \\middle| ".to_string()
        } else {
            format!(" \\middle{} ", delimiter(separator, true))
        };
        format!(
            "\\left{} {} \\right{}",
            delimiter(begin, true),
            contents.join(&middle),
            delimiter(end, false)
        )
    }

    fn matrix_rows(&mut self, node: Node) -> String {
        let previous = self.in_array;
        self.in_array = false;
        let rows: Vec<String> = xml::children(node, Ns::M, "mr")
            .map(|row| {
                xml::children(row, Ns::M, "e")
                    .map(|cell| self.children(cell).trim().to_string())
                    .collect::<Vec<_>>()
                    .join(" & ")
            })
            .collect();
        self.in_array = previous;
        rows.join(" \\\\ ")
    }

    fn array_rows(&mut self, node: Node) -> String {
        let previous = self.in_array;
        self.in_array = true;
        let rows: Vec<String> = xml::children(node, Ns::M, "e")
            .map(|row| self.children(row).trim().to_string())
            .collect();
        self.in_array = previous;
        rows.join(" \\\\ ")
    }
}

/// Text eines Formellaufs → LaTeX. `style`: `p` (aufrecht), `b`, `bi`, `i` (Standard).
pub fn text_to_latex(text: &str, style: &str, in_array: bool) -> String {
    let mut body = String::new();
    let mut letters = 0usize;
    for character in text.chars() {
        match character {
            ' ' | '\u{a0}' | '\u{2009}' | '\u{200a}' | '\u{2005}' | '\u{2006}' => {}
            c if c.is_ascii_alphanumeric() => {
                if c.is_ascii_alphabetic() {
                    letters += 1;
                }
                push_latex(&mut body, &c.to_string());
            }
            '{' => body.push_str("\\{"),
            '}' => body.push_str("\\}"),
            '#' => body.push_str("\\#"),
            '$' => body.push_str("\\$"),
            '%' => body.push_str("\\%"),
            '_' => body.push_str("\\_"),
            '&' => body.push_str(if in_array { " & " } else { "\\&" }),
            '\\' => push_latex(&mut body, "\\backslash"),
            '~' => push_latex(&mut body, "\\sim"),
            '^' => push_latex(&mut body, "\\wedge"),
            c => match symbol_command(c) {
                Some(command) => push_latex(&mut body, command),
                None => body.push(c),
            },
        }
    }
    if letters == 0 {
        return body;
    }
    match style {
        "p" => {
            if FUNCTIONS.contains(&body.as_str()) {
                format!("\\{body}")
            } else if body.chars().all(|c| c.is_ascii_alphanumeric()) {
                format!("\\mathrm{{{body}}}")
            } else {
                body
            }
        }
        "b" => format!("\\mathbf{{{body}}}"),
        "bi" => format!("\\boldsymbol{{{body}}}"),
        _ => body,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(inner: &str) -> (String, Vec<String>) {
        let xml_text = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{inner}</m:oMath>"#
        );
        let document = xml::parse(&xml_text).expect("xml");
        let mut warnings = Warnings::default();
        let latex = to_latex(document.root_element(), &mut warnings);
        (latex, warnings.into_list())
    }

    fn r(text: &str) -> String {
        format!("<m:r><m:t>{text}</m:t></m:r>")
    }

    #[test]
    fn fractions_scripts_roots() {
        let (latex, warnings) = convert(&format!(
            "<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>{}<m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>",
            r("a"),
            r("b+1"),
            r("="),
            r("x"),
            r("2")
        ));
        assert_eq!(latex, "\\frac{a}{b+1}=x^2");
        assert!(warnings.is_empty());
        let (latex, _) = convert(&format!(
            "<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/><m:e>{}</m:e></m:rad><m:sSubSup><m:e>{}</m:e><m:sub>{}</m:sub><m:sup>{}</m:sup></m:sSubSup>",
            r("x"),
            r("y"),
            r("i"),
            r("n+1")
        ));
        assert_eq!(latex, "\\sqrt{x}y_i^{n+1}");
    }

    #[test]
    fn nary_delimiters_matrices_greek() {
        let (latex, _) = convert(&format!(
            "<m:nary><m:naryPr><m:chr m:val=\"∑\"/></m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e>{}</m:e></m:nary>",
            r("k=1"),
            r("n"),
            r("αk")
        ));
        assert_eq!(latex, "\\sum_{k=1}^n \\alpha k");
        let (latex, _) = convert(&format!(
            "<m:d><m:e><m:m><m:mr><m:e>{}</m:e><m:e>{}</m:e></m:mr><m:mr><m:e>{}</m:e><m:e>{}</m:e></m:mr></m:m></m:e></m:d>",
            r("1"),
            r("0"),
            r("0"),
            r("1")
        ));
        assert_eq!(latex, "\\begin{pmatrix}1 & 0 \\\\ 0 & 1\\end{pmatrix}");
        let (latex, _) = convert(&format!(
            "<m:d><m:dPr><m:begChr m:val=\"[\"/><m:endChr m:val=\"]\"/></m:dPr><m:e>{}</m:e></m:d>",
            r("a,b")
        ));
        assert_eq!(latex, "\\left[ a,b \\right]");
    }

    #[test]
    fn functions_accents_text_and_unknown() {
        let (latex, _) = convert(&format!(
            "<m:func><m:fName><m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><m:t>sin</m:t></m:r></m:fName><m:e>{}</m:e></m:func>",
            r("x")
        ));
        assert_eq!(latex, "\\sin x");
        let (latex, _) = convert(&format!(
            "<m:acc><m:accPr><m:chr m:val=\"&#x20D7;\"/></m:accPr><m:e>{}</m:e></m:acc><m:r><m:rPr><m:nor/></m:rPr><m:t>für alle</m:t></m:r>",
            r("v")
        ));
        assert_eq!(latex, "\\vec{v}\\text{für alle}");
        let (latex, warnings) = convert(&format!("<m:neu><m:e>{}</m:e></m:neu>", r("z")));
        assert_eq!(latex, "z");
        assert_eq!(warnings.len(), 1);
        let (latex, _) = convert(&format!(
            "<m:limLow><m:e><m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><m:t>lim</m:t></m:r></m:e><m:lim>{}</m:lim></m:limLow>",
            r("n→∞")
        ));
        assert_eq!(latex, "\\lim_{n\\rightarrow\\infty}");
    }
}
