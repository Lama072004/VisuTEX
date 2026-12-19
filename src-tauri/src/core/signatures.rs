//! Signaturen eigener und unbekannter Befehle/Umgebungen (R4).
//!
//! Die Dokument-JSON bleibt unverändert: `rawLatexInline.latex`, `rawLatexBlock.rawLatex`
//! und `environmentBlock.args` sind weiter die einzige Wahrheit. Dieses Modul legt darüber
//! eine Signatur-Schicht:
//!
//! - `collect`/`environment_definitions`: Signaturen aus der Präambel (`\newcommand`,
//!   `\NewDocumentCommand`, `\def`, `\newenvironment`, `\newtcolorbox` …),
//! - `catalog`: mitgelieferter Katalog häufiger Paketbefehle (`command-signatures.json`),
//! - `infer_from_usage`: Ableitung aus der Nutzung im Dokument,
//! - `parse_invocation`: zerlegt einen vorhandenen Aufruf in Argument-Spannen
//!   (Byte-Bereiche im Originaltext, Leerraum gehört zur Außenspanne),
//! - `replace_args`: ersetzt **nur** die geänderten Spannen; alles andere bleibt zeichengleich.
//!
//! Rangfolge bei gleichem Namen: Add-on > Präambel-Definition > Katalog > Nutzung (das Dokument
//! definiert die Bedeutung, daher schlägt seine Definition den Katalog).

use super::escape::escape_latex;
use super::import::{byte_at, latex_to_plain_text, read_group, skip_spaces, strip_groups};
use super::macros::macro_name;
use super::preamble::strip_comments;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Befehl oder Umgebung?
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum SignatureKind {
    Command,
    Environment,
}

/// Woher die Signatur stammt.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SignatureSource {
    Preamble,
    Catalog,
    Addon,
    Usage,
}

/// Art eines Arguments.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ArgKind {
    /// `{…}`
    Mandatory,
    /// `[…]`
    Optional,
    /// `*`
    Star,
    /// einzelnes Zeichen (`t<c>`), Zeichen in `open`
    Token,
    /// frei begrenzt (`r`/`R`/`d`/`D`), Begrenzer in `open`/`close`
    Delimited,
    /// nicht zerlegbar (`v`)
    Verbatim,
    /// nicht zerlegbar (`b`)
    Body,
}

/// Feldtyp für die Oberfläche (aus festen Regeln, nie geraten).
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FieldType {
    /// Klartext, solange der Rückweg exakt ist (siehe `is_plain_text_value`)
    #[default]
    Text,
    Latex,
    Number,
    Length,
    Color,
    /// Marke (`\label`/`\ref`)
    Label,
    /// Literaturschlüssel
    Cite,
    /// Dateiname
    File,
    Choice,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArgSpec {
    pub kind: ArgKind,
    /// Darf fehlen (`[…]`, `*`, `t`, `d`/`D`)?
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub field: FieldType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Zeichen bzw. öffnender Begrenzer (`Token`/`Delimited`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

impl ArgSpec {
    fn new(kind: ArgKind, optional: bool, label: String, field: FieldType) -> Self {
        Self {
            kind,
            optional,
            label,
            field,
            default: None,
            open: None,
            close: None,
            choices: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Signature {
    /// Name ohne Backslash
    pub name: String,
    pub kind: SignatureKind,
    pub args: Vec<ArgSpec>,
    pub source: SignatureSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Rumpf der Definition (nur Anzeige)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// `false`: Form nicht zerlegbar (z. B. `\def\x#1.`, `v`, `b`) – ganzer Befehl als Code
    pub supported: bool,
}

/// Eine Argument-Spanne eines vorhandenen Aufrufs. Alle Bereiche sind Byte-Offsets im Originaltext.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArgSpan {
    /// Index in `Signature::args`; `None` = überzählige Gruppe (schreibgeschützt)
    pub index: Option<usize>,
    pub kind: ArgKind,
    /// `false`: optionales Argument kommt im Aufruf nicht vor (leere Spanne an der Einfügestelle)
    pub present: bool,
    /// Außenspanne inkl. Klammern und vorangehendem Leerraum
    pub outer: (usize, usize),
    /// Inhalt ohne Klammern
    pub inner: (usize, usize),
    /// Inhalt als Text
    pub value: String,
    /// Klartextfeld möglich (Rückweg exakt)?
    pub plain: bool,
    /// Der Inhalt als Klartext (nur wenn `plain`); das Frontend maskiert nie selbst
    pub plain_text: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Invocation {
    pub name: String,
    pub kind: SignatureKind,
    pub spans: Vec<ArgSpan>,
    /// Rest hinter dem letzten Argument (Umgebung: Inhalt und `\end`)
    pub trailing: (usize, usize),
}

/// Änderung eines Arguments: `value = None` entfernt ein optionales Argument.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArgChange {
    pub index: usize,
    pub value: Option<String>,
    /// `true`: `value` ist Klartext; Rust maskiert ihn (`escape_latex`) vor dem Einsetzen
    #[serde(default)]
    pub plain: bool,
}

// ------------------------------------------------------------------ Hilfen

/// Entspricht ein Wert exakt dem Rückweg Klartext → LaTeX? Dann reicht ein Textfeld.
pub fn is_plain_text_value(value: &str) -> bool {
    escape_latex(&latex_to_plain_text(value)) == value
}

fn is_name_char(character: char) -> bool {
    character.is_ascii_alphabetic() || character == '@'
}

/// Leerraum zwischen Argumenten: Leerzeichen, Tabs und (optional) ein einzelner Zeilenumbruch.
fn skip_ws(text: &str, mut index: usize, allow_newline: bool) -> usize {
    let bytes = text.as_bytes();
    let mut newlines = 0;
    while index < bytes.len() {
        match bytes[index] {
            b' ' | b'\t' | b'\r' => index += 1,
            b'\n' if allow_newline && newlines == 0 => {
                newlines += 1;
                index += 1;
            }
            _ => break,
        }
    }
    index
}

/// Einzelnes ASCII-Zeichen als Begrenzer (kein Backslash); sonst `None`. Add-on-Signaturen
/// (R4-j) müssen dieselbe Regel beim Prüfen des Manifests anwenden.
pub fn ascii_delimiter(text: Option<&str>) -> Option<u8> {
    let mut bytes = text?.bytes();
    let first = bytes.next()?;
    (bytes.next().is_none() && first.is_ascii() && first != b'\\' && !first.is_ascii_control())
        .then_some(first)
}

fn position_label(kind: ArgKind, index: usize) -> String {
    match kind {
        ArgKind::Mandatory => format!("Argument {index}"),
        ArgKind::Optional if index == 1 => "Optionen".into(),
        ArgKind::Optional => format!("Optionen {index}"),
        ArgKind::Star => "Sternvariante".into(),
        ArgKind::Token => "Zusatz".into(),
        ArgKind::Delimited => format!("Klammerargument {index}"),
        ArgKind::Verbatim | ArgKind::Body => format!("Argument {index}"),
    }
}

// --------------------------------------------------------- Präambel: Befehle

/// Feldtyp des Arguments `#index` aus dem Rumpf – nur feste Regeln, nie geraten.
fn field_from_body(body: &str, index: usize) -> FieldType {
    let needle = format!("#{index}");
    for (position, _) in body.match_indices(&needle) {
        if let Some(field) = field_at(body, position, needle.len()) {
            return field;
        }
    }
    FieldType::Text
}

fn field_at(body: &str, position: usize, length: usize) -> Option<FieldType> {
    let before = &body[..position];
    for (prefix, field) in [
        ("width=", FieldType::Length),
        ("height=", FieldType::Length),
        ("scale=", FieldType::Number),
    ] {
        if before.ends_with(prefix) {
            return Some(field);
        }
    }
    // Umschließende Gruppe suchen: `\befehl{#n}` (Gruppeninhalt ist genau das Argument).
    let bytes = before.as_bytes();
    let mut depth = 0usize;
    let mut open = None;
    for index in (0..bytes.len()).rev() {
        let escaped = index > 0 && bytes[index - 1] == b'\\';
        match bytes[index] {
            b'}' if !escaped => depth += 1,
            b'{' if !escaped => {
                if depth == 0 {
                    open = Some(index);
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    let open = open?;
    if !before[open + 1..].trim().is_empty()
        || !body[position + length..].trim_start().starts_with('}')
    {
        return None;
    }
    let mut head = &body[..open];
    // `\textcolor[rgb]{#1}`: Optionen überspringen
    while head.ends_with(']') {
        let start = head.rfind('[')?;
        head = &head[..start];
    }
    let head = head.strip_suffix('*').unwrap_or(head);
    // Zeichenweise rückwärts: Mehrbyte-Zeichen vor dem Befehl dürfen nicht zerschnitten werden.
    let (name_start, separator) = head.char_indices().rev().find(|(_, c)| !is_name_char(*c))?;
    let name = &head[name_start + separator.len_utf8()..];
    if separator != '\\' || name.is_empty() {
        return None;
    }
    Some(match name {
        "label" | "ref" | "eqref" | "pageref" | "autoref" | "cref" | "Cref" | "nameref" => {
            FieldType::Label
        }
        n if super::export::CITE_COMMANDS.contains(&n) => FieldType::Cite,
        "includegraphics" | "input" | "include" | "includepdf" => FieldType::File,
        "textcolor" | "color" | "colorbox" | "pagecolor" => FieldType::Color,
        "hspace" | "vspace" | "hskip" | "vskip" => FieldType::Length,
        "num" | "SI" | "ang" | "qty" => FieldType::Number,
        _ => return None,
    })
}

/// Argumente aus `\newcommand`-Zahl und Vorgabe.
fn newcommand_args(count: usize, default: Option<String>, body: &str) -> Vec<ArgSpec> {
    let mut args = Vec::new();
    for index in 1..=count.min(9) {
        let optional_first = index == 1 && default.is_some();
        let kind = if optional_first {
            ArgKind::Optional
        } else {
            ArgKind::Mandatory
        };
        let mut arg = ArgSpec::new(
            kind,
            optional_first,
            position_label(kind, index),
            field_from_body(body, index),
        );
        if optional_first {
            arg.default = default.clone();
        }
        args.push(arg);
    }
    args
}

/// Zerlegt eine xparse-Spezifikation (`m o O{x} s t+ r() R(){x} d<> D<>{x}`).
/// Liefert die Argumente und ob die gesamte Spezifikation zerlegbar war.
pub fn parse_xparse_spec(spec: &str, body: Option<&str>) -> (Vec<ArgSpec>, bool) {
    let mut args: Vec<ArgSpec> = Vec::new();
    let mut supported = true;
    let mut position = 0;
    let characters: Vec<(usize, char)> = spec.char_indices().collect();
    let mut cursor = 0;
    let field = |index: usize| body.map_or(FieldType::Text, |b| field_from_body(b, index));
    while cursor < characters.len() {
        let (byte, character) = characters[cursor];
        cursor += 1;
        let index = args.len() + 1;
        let take_char = |cursor: &mut usize| -> Option<char> {
            let value = characters.get(*cursor).map(|(_, c)| *c);
            if value.is_some() {
                *cursor += 1;
            }
            value
        };
        match character {
            c if c.is_whitespace() || c == '+' || c == '!' => {}
            '>' => {
                // Argumentprozessor `>{…}` überspringen
                match read_group(spec, byte + 1, b'{', b'}') {
                    Some((_, end)) => {
                        while cursor < characters.len() && characters[cursor].0 < end {
                            cursor += 1;
                        }
                    }
                    None => {
                        supported = false;
                        break;
                    }
                }
            }
            'm' => args.push(ArgSpec::new(
                ArgKind::Mandatory,
                false,
                position_label(ArgKind::Mandatory, index),
                field(index),
            )),
            'o' | 'O' => {
                let mut arg = ArgSpec::new(
                    ArgKind::Optional,
                    true,
                    position_label(ArgKind::Optional, index),
                    field(index),
                );
                if character == 'O' {
                    let Some((value, end)) = characters
                        .get(cursor)
                        .and_then(|(b, _)| read_group(spec, *b, b'{', b'}'))
                    else {
                        supported = false;
                        break;
                    };
                    arg.default = Some(value.to_string());
                    while cursor < characters.len() && characters[cursor].0 < end {
                        cursor += 1;
                    }
                }
                args.push(arg);
            }
            's' => args.push(ArgSpec::new(
                ArgKind::Star,
                true,
                position_label(ArgKind::Star, index),
                FieldType::Text,
            )),
            't' => {
                let Some(token) = take_char(&mut cursor).filter(char::is_ascii) else {
                    supported = false;
                    break;
                };
                let mut arg = ArgSpec::new(
                    ArgKind::Token,
                    true,
                    position_label(ArgKind::Token, index),
                    FieldType::Text,
                );
                arg.open = Some(token.to_string());
                args.push(arg);
            }
            'r' | 'R' | 'd' | 'D' => {
                let open = take_char(&mut cursor).filter(char::is_ascii);
                let close = take_char(&mut cursor).filter(char::is_ascii);
                let (Some(open), Some(close)) = (open, close) else {
                    supported = false;
                    break;
                };
                if open == close || open == '\\' || close == '\\' {
                    supported = false;
                    break;
                }
                let mut arg = ArgSpec::new(
                    ArgKind::Delimited,
                    matches!(character, 'd' | 'D'),
                    position_label(ArgKind::Delimited, index),
                    field(index),
                );
                arg.open = Some(open.to_string());
                arg.close = Some(close.to_string());
                if matches!(character, 'R' | 'D') {
                    let Some((value, end)) = characters
                        .get(cursor)
                        .and_then(|(b, _)| read_group(spec, *b, b'{', b'}'))
                    else {
                        supported = false;
                        break;
                    };
                    arg.default = Some(value.to_string());
                    while cursor < characters.len() && characters[cursor].0 < end {
                        cursor += 1;
                    }
                }
                args.push(arg);
            }
            // e/E (Verzierungen), v (wörtlich), b (Rumpf), Unbekanntes: nicht zerlegbar
            _ => {
                supported = false;
                break;
            }
        }
        position += 1;
        if position > 30 {
            supported = false;
            break;
        }
    }
    if args.len() > 20 {
        args.truncate(20);
        supported = false;
    }
    (args, supported)
}

fn shorten(text: &str) -> String {
    text.chars().take(500).collect()
}

/// Signaturen aller Befehle und Umgebungen, die die Präambel definiert.
pub fn collect(preamble: &str) -> Vec<Signature> {
    let text = strip_comments(preamble);
    let mut signatures: Vec<Signature> = Vec::new();
    let mut push = |signature: Signature| {
        signatures.retain(|existing| {
            !(existing.name == signature.name && existing.kind == signature.kind)
        });
        signatures.push(signature);
    };
    let mut offset = 0;
    while let Some(found) = text[offset..].find('\\') {
        let start = offset + found;
        offset = start + 1;
        let command: String = text[start + 1..]
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        let after = start + 1 + command.len();
        match command.as_str() {
            "newcommand" | "renewcommand" | "providecommand" | "DeclareRobustCommand" => {
                let mut index = after;
                if byte_at(&text, index) == Some(b'*') {
                    index += 1;
                }
                let Some((name, name_end)) = macro_name(&text, index) else {
                    continue;
                };
                index = skip_spaces(&text, name_end, true);
                let mut count = 0;
                let mut default = None;
                if let Some((value, end)) = read_group(&text, index, b'[', b']') {
                    count = value.trim().parse().unwrap_or(0);
                    index = skip_spaces(&text, end, true);
                    if let Some((value, end)) = read_group(&text, index, b'[', b']') {
                        default = Some(value.to_string());
                        index = skip_spaces(&text, end, true);
                    }
                }
                if let Some((body, end)) = read_group(&text, index, b'{', b'}') {
                    push(Signature {
                        args: newcommand_args(count, default, body),
                        name,
                        kind: SignatureKind::Command,
                        source: SignatureSource::Preamble,
                        label: None,
                        group: None,
                        body: Some(shorten(body.trim())),
                        supported: true,
                    });
                    offset = end;
                }
            }
            "NewDocumentCommand"
            | "RenewDocumentCommand"
            | "ProvideDocumentCommand"
            | "DeclareDocumentCommand" => {
                let Some((name, name_end)) = macro_name(&text, after) else {
                    continue;
                };
                let index = skip_spaces(&text, name_end, true);
                let Some((spec, spec_end)) = read_group(&text, index, b'{', b'}') else {
                    continue;
                };
                let index = skip_spaces(&text, spec_end, true);
                let Some((body, end)) = read_group(&text, index, b'{', b'}') else {
                    continue;
                };
                let (args, supported) = parse_xparse_spec(spec, Some(body));
                push(Signature {
                    name,
                    kind: SignatureKind::Command,
                    args,
                    source: SignatureSource::Preamble,
                    label: None,
                    group: None,
                    body: Some(shorten(body.trim())),
                    supported,
                });
                offset = end;
            }
            "def" | "gdef" | "edef" | "xdef" => {
                let Some((name, name_end)) = macro_name(&text, after) else {
                    continue;
                };
                // Parametertext bis zur öffnenden Klammer des Rumpfs
                let Some(brace) = text[name_end..].find('{').map(|i| name_end + i) else {
                    continue;
                };
                let parameters = text[name_end..brace].trim();
                if parameters.len() > 40 || parameters.contains("\n\n") {
                    continue;
                }
                let Some((body, end)) = read_group(&text, brace, b'{', b'}') else {
                    continue;
                };
                let numbered = parameters.len() % 2 == 0
                    && parameters
                        .as_bytes()
                        .chunks(2)
                        .enumerate()
                        .all(|(i, pair)| pair[0] == b'#' && pair[1] == b'1' + i as u8);
                let (args, supported) = if numbered {
                    (newcommand_args(parameters.len() / 2, None, body), true)
                } else {
                    (Vec::new(), false)
                };
                push(Signature {
                    name,
                    kind: SignatureKind::Command,
                    args,
                    source: SignatureSource::Preamble,
                    label: None,
                    group: None,
                    body: Some(shorten(body.trim())),
                    supported,
                });
                offset = end;
            }
            _ => {}
        }
    }
    for definition in environment_definitions(preamble) {
        let (args, supported) = definition.arguments();
        push(Signature {
            name: definition.name,
            kind: SignatureKind::Environment,
            args,
            source: SignatureSource::Preamble,
            label: None,
            group: None,
            body: None,
            supported,
        });
    }
    signatures
}

// ------------------------------------------------------- Präambel: Umgebungen

/// Eine in der Präambel definierte Umgebung (eine Quelle für Import und Signaturen).
#[derive(Clone, Debug, PartialEq)]
pub struct EnvironmentDefinition {
    pub name: String,
    pub command: &'static str,
    /// Anzahl der Pflichtargumente (wie der Import sie liest)
    pub mandatory: usize,
    /// Genau ein optionales Argument davor?
    pub optional: bool,
    /// xparse-/tcolorbox-Spezifikation, falls vorhanden
    pub spec: Option<String>,
    /// Vorgabe des optionalen Arguments (`\newenvironment{x}[2][vorgabe]`)
    pub default: Option<String>,
}

impl EnvironmentDefinition {
    /// Argumente in Aufrufreihenfolge.
    pub fn arguments(&self) -> (Vec<ArgSpec>, bool) {
        if let Some(spec) = &self.spec {
            return parse_xparse_spec(spec, None);
        }
        let mut args = Vec::new();
        if self.optional {
            let mut arg = ArgSpec::new(
                ArgKind::Optional,
                true,
                position_label(ArgKind::Optional, 1),
                FieldType::Text,
            );
            arg.default = self.default.clone();
            args.push(arg);
        }
        for _ in 0..self.mandatory {
            let index = args.len() + 1;
            args.push(ArgSpec::new(
                ArgKind::Mandatory,
                false,
                position_label(ArgKind::Mandatory, index),
                FieldType::Text,
            ));
        }
        (args, true)
    }
}

/// Eigene Umgebungen der Präambel (`\newenvironment`, `\newtcolorbox`, `\newtheorem` …),
/// in der Reihenfolge der Erkennung (spätere Definitionen überschreiben frühere).
pub fn environment_definitions(preamble: &str) -> Vec<EnvironmentDefinition> {
    let text = strip_comments(preamble);
    let mut result = Vec::new();
    for command in [
        "\\newtcolorbox",
        "\\renewtcolorbox",
        "\\DeclareTColorBox",
        "\\NewTColorBox",
        "\\newenvironment",
        "\\renewenvironment",
        "\\NewDocumentEnvironment",
        "\\newtheorem",
        "\\declaretheorem",
        "\\newtcbtheorem",
    ] {
        let mut offset = 0;
        while let Some(found) = text[offset..].find(command) {
            let start = offset + found + command.len();
            offset = start;
            if text[start..].starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            let mut index = skip_spaces(&text, start, true);
            if byte_at(&text, index) == Some(b'*') {
                index = skip_spaces(&text, index + 1, true);
            }
            // \newtcolorbox[init options]{name}
            if byte_at(&text, index) == Some(b'[') {
                match read_group(&text, index, b'[', b']') {
                    Some((_, end)) => index = skip_spaces(&text, end, true),
                    None => continue,
                }
            }
            let Some((name, name_end)) = read_group(&text, index, b'{', b'}') else {
                continue;
            };
            let name = name.trim().to_string();
            if !super::export::is_environment_name(&name) {
                continue;
            }
            let after = skip_spaces(&text, name_end, true);
            let mut spec = None;
            let mut default = None;
            let (mandatory, optional) = match command {
                "\\newtheorem" | "\\declaretheorem" => (0, true),
                "\\newtcbtheorem" => (2, true),
                "\\NewDocumentEnvironment" | "\\DeclareTColorBox" | "\\NewTColorBox" => {
                    // Argumentspezifikation {O{…} m}
                    let raw = read_group(&text, after, b'{', b'}')
                        .map(|(spec, _)| spec)
                        .unwrap_or("");
                    spec = Some(raw.to_string());
                    let stripped = strip_groups(raw);
                    (stripped.matches('m').count(), stripped.contains(['o', 'O']))
                }
                _ => {
                    // \newenvironment{name}[n][default]{…}{…}
                    let mut count = 0;
                    let mut optional = false;
                    if let Some((value, end)) = read_group(&text, after, b'[', b']') {
                        count = value.trim().parse::<usize>().unwrap_or(0);
                        let next = skip_spaces(&text, end, true);
                        if byte_at(&text, next) == Some(b'[') {
                            optional = true;
                            count = count.saturating_sub(1);
                            default =
                                read_group(&text, next, b'[', b']').map(|(v, _)| v.to_string());
                        }
                    }
                    (count, optional)
                }
            };
            result.push(EnvironmentDefinition {
                name,
                command,
                mandatory,
                optional,
                spec,
                default,
            });
        }
    }
    result
}

// ------------------------------------------------------------------ Katalog

#[derive(Deserialize)]
struct CatalogEntry {
    name: String,
    kind: SignatureKind,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    group: Option<String>,
    args: Vec<ArgSpec>,
}

const CATALOG: &str = include_str!("../../../src/latex/command-signatures.json");

/// Mitgelieferter Katalog häufiger Paketbefehle.
pub fn catalog() -> Vec<Signature> {
    serde_json::from_str::<Vec<CatalogEntry>>(CATALOG)
        .unwrap_or_default()
        .into_iter()
        .map(|entry| Signature {
            name: entry.name,
            kind: entry.kind,
            args: entry.args,
            source: SignatureSource::Catalog,
            label: entry.label,
            group: entry.group,
            body: None,
            supported: true,
        })
        .collect()
}

// ------------------------------------------------------------------ Nutzung

/// Name und Ende des Kopfs (`\name` bzw. `\begin{name}`) eines Aufrufs.
fn head_of(latex: &str) -> Option<(String, SignatureKind, usize)> {
    let rest = latex.strip_prefix('\\')?;
    if let Some(after) = rest.strip_prefix("begin") {
        let trimmed = after.trim_start_matches([' ', '\t']);
        if trimmed.starts_with('{') {
            let offset = 1 + "begin".len() + (after.len() - trimmed.len());
            let (name, end) = read_group(trimmed, 0, b'{', b'}')?;
            let name = name.trim();
            return (!name.is_empty() && !name.contains(['\\', '{', '}', '\n']))
                .then(|| (name.to_string(), SignatureKind::Environment, offset + end));
        }
    }
    let name: String = rest.chars().take_while(|c| is_name_char(*c)).collect();
    (!name.is_empty()).then(|| {
        let end = 1 + name.len();
        (name, SignatureKind::Command, end)
    })
}

/// Muster der direkt folgenden Argumente: `*`, `o` (`[…]`), `m` (`{…}`).
fn usage_pattern(latex: &str, mut position: usize, allow_newline: bool) -> String {
    let mut pattern = String::new();
    while pattern.len() < 9 {
        let probe = skip_ws(latex, position, allow_newline);
        match byte_at(latex, probe) {
            Some(b'*') if pattern.is_empty() => {
                pattern.push('*');
                position = probe + 1;
            }
            Some(b'[') => match read_group(latex, probe, b'[', b']') {
                Some((_, end)) => {
                    pattern.push('o');
                    position = end;
                }
                None => break,
            },
            Some(b'{') => match read_group(latex, probe, b'{', b'}') {
                Some((_, end)) => {
                    pattern.push('m');
                    position = end;
                }
                None => break,
            },
            _ => break,
        }
    }
    pattern
}

fn signature_from_pattern(name: &str, kind: SignatureKind, pattern: &str) -> Signature {
    let mut args = Vec::new();
    for symbol in pattern.chars() {
        let index = args.len() + 1;
        args.push(match symbol {
            '*' => ArgSpec::new(
                ArgKind::Star,
                true,
                position_label(ArgKind::Star, index),
                FieldType::Text,
            ),
            'o' => ArgSpec::new(
                ArgKind::Optional,
                true,
                position_label(ArgKind::Optional, index),
                FieldType::Text,
            ),
            _ => ArgSpec::new(
                ArgKind::Mandatory,
                false,
                position_label(ArgKind::Mandatory, index),
                FieldType::Text,
            ),
        });
    }
    Signature {
        name: name.to_string(),
        kind,
        args,
        source: SignatureSource::Usage,
        label: None,
        group: None,
        body: None,
        supported: true,
    }
}

/// Signaturen für Befehle/Umgebungen ohne Definition: das häufigste Argumentmuster der Nutzung.
/// (Eine konkrete Stelle wird immer nach ihren tatsächlichen Gruppen zerlegt; die abgeleitete
/// Signatur dient dem Einfügen neuer Stellen.)
pub fn infer_from_usage(snippets: &[String]) -> Vec<Signature> {
    let mut counts: BTreeMap<(String, SignatureKind), BTreeMap<String, usize>> = BTreeMap::new();
    for snippet in snippets {
        let Some((name, kind, end)) = head_of(snippet.trim_start()) else {
            continue;
        };
        let pattern = usage_pattern(snippet.trim_start(), end, kind == SignatureKind::Command);
        *counts
            .entry((name, kind))
            .or_default()
            .entry(pattern)
            .or_default() += 1;
    }
    counts
        .into_iter()
        .filter_map(|((name, kind), patterns)| {
            let (pattern, _) = patterns
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?;
            Some(signature_from_pattern(&name, kind, &pattern))
        })
        .collect()
}

/// Aufrufe unbekannter Befehle/Umgebungen im Dokument (`rawLatexInline`, `rawLatexBlock`).
pub fn usage_snippets(document: &Value) -> Vec<String> {
    fn walk(node: &Value, out: &mut Vec<String>) {
        let attrs = node.get("attrs");
        match node.get("type").and_then(Value::as_str) {
            Some("rawLatexInline") => {
                if let Some(latex) = attrs.and_then(|a| a.get("latex")).and_then(Value::as_str) {
                    out.push(latex.to_string());
                }
            }
            Some("rawLatexBlock") => {
                if let Some(raw) = attrs
                    .and_then(|a| a.get("rawLatex"))
                    .and_then(Value::as_str)
                    .filter(|raw| raw.trim_start().starts_with("\\begin"))
                {
                    out.push(raw.trim_start().to_string());
                }
            }
            _ => {}
        }
        if let Some(children) = node.get("content").and_then(Value::as_array) {
            for child in children {
                walk(child, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(document, &mut out);
    out
}

/// Alle bekannten Signaturen: Add-on > Präambel > Katalog > Nutzung.
pub fn all_signatures(preamble: &str, document: &Value, addon: Vec<Signature>) -> Vec<Signature> {
    let mut result: Vec<Signature> = Vec::new();
    let layers = [
        addon,
        collect(preamble),
        catalog(),
        infer_from_usage(&usage_snippets(document)),
    ];
    for layer in layers {
        for signature in layer {
            if !result
                .iter()
                .any(|known| known.name == signature.name && known.kind == signature.kind)
            {
                result.push(signature);
            }
        }
    }
    result
}

// ------------------------------------------------------------ Add-ons (R4-j)

/// Befehl bzw. Umgebung aus einem Add-on-Manifest (`latexCommands`): reine Daten – Name, Art, Argumente
/// mit Feldtyp/Beschriftung/Vorgabe. Der Name `commands` gehört den Code-Add-ons (R1), daher eigenes Feld.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LatexCommandSpec {
    pub name: String,
    #[serde(default = "default_kind")]
    pub kind: SignatureKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Gruppe im Menüband (leer = Name des Add-ons)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    pub args: Vec<ArgSpec>,
}

fn default_kind() -> SignatureKind {
    SignatureKind::Command
}

pub const MAX_ADDON_COMMANDS: usize = 50;
pub const MAX_ADDON_ARGS: usize = 9;

/// Beschriftung: ohne Steuerzeichen, gekürzt.
fn clean_label(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Wert, der als Vorgabe/Auswahl in ein Argument eingesetzt wird: kurz, Klammern ausgeglichen, **kein**
/// Befehl (`\`) und kein `%`/`#` – ein Add-on kann darüber keinen Code einschleusen.
fn safe_value(value: &str) -> bool {
    value.chars().count() <= 200
        && !value.contains(['\\', '%', '#', '\n', '\r'])
        && super::export::is_balanced(value)
}

/// Prüft und bereinigt `latexCommands` eines Manifests (Fehlertext auf Deutsch).
pub fn validate_addon_commands(specs: &mut [LatexCommandSpec]) -> Result<(), String> {
    if specs.len() > MAX_ADDON_COMMANDS {
        return Err(format!(
            "latexCommands: höchstens {MAX_ADDON_COMMANDS} Befehle."
        ));
    }
    let mut seen: Vec<(String, SignatureKind)> = Vec::new();
    for spec in specs.iter_mut() {
        let name = spec.name.trim().trim_start_matches('\\').to_string();
        // Review N11: keine internen `@`-Befehle (nur in Paketen/`\makeatletter` aufrufbar)
        let valid_name = match spec.kind {
            SignatureKind::Command => {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphabetic())
            }
            SignatureKind::Environment => super::export::is_environment_name(&name),
        };
        if !valid_name || name.chars().count() > 40 {
            return Err(format!(
                "latexCommands: ungültiger Name „{}“ (Befehle: Buchstaben, Umgebungen: Buchstaben, Ziffern, * und -; höchstens 40 Zeichen).",
                clean_label(&spec.name, 40)
            ));
        }
        if seen.contains(&(name.clone(), spec.kind)) {
            return Err(format!("latexCommands: „{name}“ ist doppelt."));
        }
        seen.push((name.clone(), spec.kind));
        spec.name = name;
        if spec.args.len() > MAX_ADDON_ARGS {
            return Err(format!(
                "latexCommands: „{}“ hat mehr als {MAX_ADDON_ARGS} Argumente.",
                spec.name
            ));
        }
        spec.label = spec
            .label
            .as_deref()
            .map(|label| clean_label(label, 80))
            .filter(|label| !label.is_empty());
        spec.group = spec
            .group
            .as_deref()
            .map(|group| clean_label(group, 80))
            .filter(|group| !group.is_empty());
        for (index, arg) in spec.args.iter_mut().enumerate() {
            arg.label = clean_label(&arg.label, 80);
            if arg.label.is_empty() {
                arg.label = position_label(arg.kind, index + 1);
            }
            if matches!(arg.kind, ArgKind::Verbatim | ArgKind::Body) {
                return Err(format!(
                    "latexCommands: „{}“: Argumentart „verbatim“/„body“ ist nicht erlaubt.",
                    spec.name
                ));
            }
            // Review N11: Pflichtargumente sind nie optional; Klammerargumente behalten die Angabe
            // (`d()` optional, `r()` Pflicht), alle anderen sind immer optional.
            match arg.kind {
                ArgKind::Optional | ArgKind::Star | ArgKind::Token => arg.optional = true,
                ArgKind::Mandatory => arg.optional = false,
                _ => {}
            }
            // Begrenzer: dieselbe Regel wie beim Lesen der Präambel (ein ASCII-Zeichen, kein `\`)
            match arg.kind {
                ArgKind::Token => {
                    if ascii_delimiter(arg.open.as_deref()).is_none() {
                        return Err(format!(
                            "latexCommands: „{}“: Zusatzzeichen muss ein einzelnes Zeichen sein.",
                            spec.name
                        ));
                    }
                    arg.close = None;
                }
                ArgKind::Delimited => {
                    let open = ascii_delimiter(arg.open.as_deref());
                    let close = ascii_delimiter(arg.close.as_deref());
                    if open.is_none() || close.is_none() || open == close {
                        return Err(format!(
                            "latexCommands: „{}“: Klammerargument braucht zwei verschiedene einzelne Zeichen.",
                            spec.name
                        ));
                    }
                }
                _ => {
                    arg.open = None;
                    arg.close = None;
                }
            }
            if let Some(default) = &arg.default {
                if !safe_value(default) {
                    return Err(format!(
                        "latexCommands: „{}“: Vorgabe „{}“ ist nicht erlaubt (höchstens 200 Zeichen, ohne \\, % und #).",
                        spec.name,
                        clean_label(default, 40)
                    ));
                }
            }
            if arg.choices.len() > 50 || !arg.choices.iter().all(|choice| safe_value(choice)) {
                return Err(format!(
                    "latexCommands: „{}“: Auswahlwerte ungültig (höchstens 50, ohne \\, % und #).",
                    spec.name
                ));
            }
        }
    }
    Ok(())
}

/// Signaturen aus geprüften `latexCommands` (Quelle Add-on, höchste Rangstufe in `all_signatures`).
pub fn addon_signatures(specs: &[LatexCommandSpec], addon_name: &str) -> Vec<Signature> {
    specs
        .iter()
        .map(|spec| Signature {
            name: spec.name.clone(),
            kind: spec.kind,
            args: spec.args.clone(),
            source: SignatureSource::Addon,
            label: spec.label.clone(),
            group: spec
                .group
                .clone()
                .or_else(|| Some(addon_name.to_string()).filter(|name| !name.is_empty())),
            body: None,
            supported: true,
        })
        .collect()
}

// ------------------------------------------------------------ Zerlegen

/// Zerlegt einen vorhandenen Aufruf nach der Signatur. `None`, wenn die Form nicht passt
/// (dann bleibt der Code-Dialog).
pub fn parse_invocation(latex: &str, signature: &Signature) -> Option<Invocation> {
    if !signature.supported {
        return None;
    }
    let (name, kind, head_end) = head_of(latex)?;
    if name != signature.name || kind != signature.kind {
        return None;
    }
    let allow_newline = kind == SignatureKind::Command;
    let mut spans = Vec::new();
    let mut position = head_end;
    for (index, arg) in signature.args.iter().enumerate() {
        let probe = skip_ws(latex, position, allow_newline);
        let found: Option<(usize, usize, usize)> = match arg.kind {
            ArgKind::Star | ArgKind::Token => {
                let expected = match arg.kind {
                    ArgKind::Star => "*",
                    _ => arg.open.as_deref().unwrap_or(""),
                };
                (!expected.is_empty() && latex[probe..].starts_with(expected))
                    .then(|| (probe, probe + expected.len(), probe + expected.len()))
            }
            ArgKind::Optional => {
                read_group(latex, probe, b'[', b']').map(|(_, end)| (probe + 1, end - 1, end))
            }
            ArgKind::Mandatory => {
                let group =
                    read_group(latex, probe, b'{', b'}').map(|(_, end)| (probe + 1, end - 1, end));
                if group.is_none() {
                    return None;
                }
                group
            }
            ArgKind::Delimited => {
                // Nur einzelne, verschiedene ASCII-Begrenzer (sonst würde `read_group` mitten in
                // einem Mehrbyte-Zeichen schneiden).
                let open = ascii_delimiter(arg.open.as_deref())?;
                let close = ascii_delimiter(arg.close.as_deref())?;
                if open == close {
                    return None;
                }
                let group = if byte_at(latex, probe) == Some(open) {
                    read_group(latex, probe, open, close).map(|(_, end)| (probe + 1, end - 1, end))
                } else {
                    None
                };
                if group.is_none() && !arg.optional {
                    return None;
                }
                group
            }
            ArgKind::Verbatim | ArgKind::Body => return None,
        };
        match found {
            Some((inner_start, inner_end, end)) => {
                let value = latex.get(inner_start..inner_end)?.to_string();
                let plain = matches!(arg.kind, ArgKind::Mandatory | ArgKind::Optional)
                    && is_plain_text_value(&value);
                spans.push(ArgSpan {
                    index: Some(index),
                    kind: arg.kind,
                    present: true,
                    outer: (position, end),
                    inner: (inner_start, inner_end),
                    plain,
                    plain_text: plain.then(|| latex_to_plain_text(&value)),
                    value,
                });
                position = end;
            }
            None => spans.push(ArgSpan {
                index: Some(index),
                kind: arg.kind,
                present: false,
                outer: (position, position),
                inner: (position, position),
                value: String::new(),
                plain: false,
                plain_text: None,
            }),
        }
    }
    // Überzählige Gruppen direkt hinter den Argumenten (Import fasst sie in den Chip) – nur Befehle
    if kind == SignatureKind::Command {
        for _ in 0..20 {
            let probe = skip_ws(latex, position, true);
            let (open, close, kind) = match byte_at(latex, probe) {
                Some(b'{') => (b'{', b'}', ArgKind::Mandatory),
                Some(b'[') => (b'[', b']', ArgKind::Optional),
                _ => break,
            };
            let Some((value, end)) = read_group(latex, probe, open, close) else {
                break;
            };
            spans.push(ArgSpan {
                index: None,
                kind,
                present: true,
                outer: (position, end),
                inner: (probe + 1, end - 1),
                value: value.to_string(),
                plain: false,
                plain_text: None,
            });
            position = end;
        }
    }
    Some(Invocation {
        name,
        kind,
        spans,
        trailing: (position, latex.len()),
    })
}

/// Zerlegt einen Aufruf mit der passenden Signatur aus `signatures`; passt keine, wird die
/// Signatur aus dem Aufruf selbst abgeleitet (die Felder entsprechen dann exakt den vorhandenen
/// Gruppen). Liefert Signatur und Zerlegung.
pub fn parse_with(latex: &str, signatures: &[Signature]) -> Option<(Signature, Invocation)> {
    let (name, kind, end) = head_of(latex)?;
    if let Some(known) = signatures
        .iter()
        .find(|signature| signature.name == name && signature.kind == kind)
    {
        // Nicht zerlegbare Formen (v, b, begrenzte def): ganzer Befehl als Code
        if !known.supported {
            return None;
        }
        if let Some(invocation) = parse_invocation(latex, known) {
            return Some((known.clone(), invocation));
        }
    }
    let pattern = usage_pattern(latex, end, kind == SignatureKind::Command);
    let mut derived = signature_from_pattern(&name, kind, &pattern);
    // Beschriftung und Herkunft behalten, falls eine Signatur existiert (z. B. Katalog)
    if let Some(known) = signatures
        .iter()
        .find(|signature| signature.name == name && signature.kind == kind)
    {
        derived.label = known.label.clone();
        derived.group = known.group.clone();
        derived.body = known.body.clone();
    }
    let invocation = parse_invocation(latex, &derived)?;
    Some((derived, invocation))
}

// ------------------------------------------------------ Neu zusammensetzen

/// Prüft einen neuen Argumentwert: Klammern ausgeglichen, keine Leerzeile, kein Kommentar bis
/// zum Zeilenende (würde die schließende Klammer verschlucken), bei `[…]` kein loses `]`.
fn check_value(value: &str, delimiters: Option<(char, char)>) -> Result<(), String> {
    let normalized = value.replace("\r\n", "\n");
    if normalized.contains("\n\n") {
        return Err("Ein Argument darf keine Leerzeile enthalten.".into());
    }
    let mut level = 0i32;
    let mut depth = 0i32;
    let mut escaped = false;
    let mut in_comment = false;
    for character in normalized.chars() {
        if in_comment {
            if character == '\n' {
                in_comment = false;
            }
            continue;
        }
        if escaped {
            escaped = false;
            continue;
        }
        match character {
            '\\' => escaped = true,
            '%' => in_comment = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return Err("Geschweifte Klammern im Wert sind nicht ausgeglichen.".into());
                }
            }
            c if depth == 0 && delimiters.is_some_and(|(open, _)| c == open) => level += 1,
            c if depth == 0 && delimiters.is_some_and(|(_, close)| c == close) => {
                level -= 1;
                if level < 0 {
                    return Err(format!(
                        "Das Zeichen „{c}“ darf im Wert nicht allein stehen."
                    ));
                }
            }
            _ => {}
        }
    }
    if escaped {
        return Err("Ein Wert darf nicht mit einem einzelnen Backslash enden.".into());
    }
    if level != 0 {
        return Err("Die Klammern im Wert sind nicht ausgeglichen.".into());
    }
    if depth != 0 {
        return Err("Geschweifte Klammern im Wert sind nicht ausgeglichen.".into());
    }
    if in_comment {
        return Err(
            "Ein Prozentzeichen im Wert würde den Rest der Zeile auskommentieren; schreibe \\% für ein Prozentzeichen."
                .into(),
        );
    }
    Ok(())
}

/// Ersetzt nur die geänderten Argumente eines Aufrufs; alles andere bleibt zeichengleich.
///
/// - vorhandenes Argument: nur der Inhalt wird ersetzt,
/// - fehlendes optionales Argument mit Wert: `[…]` (bzw. `*`, Zeichen, Begrenzer) wird an der
///   Stelle eingefügt, an der es hingehört,
/// - optionales Argument mit `None` oder leerem Wert: Spanne samt Klammern entfällt,
/// - unausgeglichene Werte → Fehlermeldung statt Speichern.
pub fn replace_args(
    latex: &str,
    invocation: &Invocation,
    signature: &Signature,
    changes: &[ArgChange],
) -> Result<String, String> {
    for span in &invocation.spans {
        let valid = span.outer.0 <= span.inner.0
            && span.inner.0 <= span.inner.1
            && span.inner.1 <= span.outer.1
            && latex.is_char_boundary(span.outer.0)
            && latex.is_char_boundary(span.outer.1)
            && latex.is_char_boundary(span.inner.0)
            && latex.is_char_boundary(span.inner.1);
        if !valid {
            return Err("Die Zerlegung passt nicht zum Code (veraltet).".into());
        }
    }
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for span in &invocation.spans {
        let Some(index) = span.index else { continue };
        let Some(change) = changes.iter().rev().find(|change| change.index == index) else {
            continue;
        };
        let arg = signature
            .args
            .get(index)
            .ok_or_else(|| "Unbekanntes Argument.".to_string())?;
        let escaped = change
            .value
            .as_deref()
            .filter(|_| change.plain)
            .map(escape_latex);
        let value = escaped.as_deref().or(change.value.as_deref());
        let closing = match arg.kind {
            ArgKind::Optional => Some(('[', ']')),
            ArgKind::Delimited => ascii_delimiter(arg.open.as_deref())
                .zip(ascii_delimiter(arg.close.as_deref()))
                .map(|(open, close)| (open as char, close as char)),
            _ => None,
        };
        match (span.present, arg.kind) {
            (_, ArgKind::Verbatim | ArgKind::Body) => {
                return Err("Dieses Argument kann nicht geändert werden.".into());
            }
            (present, ArgKind::Mandatory) | (present, ArgKind::Delimited) if !arg.optional => {
                let Some(value) = value else {
                    return Err("Ein Pflichtargument kann nicht entfernt werden.".into());
                };
                if !present {
                    return Err("Ein Pflichtargument fehlt im Code.".into());
                }
                check_value(value, closing)?;
                edits.push((span.inner.0, span.inner.1, value.to_string()));
            }
            (true, ArgKind::Star | ArgKind::Token) => {
                if value.is_none() {
                    edits.push((span.outer.0, span.outer.1, String::new()));
                }
            }
            (false, ArgKind::Star | ArgKind::Token) => {
                if value.is_some() {
                    let text = if arg.kind == ArgKind::Star {
                        "*".to_string()
                    } else {
                        arg.open.clone().unwrap_or_default()
                    };
                    edits.push((span.outer.0, span.outer.0, text));
                }
            }
            (true, _) => match value {
                None => edits.push((span.outer.0, span.outer.1, String::new())),
                Some(value) => {
                    check_value(value, closing)?;
                    edits.push((span.inner.0, span.inner.1, value.to_string()));
                }
            },
            (false, _) => {
                if let Some(value) = value.filter(|value| !value.is_empty()) {
                    check_value(value, closing)?;
                    let (open, close) = if arg.kind == ArgKind::Optional {
                        ("[".to_string(), "]".to_string())
                    } else {
                        (
                            arg.open.clone().unwrap_or_default(),
                            arg.close.clone().unwrap_or_default(),
                        )
                    };
                    edits.push((span.outer.0, span.outer.0, format!("{open}{value}{close}")));
                }
            }
        }
    }
    let mut result = latex.to_string();
    for (start, end, text) in edits.into_iter().rev() {
        result.replace_range(start..end, &text);
    }
    Ok(result)
}

/// Setzt den Aufruf aus seinen Spannen wieder zusammen (Kopf, Außenspannen, Rest). Dient als
/// Invariante: `rebuild(latex, parse_invocation(latex)) == latex`.
pub fn rebuild(latex: &str, invocation: &Invocation) -> Option<String> {
    let mut result = String::new();
    let mut position = 0;
    let first = invocation
        .spans
        .first()
        .map_or(invocation.trailing.0, |s| s.outer.0);
    result.push_str(latex.get(position..first)?);
    position = first;
    for span in &invocation.spans {
        if span.outer.0 != position {
            return None;
        }
        result.push_str(latex.get(span.outer.0..span.inner.0)?);
        result.push_str(&span.value);
        result.push_str(latex.get(span.inner.1..span.outer.1)?);
        position = span.outer.1;
    }
    if invocation.trailing.0 != position {
        return None;
    }
    result.push_str(latex.get(invocation.trailing.0..invocation.trailing.1)?);
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(signatures: &[Signature], name: &str) -> Signature {
        signatures
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("keine Signatur {name}"))
            .clone()
    }

    fn kinds(signature: &Signature) -> Vec<(ArgKind, bool)> {
        signature
            .args
            .iter()
            .map(|a| (a.kind, a.optional))
            .collect()
    }

    #[test]
    fn collects_newcommand_forms() {
        let preamble = "\\newcommand{\\a}[2]{#1 #2}\n\\renewcommand*{\\b}[2][x]{#1#2}\n\\providecommand\\c{z}\n\\DeclareRobustCommand{\\d}[1]{\\label{#1}}\n% \\newcommand{\\e}{x}\n";
        let list = collect(preamble);
        assert_eq!(find(&list, "a").args.len(), 2);
        let b = find(&list, "b");
        assert_eq!(
            kinds(&b),
            vec![(ArgKind::Optional, true), (ArgKind::Mandatory, false)]
        );
        assert_eq!(b.args[0].default.as_deref(), Some("x"));
        assert!(find(&list, "c").args.is_empty());
        assert_eq!(find(&list, "d").args[0].field, FieldType::Label);
        assert!(list.iter().all(|s| s.name != "e"), "auskommentiert");
    }

    #[test]
    fn collects_xparse_specifications() {
        let preamble = "\\NewDocumentCommand{\\x}{s o m O{Vorgabe {mit} Klammern}}{#3}\n\\NewDocumentCommand{\\y}{+m !o >{\\SplitArgument{1}{,}}m t+ r() D<>{1}}{}\n\\NewDocumentCommand{\\z}{v}{}\n\\NewDocumentCommand{\\w}{m e{_^}}{}";
        let list = collect(preamble);
        let x = find(&list, "x");
        assert!(x.supported);
        assert_eq!(
            kinds(&x),
            vec![
                (ArgKind::Star, true),
                (ArgKind::Optional, true),
                (ArgKind::Mandatory, false),
                (ArgKind::Optional, true)
            ]
        );
        assert_eq!(x.args[3].default.as_deref(), Some("Vorgabe {mit} Klammern"));
        let y = find(&list, "y");
        assert!(y.supported, "{y:?}");
        assert_eq!(
            kinds(&y),
            vec![
                (ArgKind::Mandatory, false),
                (ArgKind::Optional, true),
                (ArgKind::Mandatory, false),
                (ArgKind::Token, true),
                (ArgKind::Delimited, false),
                (ArgKind::Delimited, true)
            ]
        );
        assert_eq!(y.args[3].open.as_deref(), Some("+"));
        assert_eq!(y.args[5].default.as_deref(), Some("1"));
        assert!(!find(&list, "z").supported);
        assert!(!find(&list, "w").supported);
    }

    #[test]
    fn collects_def_forms() {
        let list = collect("\\def\\p#1#2{#1/#2}\n\\gdef\\q{x}\n\\def\\r#1.{#1}\n\\edef\\s#2{x}");
        assert_eq!(find(&list, "p").args.len(), 2);
        assert!(find(&list, "q").args.is_empty());
        assert!(!find(&list, "r").supported, "begrenzte Form");
        assert!(!find(&list, "s").supported, "falsche Nummerierung");
    }

    #[test]
    fn broken_preambles_do_not_panic() {
        for text in [
            "\\newcommand",
            "\\newcommand{\\a}[1",
            "\\newcommand ä",
            "\\def ä",
            "\\def\\ä#1{x}",
            "\\NewDocumentCommand{\\a}{O}{x}",
            "\\NewDocumentCommand{\\a}{t",
            "\\NewDocumentCommand{\\a}{r(}{x}",
            "\\NewDocumentCommand{\\a}{>}{x}",
            "\\newenvironment{ä}",
            "\\newtcolorbox{x}[",
            "\\",
        ] {
            let _ = collect(text);
        }
    }

    #[test]
    fn collects_environments_and_matches_import() {
        let preamble = "\\newenvironment{aufgabe}[2][Titel]{a}{b}\n\\newtcolorbox{kasten}[1]{title=#1}\n\\NewDocumentEnvironment{box}{O{x} m}{}{}\n\\newtheorem{satz}{Satz}\n\\newtcbtheorem{lemma}{Lemma}{}{lem}";
        let definitions = environment_definitions(preamble);
        let by = |name: &str| definitions.iter().find(|d| d.name == name).unwrap().clone();
        assert_eq!((by("aufgabe").mandatory, by("aufgabe").optional), (1, true));
        assert_eq!((by("kasten").mandatory, by("kasten").optional), (1, false));
        assert_eq!((by("box").mandatory, by("box").optional), (1, true));
        assert_eq!((by("satz").mandatory, by("satz").optional), (0, true));
        assert_eq!((by("lemma").mandatory, by("lemma").optional), (2, true));
        let list = collect(preamble);
        let aufgabe = find(&list, "aufgabe");
        assert_eq!(aufgabe.kind, SignatureKind::Environment);
        assert_eq!(aufgabe.args[0].default.as_deref(), Some("Titel"));
        assert_eq!(find(&list, "box").args.len(), 2);
    }

    #[test]
    fn field_types_follow_fixed_rules() {
        let preamble = "\\newcommand{\\f}[5]{\\label{#1}\\cite{#2}\\includegraphics[width=#4]{#3}\\textcolor{#5}{x}}";
        let f = find(&collect(preamble), "f");
        let fields: Vec<FieldType> = f.args.iter().map(|a| a.field).collect();
        assert_eq!(
            fields,
            vec![
                FieldType::Label,
                FieldType::Cite,
                FieldType::File,
                FieldType::Length,
                FieldType::Color
            ]
        );
        // Argument steht nicht allein in der Gruppe → Text
        let g = find(&collect("\\newcommand{\\g}[1]{\\label{a#1}}"), "g");
        assert_eq!(g.args[0].field, FieldType::Text);
    }

    #[test]
    fn catalog_is_valid_and_unique() {
        let catalog = catalog();
        assert!(catalog.len() >= 10);
        let mut seen = std::collections::BTreeSet::new();
        for signature in &catalog {
            assert!(seen.insert((signature.name.clone(), signature.kind)));
            assert!(signature.supported && !signature.args.is_empty());
            assert!(signature.name.chars().all(is_name_char));
            assert!(signature.label.is_some());
            for arg in &signature.args {
                assert!(!arg.label.is_empty(), "{}", signature.name);
            }
        }
    }

    #[test]
    fn usage_inference_picks_most_common_pattern() {
        let snippets: Vec<String> = [
            "\\foo[a]{b}",
            "\\foo[c]{d}",
            "\\foo{e}",
            "\\bar*{x}",
            "\\begin{kiste}[opt]{t}\nInhalt\n\\end{kiste}",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let list = infer_from_usage(&snippets);
        assert_eq!(
            kinds(&find(&list, "foo")),
            vec![(ArgKind::Optional, true), (ArgKind::Mandatory, false)]
        );
        assert_eq!(find(&list, "bar").args[0].kind, ArgKind::Star);
        let kiste = find(&list, "kiste");
        assert_eq!(kiste.kind, SignatureKind::Environment);
        assert_eq!(kiste.args.len(), 2);
        assert_eq!(kiste.source, SignatureSource::Usage);
    }

    #[test]
    fn precedence_preamble_beats_catalog() {
        let list = all_signatures(
            "\\newcommand{\\enquote}[1]{#1}",
            &serde_json::json!({"type":"doc"}),
            Vec::new(),
        );
        let enquote = find(&list, "enquote");
        assert_eq!(enquote.source, SignatureSource::Preamble);
        assert_eq!(list.iter().filter(|s| s.name == "enquote").count(), 1);
        assert_eq!(find(&list, "textcolor").source, SignatureSource::Catalog);
    }

    fn two_args() -> Signature {
        collect("\\NewDocumentCommand{\\foo}{s o m O{x}}{}")
            .pop()
            .unwrap()
    }

    #[test]
    fn invocation_is_identity_without_changes() {
        let signature = two_args();
        for latex in [
            "\\foo{b}",
            "\\foo*[a]{b}[c]",
            "\\foo [a] {b}",
            "\\foo[a]\n{b}\n[c]",
            "\\foo{b}{extra}[mehr]",
            "\\foo{ä ö}[ü]",
            "\\foo{b} Rest",
            "\\foo *{b}",
        ] {
            let invocation =
                parse_invocation(latex, &signature).unwrap_or_else(|| panic!("{latex:?}"));
            assert_eq!(
                rebuild(latex, &invocation).as_deref(),
                Some(latex),
                "{latex:?}"
            );
            assert_eq!(
                replace_args(latex, &invocation, &signature, &[]).unwrap(),
                latex
            );
            // Jedes Argument mit seinem eigenen Wert „ändern“ → ebenfalls unverändert
            let same: Vec<ArgChange> = invocation
                .spans
                .iter()
                .filter(|s| s.present && s.index.is_some() && s.kind != ArgKind::Star)
                .map(|s| ArgChange {
                    plain: false,
                    index: s.index.unwrap(),
                    value: Some(s.value.clone())
                        .filter(|v| !v.is_empty() || s.kind == ArgKind::Mandatory),
                })
                .filter(|c| c.value.is_some())
                .collect();
            assert_eq!(
                replace_args(latex, &invocation, &signature, &same).unwrap(),
                latex
            );
        }
        let extra = parse_invocation("\\foo{b}{extra}", &signature).unwrap();
        assert!(extra
            .spans
            .iter()
            .any(|s| s.index.is_none() && s.value == "extra"));
        // Nicht passend: Pflichtargument fehlt / falscher Name
        assert!(parse_invocation("\\foo", &signature).is_none());
        assert!(parse_invocation("\\fooo{b}", &signature).is_none());
        assert!(parse_invocation("\\bar{b}", &signature).is_none());
    }

    #[test]
    fn plain_text_changes_are_escaped_in_rust() {
        let signature = two_args();
        let latex = "\\foo [a] {b}  [c]";
        let invocation = parse_invocation(latex, &signature).unwrap();
        let plain_span = invocation
            .spans
            .iter()
            .find(|s| s.index == Some(2))
            .unwrap();
        assert!(plain_span.plain);
        assert_eq!(plain_span.plain_text.as_deref(), Some("b"));
        let changed = replace_args(
            latex,
            &invocation,
            &signature,
            &[ArgChange {
                plain: true,
                index: 2,
                value: Some("50 % \"x\" {y} a\u{a0}b".into()),
            }],
        )
        .unwrap();
        assert!(
            changed.contains("50 \\% \\textquotedbl{}x\\textquotedbl{} \\{y\\} a~b"),
            "{changed}"
        );
        assert!(!changed.contains('"'), "{changed}");
        // Rückweg für einfache Sonderzeichen: wieder Klartext
        let simple = replace_args(
            latex,
            &invocation,
            &signature,
            &[ArgChange {
                plain: true,
                index: 2,
                value: Some("50 % {y}".into()),
            }],
        )
        .unwrap();
        let again = parse_invocation(&simple, &signature).unwrap();
        let span = again.spans.iter().find(|s| s.index == Some(2)).unwrap();
        assert_eq!(span.plain_text.as_deref(), Some("50 % {y}"));
    }

    #[test]
    fn replace_args_edits_only_the_changed_span() {
        let signature = two_args();
        let latex = "\\foo [a] {b}  [c]";
        let invocation = parse_invocation(latex, &signature).unwrap();
        let changed = replace_args(
            latex,
            &invocation,
            &signature,
            &[ArgChange {
                plain: false,
                index: 2,
                value: Some("neu {x}".into()),
            }],
        )
        .unwrap();
        assert_eq!(changed, "\\foo [a] {neu {x}}  [c]");
        // optionales Argument entfernen
        let removed = replace_args(
            latex,
            &invocation,
            &signature,
            &[ArgChange {
                plain: false,
                index: 1,
                value: None,
            }],
        )
        .unwrap();
        assert_eq!(removed, "\\foo {b}  [c]");
        // leerer Wert bleibt ein leeres `[]` (nur `None` entfernt)
        let emptied = replace_args(
            latex,
            &invocation,
            &signature,
            &[ArgChange {
                plain: false,
                index: 3,
                value: Some(String::new()),
            }],
        )
        .unwrap();
        assert_eq!(emptied, "\\foo [a] {b}  []");
        // fehlendes optionales Argument hinzufügen, an kanonischer Stelle
        let added_latex = "\\foo{b}";
        let added_inv = parse_invocation(added_latex, &signature).unwrap();
        let added = replace_args(
            added_latex,
            &added_inv,
            &signature,
            &[
                ArgChange {
                    plain: false,
                    index: 0,
                    value: Some("*".into()),
                },
                ArgChange {
                    plain: false,
                    index: 1,
                    value: Some("opt".into()),
                },
                ArgChange {
                    plain: false,
                    index: 3,
                    value: Some("z".into()),
                },
            ],
        )
        .unwrap();
        assert_eq!(added, "\\foo*[opt]{b}[z]");
    }

    #[test]
    fn replace_args_rejects_unsafe_values() {
        let signature = two_args();
        let latex = "\\foo[a]{b}";
        let invocation = parse_invocation(latex, &signature).unwrap();
        for (index, value) in [
            (2, "a}"),
            (2, "{a"),
            (2, "a\n\nb"),
            (2, "a % Rest"),
            (1, "a]b"),
            (1, "a[b"),
            (2, "a\\"),
        ] {
            let result = replace_args(
                latex,
                &invocation,
                &signature,
                &[ArgChange {
                    plain: false,
                    index,
                    value: Some(value.into()),
                }],
            );
            assert!(result.is_err(), "{value:?}");
        }
        // erlaubt: maskiertes Prozentzeichen, Kommentar mit Zeilenende, `]` in Gruppe
        for (index, value) in [(2, "50\\%"), (2, "a % x\nb"), (1, "{a]}")] {
            assert!(replace_args(
                latex,
                &invocation,
                &signature,
                &[ArgChange {
                    plain: false,
                    index,
                    value: Some(value.into())
                }],
            )
            .is_ok());
        }
        assert!(replace_args(
            latex,
            &invocation,
            &signature,
            &[ArgChange {
                plain: false,
                index: 2,
                value: None
            }],
        )
        .is_err());
    }

    #[test]
    fn environment_header_is_parsed() {
        let signature = collect("\\newenvironment{aufgabe}[2][Titel]{a}{b}")
            .pop()
            .unwrap();
        let latex = "\\begin{aufgabe}[Neu]{Text}\nInhalt {mit} Klammern\n\\end{aufgabe}";
        let invocation = parse_invocation(latex, &signature).unwrap();
        assert_eq!(invocation.kind, SignatureKind::Environment);
        assert_eq!(invocation.spans.len(), 2);
        assert_eq!(invocation.spans[0].value, "Neu");
        assert_eq!(rebuild(latex, &invocation).as_deref(), Some(latex));
        let changed = replace_args(
            latex,
            &invocation,
            &signature,
            &[ArgChange {
                plain: false,
                index: 1,
                value: Some("Anders".into()),
            }],
        )
        .unwrap();
        assert!(changed.starts_with("\\begin{aufgabe}[Neu]{Anders}\nInhalt"));
    }

    #[test]
    fn parse_with_falls_back_to_the_usage_itself() {
        // Definition kennt 1 Argument, die Stelle hat keins → abgeleitete Signatur
        let signatures = collect("\\newcommand{\\f}[1]{#1}");
        let (signature, invocation) = parse_with("\\f", &signatures).unwrap();
        assert_eq!(signature.source, SignatureSource::Usage);
        assert!(invocation.spans.is_empty());
        let (signature, invocation) = parse_with("\\unbekannt[a]{b}{c}", &signatures).unwrap();
        assert_eq!(signature.args.len(), 3);
        assert_eq!(invocation.spans.len(), 3);
    }

    #[test]
    fn review_fixes_multibyte_unsupported_and_delimiters() {
        // Mehrbyte-Zeichen vor `{#1}` dürfen nicht zu einer Panik führen
        let list = collect(
            "\\newcommand{\\zitat}[1]{„{#1}“}\\newcommand{\\k}[1]{ä\\label{#1}}\\newcommand{\\m}[1]{€\\textcolor{#1}{x}}",
        );
        assert_eq!(find(&list, "zitat").args[0].field, FieldType::Text);
        assert_eq!(find(&list, "k").args[0].field, FieldType::Label);
        assert_eq!(find(&list, "m").args[0].field, FieldType::Color);
        // Nicht zerlegbare Formen liefern keine Zerlegung
        let list = collect("\\NewDocumentCommand{\\v}{v}{x}\\def\\r#1.{#1}");
        assert!(parse_with("\\v|a|", &list).is_none());
        assert!(parse_with("\\r{a}", &list).is_none());
        // Nicht-ASCII-/gleiche Begrenzer: keine Panik, keine Zerlegung
        for (open, close) in [("ä", ")"), ("(", "ö"), ("|", "|"), ("\\", ")")] {
            let mut signature = collect("\\NewDocumentCommand{\\d}{m}{x}").pop().unwrap();
            let mut arg = signature.args[0].clone();
            arg.kind = ArgKind::Delimited;
            arg.optional = true;
            arg.open = Some(open.into());
            arg.close = Some(close.into());
            signature.args = vec![arg];
            assert!(
                parse_invocation("\\d(ä)", &signature).is_none(),
                "{open}{close}"
            );
        }
        assert_eq!(ascii_delimiter(Some("(")), Some(b'('));
        assert_eq!(ascii_delimiter(Some("ä")), None);
        assert_eq!(ascii_delimiter(Some("((")), None);
        // Delimited-Werte: Begrenzer müssen ausgeglichen sein
        let signature = collect("\\NewDocumentCommand{\\q}{m r()}{x}")
            .pop()
            .unwrap();
        let latex = "\\q{a}(b)";
        let invocation = parse_invocation(latex, &signature).unwrap();
        let change = |value: &str| {
            replace_args(
                latex,
                &invocation,
                &signature,
                &[ArgChange {
                    plain: false,
                    index: 1,
                    value: Some(value.into()),
                }],
            )
        };
        assert!(change("a(b").is_err());
        assert!(change("a)b").is_err());
        assert_eq!(change("a(b)c").unwrap(), "\\q{a}(a(b)c)");
    }

    #[test]
    fn plain_text_round_trip_check() {
        assert!(is_plain_text_value("Hallo Welt"));
        assert!(is_plain_text_value("50\\%"));
        assert!(!is_plain_text_value("\\textbf{x}"));
        assert!(!is_plain_text_value("$x$"));
    }

    /// R4-j: `latexCommands` im Add-on-Manifest – nur Daten, geprüft, höchste Rangstufe.
    #[test]
    fn addon_latex_commands_are_validated_and_ranked_first() {
        let manifest = |commands: serde_json::Value| {
            super::super::addon::parse_manifest(
                &serde_json::json!({ "id": "test", "name": "Test", "version": "1.0", "latexCommands": commands })
                    .to_string(),
            )
        };
        let ok = manifest(serde_json::json!([
            { "name": "\\hinweis", "label": "Hinweis", "args": [
                { "kind": "optional", "label": "Art", "choices": ["Tipp", "Warnung"] },
                { "kind": "mandatory", "label": "Text\u{0007}", "default": "Bitte {prüfen}" }
            ] },
            { "name": "kasten", "kind": "environment", "args": [{ "kind": "mandatory" }] }
        ]))
        .expect("gültig");
        assert_eq!(ok.latex_commands[0].name, "hinweis", "Backslash entfernt");
        assert_eq!(ok.latex_commands[0].args[0].optional, true);
        assert_eq!(
            ok.latex_commands[0].args[1].label, "Text",
            "Steuerzeichen entfernt"
        );
        assert_eq!(ok.latex_commands[1].args[0].label, "Argument 1");
        let signatures = addon_signatures(&ok.latex_commands, &ok.name);
        assert_eq!(signatures[0].source, SignatureSource::Addon);
        assert_eq!(signatures[0].group.as_deref(), Some("Test"));
        // Rangfolge: Add-on vor Präambel und Katalog
        let all = all_signatures(
            "\\newcommand{\\hinweis}[1]{#1}",
            &Value::Null,
            signatures.clone(),
        );
        let hinweis = all
            .iter()
            .find(|signature| signature.name == "hinweis")
            .unwrap();
        assert_eq!(hinweis.source, SignatureSource::Addon);
        assert_eq!(hinweis.args.len(), 2);

        // Review N11: Pflichtargument wird nie optional; Klammerargument behält d()/r()
        let fixed = manifest(serde_json::json!([
            { "name": "z", "args": [
                { "kind": "mandatory", "optional": true },
                { "kind": "delimited", "open": "(", "close": ")", "optional": true },
                { "kind": "delimited", "open": "<", "close": ">", "optional": false }
            ] }
        ]))
        .expect("gültig");
        let args = &fixed.latex_commands[0].args;
        assert!(!args[0].optional);
        assert!(args[1].optional);
        assert!(!args[2].optional);

        for (bad, needle) in [
            (serde_json::json!([{ "name": "a1" }]), "ungültiger Name"),
            (serde_json::json!([{ "name": "my@cmd" }]), "ungültiger Name"),
            (
                serde_json::json!([{ "name": "a" }, { "name": "a" }]),
                "doppelt",
            ),
            (
                serde_json::json!([{ "name": "a", "args": (0..10).map(|_| serde_json::json!({ "kind": "mandatory" })).collect::<Vec<_>>() }]),
                "mehr als 9",
            ),
            (
                serde_json::json!([{ "name": "a", "args": [{ "kind": "mandatory", "default": "\\input{x}" }] }]),
                "Vorgabe",
            ),
            (
                serde_json::json!([{ "name": "a", "args": [{ "kind": "mandatory", "default": "a}b" }] }]),
                "Vorgabe",
            ),
            (
                serde_json::json!([{ "name": "a", "args": [{ "kind": "optional", "choices": ["100 %"] }] }]),
                "Auswahl",
            ),
            (
                serde_json::json!([{ "name": "a", "args": [{ "kind": "delimited", "open": "(", "close": "(" }] }]),
                "Klammerargument",
            ),
            (
                serde_json::json!([{ "name": "a", "args": [{ "kind": "verbatim" }] }]),
                "verbatim",
            ),
            (
                serde_json::json!((0..51)
                    .map(|i| serde_json::json!({ "name": format!("b{}", "x".repeat(i % 5 + 1)) }))
                    .collect::<Vec<_>>()),
                "höchstens 50",
            ),
        ] {
            let error = manifest(bad).expect_err(needle);
            assert!(error.contains(needle), "{needle}: {error}");
        }
    }
}
