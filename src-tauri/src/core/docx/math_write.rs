//! LaTeX-Formeln → Office-Formeln (OMML) für den Word-Export.
//!
//! Teilmenge wie beim Import (`omml.rs`): Brüche, Hoch/Tief, Wurzeln, große Operatoren, Klammern
//! (`\left…\right`), Matrizen, `cases`/`aligned`, Akzente, Funktionen, Grenzen, Text, Schriftarten
//! (`\mathbb` …). Unbekannte Befehle liefern `Err(Befehl)` – der Aufrufer setzt die Formel dann als
//! Bild bzw. als LaTeX-Text ein (nichts wird still verfälscht).

use super::omml::{EXTRA_SYMBOLS, FUNCTIONS};
use super::xml::escape;
use crate::core::escape::unicode_for_math_command;

const MAX_DEPTH: usize = 60;
const MAX_TOKENS: usize = 20_000;

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Command(String),
    Char(char),
    Group(Vec<Token>),
    /// `[` … `]` nur bei `\sqrt[…]` relevant – sonst Zeichen
    Super,
    Sub,
    Align,
    NewRow,
}

/// Befehle, deren Argument Text ist (Leerzeichen bleiben erhalten).
const TEXT_COMMANDS: &[&str] = &["text", "textrm", "mbox", "textnormal", "textit", "textbf"];

fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = source.chars().collect();
    let mut index = 0;
    let mut count = 0;
    let tokens = tokenize_group(&chars, &mut index, &mut count, 0, false)?;
    if index < chars.len() {
        return Err("}".into());
    }
    Ok(tokens)
}

fn tokenize_group(
    chars: &[char],
    index: &mut usize,
    count: &mut usize,
    depth: usize,
    text: bool,
) -> Result<Vec<Token>, String> {
    if depth > MAX_DEPTH {
        return Err("Verschachtelung".into());
    }
    let mut tokens = Vec::new();
    while *index < chars.len() {
        *count += 1;
        if *count > MAX_TOKENS {
            return Err("Länge".into());
        }
        let character = chars[*index];
        *index += 1;
        match character {
            '{' => {
                // Argument von 	ext & Co.: Leerzeichen gehören zum Text
                let text_argument = text
                    || matches!(tokens.last(), Some(Token::Command(name)) if TEXT_COMMANDS.contains(&name.as_str()));
                let inner = tokenize_group(chars, index, count, depth + 1, text_argument)?;
                if chars.get(*index - 1) != Some(&'}') {
                    return Err("{".into());
                }
                tokens.push(Token::Group(inner));
            }
            '}' => {
                if depth == 0 {
                    return Err("}".into());
                }
                return Ok(tokens);
            }
            '^' => tokens.push(Token::Super),
            '_' => tokens.push(Token::Sub),
            '&' => tokens.push(Token::Align),
            '%' => {
                // Kommentar bis Zeilenende
                while *index < chars.len() && chars[*index] != '\n' {
                    *index += 1;
                }
            }
            '\\' => {
                let Some(&next) = chars.get(*index) else {
                    return Err("\\".into());
                };
                if next.is_ascii_alphabetic() {
                    let start = *index;
                    while *index < chars.len() && chars[*index].is_ascii_alphabetic() {
                        *index += 1;
                    }
                    let name: String = chars[start..*index].iter().collect();
                    tokens.push(Token::Command(name));
                } else {
                    *index += 1;
                    if next == '\\' {
                        tokens.push(Token::NewRow);
                    } else {
                        tokens.push(Token::Command(next.to_string()));
                    }
                }
            }
            c if c.is_whitespace() => {
                if text && !matches!(tokens.last(), Some(Token::Char(' ')) | None) {
                    tokens.push(Token::Char(' '));
                }
            }
            c => tokens.push(Token::Char(c)),
        }
    }
    if depth > 0 {
        return Err("{".into());
    }
    Ok(tokens)
}

/// Element der Ausgabe: Lauf (zusammenfassbar) oder fertiges XML.
#[derive(Clone, Debug)]
enum Item {
    Run { text: String, style: RunStyle },
    Xml(String),
}

#[derive(Clone, Debug, PartialEq)]
enum RunStyle {
    Italic,
    Plain,
    Bold,
    BoldItalic,
    Normal,
    Script(&'static str),
}

fn run_xml(text: &str, style: &RunStyle) -> String {
    let properties = match style {
        RunStyle::Italic => String::new(),
        RunStyle::Plain => "<m:rPr><m:sty m:val=\"p\"/></m:rPr>".into(),
        RunStyle::Bold => "<m:rPr><m:sty m:val=\"b\"/></m:rPr>".into(),
        RunStyle::BoldItalic => "<m:rPr><m:sty m:val=\"bi\"/></m:rPr>".into(),
        RunStyle::Normal => "<m:rPr><m:nor/></m:rPr>".into(),
        RunStyle::Script(script) => {
            format!("<m:rPr><m:scr m:val=\"{script}\"/><m:sty m:val=\"p\"/></m:rPr>")
        }
    };
    format!(
        "<m:r>{properties}<m:t xml:space=\"preserve\">{}</m:t></m:r>",
        escape(text)
    )
}

fn items_xml(items: &[Item]) -> String {
    let mut merged: Vec<Item> = Vec::new();
    for item in items {
        match (merged.last_mut(), item) {
            (
                Some(Item::Run {
                    text: previous,
                    style: previous_style,
                }),
                Item::Run { text, style },
            ) if previous_style == style
                && matches!(style, RunStyle::Italic)
                && !is_function_text(previous)
                && !is_function_text(text) =>
            {
                previous.push_str(text);
            }
            _ => merged.push(item.clone()),
        }
    }
    merged
        .iter()
        .map(|item| match item {
            Item::Run { text, style } => run_xml(text, style),
            Item::Xml(xml) => xml.clone(),
        })
        .collect()
}

fn is_function_text(text: &str) -> bool {
    FUNCTIONS.contains(&text)
}

fn symbol(command: &str) -> Option<String> {
    if let Some(character) = unicode_for_math_command(&format!("\\{command}")) {
        return Some(character.to_string());
    }
    let wanted = format!("\\{command}");
    if let Some((character, _)) = EXTRA_SYMBOLS
        .iter()
        .find(|(_, latex)| *latex == wanted && !latex.contains('{') && !latex.starts_with('^'))
    {
        return Some(character.to_string());
    }
    Some(
        match command {
            "le" => "≤",
            "ge" => "≥",
            "ne" => "≠",
            "to" => "→",
            "gets" => "←",
            "epsilon" => "ϵ",
            "phi" => "ϕ",
            "vartheta" => "ϑ",
            "ldots" | "dots" => "…",
            "cdots" => "⋯",
            "lbrace" | "{" => "{",
            "rbrace" | "}" => "}",
            "langle" => "⟨",
            "rangle" => "⟩",
            "lvert" | "rvert" | "vert" => "|",
            "Vert" | "|" | "lVert" | "rVert" => "‖",
            "mid" => "∣",
            "colon" => ":",
            "backslash" => "\\",
            "%" => "%",
            "&" => "&",
            "#" => "#",
            "$" => "$",
            "_" => "_",
            "lfloor" => "⌊",
            "rfloor" => "⌋",
            "lceil" => "⌈",
            "rceil" => "⌉",
            "prime" => "′",
            "Re" => "ℜ",
            "Im" => "ℑ",
            "sim" => "∼",
            "circ" => "∘",
            "bullet" => "∙",
            "cdot" => "⋅",
            "ast" => "∗",
            "star" => "⋆",
            "neq" => "≠",
            "lnot" => "¬",
            "land" => "∧",
            "lor" => "∨",
            "iff" => "⟺",
            "implies" => "⟹",
            "mapsto" => "↦",
            "uparrow" => "↑",
            "downarrow" => "↓",
            "leftrightarrow" => "↔",
            _ => return None,
        }
        .to_string(),
    )
}

fn spacing(command: &str) -> Option<&'static str> {
    Some(match command {
        "," | ":" | ";" | " " | "thinspace" | "medspace" | "thickspace" => "\u{2009}",
        "quad" => "\u{2003}",
        "qquad" => "\u{2003}\u{2003}",
        "!" | "negthinspace" => "",
        _ => return None,
    })
}

fn ignored(command: &str) -> bool {
    matches!(
        command,
        "displaystyle"
            | "textstyle"
            | "scriptstyle"
            | "nonumber"
            | "notag"
            | "limits"
            | "nolimits"
            | "big"
            | "Big"
            | "bigg"
            | "Bigg"
            | "bigl"
            | "bigr"
            | "Bigl"
            | "Bigr"
            | "biggl"
            | "biggr"
            | "Biggl"
            | "Biggr"
            | "allowbreak"
    )
}

fn nary_char(command: &str) -> Option<&'static str> {
    Some(match command {
        "sum" => "∑",
        "prod" => "∏",
        "coprod" => "∐",
        "int" => "∫",
        "iint" => "∬",
        "iiint" => "∭",
        "oint" => "∮",
        "bigcup" => "⋃",
        "bigcap" => "⋂",
        "bigvee" => "⋁",
        "bigwedge" => "⋀",
        "bigoplus" => "⨁",
        "bigotimes" => "⨂",
        _ => return None,
    })
}

fn accent_char(command: &str) -> Option<&'static str> {
    Some(match command {
        "hat" | "widehat" => "\u{302}",
        "bar" => "\u{305}",
        "vec" => "\u{20D7}",
        "dot" => "\u{307}",
        "ddot" => "\u{308}",
        "tilde" | "widetilde" => "\u{303}",
        "check" => "\u{30C}",
        "acute" => "\u{301}",
        "grave" => "\u{300}",
        "breve" => "\u{306}",
        _ => return None,
    })
}

fn is_relation(token: &Token) -> bool {
    match token {
        Token::Char(c) => matches!(c, '=' | '<' | '>'),
        Token::Command(name) => matches!(
            name.as_str(),
            "leq"
                | "geq"
                | "le"
                | "ge"
                | "neq"
                | "ne"
                | "approx"
                | "equiv"
                | "to"
                | "rightarrow"
                | "Rightarrow"
                | "Leftrightarrow"
                | "sim"
                | "simeq"
                | "cong"
                | "propto"
                | "in"
        ),
        Token::Align | Token::NewRow => true,
        _ => false,
    }
}

fn delimiter_char(token: Option<&Token>) -> Result<String, String> {
    match token {
        Some(Token::Char('.')) => Ok(String::new()),
        Some(Token::Char(c)) => Ok(c.to_string()),
        Some(Token::Command(name)) => symbol(name).ok_or_else(|| format!("\\{name}")),
        _ => Err("\\left".into()),
    }
}

fn group_text(token: Option<&Token>) -> Result<String, String> {
    fn collect(tokens: &[Token], out: &mut String) -> Result<(), String> {
        for token in tokens {
            match token {
                Token::Char(c) => out.push(*c),
                Token::Group(inner) => collect(inner, out)?,
                Token::Command(name) => {
                    if let Some(space) = spacing(name) {
                        out.push_str(if space.is_empty() { "" } else { " " });
                    } else if let Some(symbol) = symbol(name) {
                        out.push_str(&symbol);
                    } else {
                        return Err(format!("\\{name}"));
                    }
                }
                Token::Super => out.push('^'),
                Token::Sub => out.push('_'),
                Token::Align => out.push('&'),
                Token::NewRow => out.push(' '),
            }
        }
        Ok(())
    }
    let mut out = String::new();
    match token {
        Some(Token::Group(tokens)) => collect(tokens, &mut out)?,
        Some(other) => collect(std::slice::from_ref(other), &mut out)?,
        None => return Err("Argument".into()),
    }
    Ok(out)
}

struct Parser {
    depth: usize,
    in_array: bool,
}

impl Parser {
    /// Folge von Tokens → Elemente.
    fn sequence(&mut self, tokens: &[Token]) -> Result<Vec<Item>, String> {
        if self.depth > MAX_DEPTH {
            return Err("Verschachtelung".into());
        }
        self.depth += 1;
        let result = self.sequence_inner(tokens);
        self.depth -= 1;
        result
    }

    fn sequence_inner(&mut self, tokens: &[Token]) -> Result<Vec<Item>, String> {
        let mut items: Vec<Item> = Vec::new();
        let mut index = 0;
        while index < tokens.len() {
            let (base, next) = self.atom(tokens, index, &mut items)?;
            index = next;
            let Some(base) = base else { continue };
            // Hoch-/Tiefstellung
            let mut sub: Option<Vec<Item>> = None;
            let mut sup: Option<Vec<Item>> = None;
            loop {
                match tokens.get(index) {
                    Some(Token::Super) if sup.is_none() => {
                        let (value, next) = self.argument(tokens, index + 1)?;
                        sup = Some(value);
                        index = next;
                    }
                    Some(Token::Sub) if sub.is_none() => {
                        let (value, next) = self.argument(tokens, index + 1)?;
                        sub = Some(value);
                        index = next;
                    }
                    Some(Token::Char('\'')) if sup.is_none() => {
                        sup = Some(vec![Item::Run {
                            text: "′".into(),
                            style: RunStyle::Italic,
                        }]);
                        index += 1;
                    }
                    _ => break,
                }
            }
            items.push(self.scripted(base, sub, sup));
        }
        Ok(items)
    }

    fn scripted(&self, base: Vec<Item>, sub: Option<Vec<Item>>, sup: Option<Vec<Item>>) -> Item {
        let limit_like = matches!(
            base.as_slice(),
            [Item::Run { text, style: RunStyle::Plain }]
                if matches!(text.as_str(), "lim" | "max" | "min" | "sup" | "inf" | "limsup" | "liminf")
        );
        let e = format!("<m:e>{}</m:e>", items_xml(&base));
        match (sub, sup) {
            (None, None) => {
                if base.len() == 1 {
                    base.into_iter().next().unwrap_or(Item::Xml(String::new()))
                } else {
                    Item::Xml(items_xml(&base))
                }
            }
            (Some(sub), None) if limit_like => Item::Xml(format!(
                "<m:limLow>{e}<m:lim>{}</m:lim></m:limLow>",
                items_xml(&sub)
            )),
            (Some(sub), None) => Item::Xml(format!(
                "<m:sSub>{e}<m:sub>{}</m:sub></m:sSub>",
                items_xml(&sub)
            )),
            (None, Some(sup)) => Item::Xml(format!(
                "<m:sSup>{e}<m:sup>{}</m:sup></m:sSup>",
                items_xml(&sup)
            )),
            (Some(sub), Some(sup)) => Item::Xml(format!(
                "<m:sSubSup>{e}<m:sub>{}</m:sub><m:sup>{}</m:sup></m:sSubSup>",
                items_xml(&sub),
                items_xml(&sup)
            )),
        }
    }

    /// Argument nach `^`/`_` bzw. eines Befehls: Gruppe oder einzelnes Token.
    fn argument(&mut self, tokens: &[Token], index: usize) -> Result<(Vec<Item>, usize), String> {
        match tokens.get(index) {
            Some(Token::Group(inner)) => Ok((self.sequence(inner)?, index + 1)),
            Some(_) => {
                let mut scratch = Vec::new();
                let (base, next) = self.atom(tokens, index, &mut scratch)?;
                scratch.extend(base.unwrap_or_default());
                Ok((scratch, next))
            }
            None => Err("Argument fehlt".into()),
        }
    }

    fn argument_xml(&mut self, tokens: &[Token], index: usize) -> Result<(String, usize), String> {
        let (items, next) = self.argument(tokens, index)?;
        Ok((items_xml(&items), next))
    }

    /// Ein Grundelement ab `index`. Liefert die Basis für eventuelle Hoch-/Tiefstellung.
    /// Elemente ohne Basis (Leerraum, ignorierte Befehle) werden direkt an `items` angehängt.
    ///
    /// Der gelieferte Folgeindex ist nie größer als `tokens.len()` (Befehle wie `\label` oder
    /// `\begin…\end` am Formelende würden sonst hinter das Ende zeigen), und die Rekursion über
    /// Argumente (`\hat\hat\hat…`) zählt zur Verschachtelungsgrenze.
    fn atom(
        &mut self,
        tokens: &[Token],
        index: usize,
        items: &mut Vec<Item>,
    ) -> Result<(Option<Vec<Item>>, usize), String> {
        if self.depth > MAX_DEPTH {
            return Err("Verschachtelung".into());
        }
        self.depth += 1;
        let result = self.atom_inner(tokens, index, items);
        self.depth -= 1;
        result.map(|(base, next)| (base, next.min(tokens.len())))
    }

    fn atom_inner(
        &mut self,
        tokens: &[Token],
        index: usize,
        items: &mut Vec<Item>,
    ) -> Result<(Option<Vec<Item>>, usize), String> {
        let Some(token) = tokens.get(index) else {
            return Ok((None, index));
        };
        let run = |text: &str| {
            Some(vec![Item::Run {
                text: text.to_string(),
                style: RunStyle::Italic,
            }])
        };
        match token {
            Token::Char(c) => {
                let text = match c {
                    '-' => "−".to_string(),
                    '~' => " ".to_string(),
                    '\'' => "′".to_string(),
                    other => other.to_string(),
                };
                Ok((run(&text), index + 1))
            }
            Token::Group(inner) => {
                let inner = self.sequence(inner)?;
                Ok((Some(inner), index + 1))
            }
            Token::Super | Token::Sub => Ok((Some(Vec::new()), index)),
            Token::Align => {
                if self.in_array {
                    items.push(Item::Run {
                        text: "&".into(),
                        style: RunStyle::Italic,
                    });
                    Ok((None, index + 1))
                } else {
                    Err("&".into())
                }
            }
            Token::NewRow => Err("\\\\".into()),
            Token::Command(name) => self.command(name, tokens, index, items),
        }
    }

    fn command(
        &mut self,
        name: &str,
        tokens: &[Token],
        index: usize,
        items: &mut Vec<Item>,
    ) -> Result<(Option<Vec<Item>>, usize), String> {
        let next = index + 1;
        if ignored(name) {
            return Ok((None, next));
        }
        if let Some(space) = spacing(name) {
            if !space.is_empty() {
                items.push(Item::Run {
                    text: space.into(),
                    style: RunStyle::Italic,
                });
            }
            return Ok((None, next));
        }
        if matches!(name, "label" | "tag") {
            return Ok((None, (next + 1).min(tokens.len())));
        }
        if FUNCTIONS.contains(&name) {
            return Ok((
                Some(vec![Item::Run {
                    text: name.into(),
                    style: RunStyle::Plain,
                }]),
                next,
            ));
        }
        if let Some(chr) = nary_char(name) {
            return self.nary(chr, tokens, next);
        }
        if let Some(chr) = accent_char(name) {
            let (content, after) = self.argument_xml(tokens, next)?;
            return Ok((
                Some(vec![Item::Xml(format!(
                    "<m:acc><m:accPr><m:chr m:val=\"{chr}\"/></m:accPr><m:e>{content}</m:e></m:acc>"
                ))]),
                after,
            ));
        }
        let xml = |text: String| Some(vec![Item::Xml(text)]);
        match name {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let (num, after) = self.argument_xml(tokens, next)?;
                let (den, after) = self.argument_xml(tokens, after)?;
                Ok((
                    xml(format!(
                        "<m:f><m:num>{num}</m:num><m:den>{den}</m:den></m:f>"
                    )),
                    after,
                ))
            }
            "binom" | "dbinom" | "tbinom" => {
                let (num, after) = self.argument_xml(tokens, next)?;
                let (den, after) = self.argument_xml(tokens, after)?;
                Ok((
                    xml(format!(
                        "<m:d><m:e><m:f><m:fPr><m:type m:val=\"noBar\"/></m:fPr><m:num>{num}</m:num><m:den>{den}</m:den></m:f></m:e></m:d>"
                    )),
                    after,
                ))
            }
            "sqrt" => {
                let mut after = next;
                let mut degree = String::new();
                if tokens.get(after) == Some(&Token::Char('[')) {
                    let close = tokens
                        .get(after..)
                        .unwrap_or_default()
                        .iter()
                        .position(|token| *token == Token::Char(']'))
                        .map(|offset| after + offset)
                        .ok_or("\\sqrt[")?;
                    degree = items_xml(
                        &self.sequence(tokens.get(after + 1..close).unwrap_or_default())?,
                    );
                    after = close + 1;
                }
                let (content, after) = self.argument_xml(tokens, after)?;
                let properties = if degree.is_empty() {
                    "<m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/>".to_string()
                } else {
                    format!("<m:deg>{degree}</m:deg>")
                };
                Ok((
                    xml(format!("<m:rad>{properties}<m:e>{content}</m:e></m:rad>")),
                    after,
                ))
            }
            "overline" | "underline" => {
                let (content, after) = self.argument_xml(tokens, next)?;
                let position = if name == "overline" { "top" } else { "bot" };
                Ok((
                    xml(format!(
                        "<m:bar><m:barPr><m:pos m:val=\"{position}\"/></m:barPr><m:e>{content}</m:e></m:bar>"
                    )),
                    after,
                ))
            }
            "overbrace" | "underbrace" => {
                let (content, after) = self.argument_xml(tokens, next)?;
                let (chr, position) = if name == "overbrace" {
                    ("\u{23DE}", "top")
                } else {
                    ("\u{23DF}", "bot")
                };
                Ok((
                    xml(format!(
                        "<m:groupChr><m:groupChrPr><m:chr m:val=\"{chr}\"/><m:pos m:val=\"{position}\"/></m:groupChrPr><m:e>{content}</m:e></m:groupChr>"
                    )),
                    after,
                ))
            }
            "overset" | "underset" | "stackrel" => {
                let (limit, after) = self.argument_xml(tokens, next)?;
                let (content, after) = self.argument_xml(tokens, after)?;
                let element = if name == "underset" {
                    "limLow"
                } else {
                    "limUpp"
                };
                Ok((
                    xml(format!(
                        "<m:{element}><m:e>{content}</m:e><m:lim>{limit}</m:lim></m:{element}>"
                    )),
                    after,
                ))
            }
            "boxed" => {
                let (content, after) = self.argument_xml(tokens, next)?;
                Ok((
                    xml(format!("<m:borderBox><m:e>{content}</m:e></m:borderBox>")),
                    after,
                ))
            }
            "phantom" => {
                let (content, after) = self.argument_xml(tokens, next)?;
                Ok((
                    xml(format!("<m:phant><m:e>{content}</m:e></m:phant>")),
                    after,
                ))
            }
            "text" | "textrm" | "mbox" | "textnormal" | "textit" | "textbf" => {
                let text = group_text(tokens.get(next))?;
                Ok((
                    Some(vec![Item::Run {
                        text,
                        style: RunStyle::Normal,
                    }]),
                    next + 1,
                ))
            }
            "mathrm" | "operatorname" | "mathbf" | "boldsymbol" | "mathit" | "mathbb"
            | "mathcal" | "mathfrak" | "mathsf" | "mathtt" => {
                let text = group_text(tokens.get(next))?;
                let style = match name {
                    "mathbf" => RunStyle::Bold,
                    "boldsymbol" => RunStyle::BoldItalic,
                    "mathit" => RunStyle::Italic,
                    "mathbb" => RunStyle::Script("double-struck"),
                    "mathcal" => RunStyle::Script("script"),
                    "mathfrak" => RunStyle::Script("fraktur"),
                    _ => RunStyle::Plain,
                };
                Ok((Some(vec![Item::Run { text, style }]), next + 1))
            }
            "left" => self.left_right(tokens, next),
            "begin" => self.environment(tokens, next),
            "right" | "middle" | "end" => Err(format!("\\{name}")),
            other => match symbol(other) {
                Some(text) => Ok((
                    Some(vec![Item::Run {
                        text,
                        style: RunStyle::Italic,
                    }]),
                    next,
                )),
                None => Err(format!("\\{other}")),
            },
        }
    }

    fn nary(
        &mut self,
        chr: &str,
        tokens: &[Token],
        mut index: usize,
    ) -> Result<(Option<Vec<Item>>, usize), String> {
        let integral = matches!(chr, "∫" | "∬" | "∭" | "∮");
        let mut under = !integral;
        let mut sub = None;
        let mut sup = None;
        loop {
            match tokens.get(index) {
                Some(Token::Command(name)) if name == "limits" => {
                    under = true;
                    index += 1;
                }
                Some(Token::Command(name)) if name == "nolimits" => {
                    under = false;
                    index += 1;
                }
                Some(Token::Sub) if sub.is_none() => {
                    let (value, next) = self.argument_xml(tokens, index + 1)?;
                    sub = Some(value);
                    index = next;
                }
                Some(Token::Super) if sup.is_none() => {
                    let (value, next) = self.argument_xml(tokens, index + 1)?;
                    sup = Some(value);
                    index = next;
                }
                _ => break,
            }
        }
        // Rumpf: bis zur nächsten Relation bzw. zum Ende der Gruppe
        let index = index.min(tokens.len());
        let rest = tokens.get(index..).unwrap_or_default();
        let end = rest
            .iter()
            .position(is_relation)
            .map(|offset| index + offset)
            .unwrap_or(tokens.len());
        let body = items_xml(&self.sequence(tokens.get(index..end).unwrap_or_default())?);
        let mut properties = format!("<m:chr m:val=\"{chr}\"/>");
        properties.push_str(if under {
            "<m:limLoc m:val=\"undOvr\"/>"
        } else {
            "<m:limLoc m:val=\"subSup\"/>"
        });
        if sub.is_none() {
            properties.push_str("<m:subHide m:val=\"1\"/>");
        }
        if sup.is_none() {
            properties.push_str("<m:supHide m:val=\"1\"/>");
        }
        Ok((
            Some(vec![Item::Xml(format!(
                "<m:nary><m:naryPr>{properties}</m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e>{body}</m:e></m:nary>",
                sub.unwrap_or_default(),
                sup.unwrap_or_default()
            ))]),
            end,
        ))
    }

    fn left_right(
        &mut self,
        tokens: &[Token],
        index: usize,
    ) -> Result<(Option<Vec<Item>>, usize), String> {
        let begin = delimiter_char(tokens.get(index))?;
        let mut depth = 0usize;
        let mut position = index + 1;
        let mut parts: Vec<(usize, usize)> = Vec::new();
        let mut part_start = position;
        let mut separator = String::from("|");
        let end_delimiter;
        loop {
            match tokens.get(position) {
                None => return Err("\\right".into()),
                Some(Token::Command(name)) if name == "left" => {
                    depth += 1;
                    position += 2;
                }
                Some(Token::Command(name)) if name == "right" && depth > 0 => {
                    depth -= 1;
                    position += 2;
                }
                Some(Token::Command(name)) if name == "right" => {
                    parts.push((part_start, position));
                    end_delimiter = delimiter_char(tokens.get(position + 1))?;
                    position += 2;
                    break;
                }
                Some(Token::Command(name)) if name == "middle" && depth == 0 => {
                    parts.push((part_start, position));
                    separator = delimiter_char(tokens.get(position + 1))?;
                    position += 2;
                    part_start = position;
                }
                Some(_) => position += 1,
            }
        }
        let mut properties = String::new();
        if begin != "(" {
            properties.push_str(&format!("<m:begChr m:val=\"{}\"/>", escape(&begin)));
        }
        if separator != "|" {
            properties.push_str(&format!("<m:sepChr m:val=\"{}\"/>", escape(&separator)));
        }
        if end_delimiter != ")" {
            properties.push_str(&format!("<m:endChr m:val=\"{}\"/>", escape(&end_delimiter)));
        }
        let mut xml = String::from("<m:d>");
        if !properties.is_empty() {
            xml.push_str(&format!("<m:dPr>{properties}</m:dPr>"));
        }
        for (start, end) in parts {
            let content = items_xml(&self.sequence(tokens.get(start..end).unwrap_or_default())?);
            xml.push_str(&format!("<m:e>{content}</m:e>"));
        }
        xml.push_str("</m:d>");
        Ok((Some(vec![Item::Xml(xml)]), position.min(tokens.len())))
    }

    fn environment(
        &mut self,
        tokens: &[Token],
        index: usize,
    ) -> Result<(Option<Vec<Item>>, usize), String> {
        let name = group_text(tokens.get(index))?;
        let mut position = index + 1;
        if name == "array" {
            // Spaltenangabe überspringen
            position += 1;
        }
        let start = position;
        let mut depth = 0usize;
        let end = loop {
            match tokens.get(position) {
                None => return Err(format!("\\end{{{name}}}")),
                Some(Token::Command(command)) if command == "begin" => {
                    depth += 1;
                    position += 2;
                }
                Some(Token::Command(command)) if command == "end" => {
                    if depth == 0 {
                        break position;
                    }
                    depth -= 1;
                    position += 2;
                }
                Some(_) => position += 1,
            }
        };
        let after = (end + 2).min(tokens.len());
        let body = tokens.get(start..end).unwrap_or_default();
        let rows: Vec<&[Token]> = body.split(|token| *token == Token::NewRow).collect();
        let rows: Vec<&[Token]> = rows
            .into_iter()
            .enumerate()
            .filter(|(index, row)| !(row.is_empty() && *index > 0))
            .map(|(_, row)| row)
            .collect();
        let matrix = |parser: &mut Parser| -> Result<String, String> {
            let previous = parser.in_array;
            parser.in_array = false;
            let mut xml = String::from("<m:m>");
            for row in &rows {
                xml.push_str("<m:mr>");
                for cell in row.split(|token| *token == Token::Align) {
                    let content = items_xml(&parser.sequence(cell)?);
                    xml.push_str(&format!("<m:e>{content}</m:e>"));
                }
                xml.push_str("</m:mr>");
            }
            xml.push_str("</m:m>");
            parser.in_array = previous;
            Ok(xml)
        };
        let equation_array = |parser: &mut Parser| -> Result<String, String> {
            let previous = parser.in_array;
            parser.in_array = true;
            let mut xml = String::from("<m:eqArr>");
            for row in &rows {
                let content = items_xml(&parser.sequence(row)?);
                xml.push_str(&format!("<m:e>{content}</m:e>"));
            }
            xml.push_str("</m:eqArr>");
            parser.in_array = previous;
            Ok(xml)
        };
        let wrapped = |begin: &str, end: &str, inner: String| {
            let mut properties = String::new();
            if begin != "(" {
                properties.push_str(&format!("<m:begChr m:val=\"{}\"/>", escape(begin)));
            }
            if end != ")" {
                properties.push_str(&format!("<m:endChr m:val=\"{}\"/>", escape(end)));
            }
            format!("<m:d><m:dPr>{properties}</m:dPr><m:e>{inner}</m:e></m:d>")
        };
        let xml = match name.as_str() {
            "matrix" | "smallmatrix" | "array" => matrix(self)?,
            "pmatrix" => wrapped("(", ")", matrix(self)?),
            "bmatrix" => wrapped("[", "]", matrix(self)?),
            "Bmatrix" => wrapped("{", "}", matrix(self)?),
            "vmatrix" => wrapped("|", "|", matrix(self)?),
            "Vmatrix" => wrapped("‖", "‖", matrix(self)?),
            "cases" => wrapped("{", "", equation_array(self)?),
            "aligned" | "gathered" | "split" | "align" | "align*" | "gather" | "gather*"
            | "alignat" | "alignat*" | "eqnarray" | "eqnarray*" | "multline" | "multline*" => {
                equation_array(self)?
            }
            other => return Err(format!("\\begin{{{other}}}")),
        };
        Ok((Some(vec![Item::Xml(xml)]), after))
    }
}

/// LaTeX-Formel → Inhalt eines `m:oMath` (ohne das umgebende Element).
pub fn latex_to_omml(latex: &str) -> Result<String, String> {
    let tokens = tokenize(latex)?;
    let mut parser = Parser {
        depth: 0,
        in_array: false,
    };
    let items = parser.sequence(&tokens)?;
    Ok(items_xml(&items))
}

#[cfg(test)]
mod tests;
