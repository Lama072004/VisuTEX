//! Nummerierung (`word/numbering.xml`): `w:num` → `w:abstractNum` → Ebene (`w:lvl`) mit
//! Format (`bullet`, `decimal`, `lowerLetter` …), Startwert und Muster (`%1.`).

use super::xml::{self, Ns};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    /// `bullet`, `decimal`, `lowerLetter`, `upperLetter`, `lowerRoman`, `upperRoman`, `none` …
    pub format: String,
    pub start: i64,
    /// Muster, z. B. `%1.` oder `%2)`
    pub text: String,
}

impl Level {
    pub fn ordered(&self) -> bool {
        !matches!(self.format.as_str(), "bullet" | "none" | "")
    }
}

#[derive(Debug, Default)]
pub struct Numbering {
    abstracts: HashMap<i64, HashMap<u8, Level>>,
    /// numId → (abstractNumId, Startwerte je Ebene)
    nums: HashMap<i64, (i64, HashMap<u8, i64>)>,
}

impl Numbering {
    pub fn parse(text: &str) -> Result<Self, String> {
        let document = xml::parse(text)?;
        let root = document.root_element();
        let mut result = Numbering::default();
        for abstract_num in xml::children(root, Ns::W, "abstractNum") {
            let Some(id) = xml::int(xml::wattr(abstract_num, "abstractNumId")) else {
                continue;
            };
            let mut levels = HashMap::new();
            for level in xml::children(abstract_num, Ns::W, "lvl") {
                let Some(ilvl) = xml::int(xml::wattr(level, "ilvl"))
                    .and_then(|value| u8::try_from(value).ok())
                    .filter(|value| *value < 9)
                else {
                    continue;
                };
                levels.insert(
                    ilvl,
                    Level {
                        format: xml::child_val(level, "numFmt")
                            .unwrap_or("decimal")
                            .to_string(),
                        start: xml::int(xml::child_val(level, "start"))
                            .unwrap_or(1)
                            .clamp(0, 100_000),
                        text: xml::child_val(level, "lvlText").unwrap_or("").to_string(),
                    },
                );
            }
            result.abstracts.insert(id, levels);
        }
        for num in xml::children(root, Ns::W, "num") {
            let Some(id) = xml::int(xml::wattr(num, "numId")) else {
                continue;
            };
            let Some(abstract_id) = xml::int(xml::child_val(num, "abstractNumId")) else {
                continue;
            };
            let mut overrides = HashMap::new();
            for item in xml::children(num, Ns::W, "lvlOverride") {
                let Some(ilvl) =
                    xml::int(xml::wattr(item, "ilvl")).and_then(|value| u8::try_from(value).ok())
                else {
                    continue;
                };
                if let Some(start) = xml::int(xml::child_val(item, "startOverride")) {
                    overrides.insert(ilvl, start.clamp(0, 100_000));
                }
            }
            result.nums.insert(id, (abstract_id, overrides));
        }
        Ok(result)
    }

    /// Ebene einer Liste (Startwert mit `w:startOverride`).
    pub fn level(&self, num_id: i64, ilvl: u8) -> Option<Level> {
        let (abstract_id, overrides) = self.nums.get(&num_id)?;
        let mut level = self.abstracts.get(abstract_id)?.get(&ilvl)?.clone();
        if let Some(start) = overrides.get(&ilvl) {
            level.start = *start;
        }
        Some(level)
    }

    /// Hat die Liste einen eigenen Neustart (`w:startOverride`) auf dieser Ebene?
    pub fn restarts(&self, num_id: i64, ilvl: u8) -> bool {
        self.nums
            .get(&num_id)
            .is_some_and(|(_, overrides)| overrides.contains_key(&ilvl))
    }

    pub fn abstract_of(&self, num_id: i64) -> Option<i64> {
        self.nums.get(&num_id).map(|(abstract_id, _)| *abstract_id)
    }
}

/// enumitem-Zähler zum Word-Format.
fn counter(format: &str) -> Option<&'static str> {
    Some(match format {
        "decimal" | "decimalZero" => "\\arabic*",
        "lowerLetter" => "\\alph*",
        "upperLetter" => "\\Alph*",
        "lowerRoman" => "\\roman*",
        "upperRoman" => "\\Roman*",
        _ => return None,
    })
}

/// Standardmarken von `enumerate` je Tiefe (0-basiert).
const LATEX_DEFAULTS: [&str; 4] = ["\\arabic*.", "(\\alph*)", "\\roman*.", "\\Alph*."];

/// enumitem-Option `label=…` für eine nummerierte Ebene, wenn sie von der LaTeX-Vorgabe abweicht
/// und einfach ist (nur der eigene Zähler, keine übergeordneten Ebenen wie `%1.%2.`).
pub fn enumitem_label(level: &Level, ilvl: u8, depth: usize) -> Option<String> {
    let counter = counter(&level.format)?;
    let own = format!("%{}", ilvl + 1);
    let mut rest = level.text.replace(&own, "");
    if rest.contains('%') || !level.text.contains(&own) {
        return None;
    }
    rest.retain(|c| !matches!(c, '.' | ')' | '(' | '-' | ':' | ' '));
    if !rest.is_empty() {
        return None;
    }
    let label = level.text.replace(&own, counter);
    if LATEX_DEFAULTS
        .get(depth)
        .is_some_and(|default| *default == label)
    {
        return None;
    }
    Some(format!("label={label}"))
}

/// Umkehrung für den Export: enumitem-Optionen `label=…` → (Word-Format, Muster mit `%n`).
pub fn word_level_from_label(options: &str, ilvl: u8) -> Option<(&'static str, String)> {
    let label = options
        .split(',')
        .map(str::trim)
        .find_map(|part| part.strip_prefix("label="))?
        .trim()
        .trim_matches(|c| c == '{' || c == '}');
    let placeholder = format!("%{}", ilvl + 1);
    for (format, command) in [
        ("decimal", "\\arabic*"),
        ("lowerLetter", "\\alph*"),
        ("upperLetter", "\\Alph*"),
        ("lowerRoman", "\\roman*"),
        ("upperRoman", "\\Roman*"),
    ] {
        if label.contains(command) {
            let text = label.replace(command, &placeholder);
            if text.contains('\\') || text.contains('{') {
                return None;
            }
            return Some((format, text));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_overrides() {
        let numbering = Numbering::parse(r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%1)"/></w:lvl>
          <w:lvl w:ilvl="1"><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/></w:lvl></w:abstractNum>
          <w:num w:numId="3"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="4"/></w:lvlOverride></w:num>
        </w:numbering>"#).expect("numbering");
        let level = numbering.level(3, 0).expect("Ebene");
        assert!(level.ordered());
        assert_eq!(level.start, 4);
        assert!(numbering.restarts(3, 0));
        assert!(!numbering.level(3, 1).expect("Ebene 2").ordered());
        assert_eq!(numbering.level(9, 0), None);
        assert_eq!(
            enumitem_label(&level, 0, 0).as_deref(),
            Some("label=\\alph*)")
        );
    }

    #[test]
    fn labels_follow_latex_defaults() {
        let level = |format: &str, text: &str| Level {
            format: format.into(),
            start: 1,
            text: text.into(),
        };
        assert_eq!(enumitem_label(&level("decimal", "%1."), 0, 0), None);
        assert_eq!(
            enumitem_label(&level("lowerLetter", "%2."), 1, 1).as_deref(),
            Some("label=\\alph*.")
        );
        assert_eq!(enumitem_label(&level("decimal", "%1.%2."), 1, 1), None);
        assert_eq!(enumitem_label(&level("decimal", "Schritt %1"), 0, 0), None);
        assert_eq!(
            word_level_from_label("label=\\alph*), leftmargin=2em", 0),
            Some(("lowerLetter", "%1)".to_string()))
        );
    }
}
