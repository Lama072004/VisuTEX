//! Formatvorlagen (`word/styles.xml`): Vererbung über `w:basedOn`, Bedeutung über den
//! **sprachneutralen Namen** (`w:name` „heading 1“ – die `w:styleId` ist lokalisiert, z. B.
//! „berschrift1“) bzw. die Gliederungsebene, Zeichenformate von Zeichenvorlagen.

use super::xml::{self, Ns};
use roxmltree::Node;
use std::collections::HashMap;

/// Zeichenformat eines Laufs (nur, was das Dokumentmodell abbilden kann).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunProps {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    /// superscript | subscript | baseline
    pub vert: Option<String>,
    /// `#rrggbb`
    pub color: Option<String>,
    /// `#rrggbb`
    pub background: Option<String>,
    /// halbe Punkte
    pub size_half: Option<i64>,
    pub font: Option<String>,
    /// Zeichenvorlage für Code/Quelltext
    pub code: Option<bool>,
    /// verborgener Text (`w:vanish`)
    pub hidden: Option<bool>,
}

impl RunProps {
    /// Überträgt gesetzte Werte aus `other` (Rangfolge: other gewinnt).
    pub fn overlay(&mut self, other: &RunProps) {
        macro_rules! take {
            ($($field:ident),*) => { $( if other.$field.is_some() { self.$field = other.$field.clone(); } )* };
        }
        take!(
            bold, italic, underline, strike, vert, color, background, size_half, font, code, hidden
        );
    }
}

/// `#rrggbb` aus einer Word-Farbe (`FF0000`, `auto` = keine).
pub fn hex_color(value: Option<&str>) -> Option<String> {
    let value = value?.trim();
    (value.len() == 6 && value.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("#{}", value.to_ascii_lowercase()))
}

/// Markierungsfarben von `w:highlight`.
pub fn highlight_color(name: &str) -> Option<&'static str> {
    Some(match name {
        "yellow" => "#ffff00",
        "green" => "#00ff00",
        "cyan" => "#00ffff",
        "magenta" => "#ff00ff",
        "blue" => "#0000ff",
        "red" => "#ff0000",
        "darkBlue" => "#000080",
        "darkCyan" => "#008080",
        "darkGreen" => "#008000",
        "darkMagenta" => "#800080",
        "darkRed" => "#800000",
        "darkYellow" => "#808000",
        "darkGray" => "#808080",
        "lightGray" => "#c0c0c0",
        "black" => "#000000",
        "white" => "#ffffff",
        _ => return None,
    })
}

/// Zeichenformat aus `w:rPr`.
pub fn read_rpr(rpr: Node) -> RunProps {
    let mut props = RunProps {
        bold: xml::on_off(rpr, "b"),
        italic: xml::on_off(rpr, "i"),
        strike: match (xml::on_off(rpr, "strike"), xml::on_off(rpr, "dstrike")) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), _) | (_, Some(false)) => Some(false),
            _ => None,
        },
        hidden: xml::on_off(rpr, "vanish"),
        ..RunProps::default()
    };
    if let Some(underline) = xml::child(rpr, Ns::W, "u") {
        props.underline = Some(!matches!(xml::wattr(underline, "val"), Some("none" | "0")));
    }
    if let Some(vert) = xml::child_val(rpr, "vertAlign") {
        props.vert = Some(vert.to_string());
    }
    if let Some(color) = xml::child(rpr, Ns::W, "color") {
        props.color = hex_color(xml::wattr(color, "val"));
    }
    if let Some(name) = xml::child_val(rpr, "highlight") {
        props.background = highlight_color(name).map(str::to_string);
    } else if let Some(shading) = xml::child(rpr, Ns::W, "shd") {
        props.background = hex_color(xml::wattr(shading, "fill"));
    }
    if let Some(size) = xml::int(xml::child_val(rpr, "sz")) {
        props.size_half = Some(size);
    }
    if let Some(fonts) = xml::child(rpr, Ns::W, "rFonts") {
        if let Some(font) = xml::wattr(fonts, "ascii").or_else(|| xml::wattr(fonts, "hAnsi")) {
            props.font = Some(font.to_string());
        }
    }
    props
}

/// Bedeutung einer Absatzvorlage.
#[derive(Clone, Debug, PartialEq)]
pub enum Semantic {
    Heading(u8),
    Title,
    Subtitle,
    /// Autorzeile unter dem Titel (Vorlage „Author“, so schreibt sie der Export)
    Author,
    Caption,
    Quote,
    Code,
    /// Verzeichniseintrag (`toc 1` …, `table of figures`)
    TocEntry,
    Normal,
}

#[derive(Clone, Debug, Default)]
pub struct Style {
    pub id: String,
    /// klein geschrieben
    pub name: String,
    /// paragraph | character | table | numbering
    pub kind: String,
    pub based_on: Option<String>,
    pub outline_level: Option<u8>,
    pub num_id: Option<i64>,
    pub num_level: Option<u8>,
    pub run: RunProps,
    /// Tabellenvorlage: Innenlinien vorhanden?
    pub inner_borders: Option<bool>,
    pub jc: Option<String>,
}

#[derive(Debug, Default)]
pub struct Styles {
    pub styles: HashMap<String, Style>,
    pub default_paragraph: Option<String>,
    pub default_table: Option<String>,
    /// Standardgröße (halbe Punkte) aus `w:docDefaults`
    pub default_size_half: Option<i64>,
    pub default_font: Option<String>,
    /// Sprache aus `w:docDefaults` (z. B. `de-DE`)
    pub default_lang: Option<String>,
}

const MAX_CHAIN: usize = 32;

/// Außenlinien oben/unten in `w:tblBorders` (None: keine Angabe).
pub fn outer_borders(tbl_pr: Node) -> Option<bool> {
    let borders = xml::child(tbl_pr, Ns::W, "tblBorders")?;
    let line = |name: &str| {
        xml::child(borders, Ns::W, name)
            .map(|border| !matches!(xml::wattr(border, "val"), Some("nil" | "none") | None))
    };
    match (line("top"), line("bottom")) {
        (None, None) => None,
        (top, bottom) => Some(top.unwrap_or(false) || bottom.unwrap_or(false)),
    }
}

/// Innenlinien in `w:tblBorders` (None: keine Angabe).
pub fn inner_borders(tbl_pr: Node) -> Option<bool> {
    let borders = xml::child(tbl_pr, Ns::W, "tblBorders")?;
    let line = |name: &str| {
        xml::child(borders, Ns::W, name)
            .map(|border| !matches!(xml::wattr(border, "val"), Some("nil" | "none") | None))
    };
    match (line("insideH"), line("insideV")) {
        (None, None) => None,
        (h, v) => Some(h.unwrap_or(false) || v.unwrap_or(false)),
    }
}

impl Styles {
    pub fn parse(text: &str) -> Result<Self, String> {
        let document = xml::parse(text)?;
        let root = document.root_element();
        let mut result = Styles::default();
        if let Some(defaults) = xml::child(root, Ns::W, "docDefaults") {
            if let Some(rpr) = xml::child(defaults, Ns::W, "rPrDefault")
                .and_then(|node| xml::child(node, Ns::W, "rPr"))
            {
                let props = read_rpr(rpr);
                result.default_size_half = props.size_half;
                result.default_font = props.font;
                result.default_lang = xml::child(rpr, Ns::W, "lang")
                    .and_then(|lang| xml::wattr(lang, "val"))
                    .map(str::to_string);
            }
        }
        for node in xml::children(root, Ns::W, "style") {
            let Some(id) = xml::wattr(node, "styleId") else {
                continue;
            };
            let kind = xml::wattr(node, "type").unwrap_or("paragraph").to_string();
            let is_default = matches!(xml::wattr(node, "default"), Some("1" | "true" | "on"));
            let ppr = xml::child(node, Ns::W, "pPr");
            let num_pr = ppr.and_then(|ppr| xml::child(ppr, Ns::W, "numPr"));
            let style = Style {
                id: id.to_string(),
                name: xml::child_val(node, "name")
                    .unwrap_or(id)
                    .trim()
                    .to_lowercase(),
                kind: kind.clone(),
                based_on: xml::child_val(node, "basedOn").map(str::to_string),
                outline_level: ppr
                    .and_then(|ppr| xml::int(xml::child_val(ppr, "outlineLvl")))
                    .and_then(|level| u8::try_from(level).ok()),
                num_id: num_pr.and_then(|num| xml::int(xml::child_val(num, "numId"))),
                num_level: num_pr
                    .and_then(|num| xml::int(xml::child_val(num, "ilvl")))
                    .and_then(|level| u8::try_from(level).ok()),
                run: xml::child(node, Ns::W, "rPr")
                    .map(read_rpr)
                    .unwrap_or_default(),
                inner_borders: xml::child(node, Ns::W, "tblPr").and_then(inner_borders),
                jc: ppr
                    .and_then(|ppr| xml::child_val(ppr, "jc"))
                    .map(str::to_string),
            };
            if is_default && kind == "paragraph" {
                result.default_paragraph = Some(id.to_string());
            }
            if is_default && kind == "table" {
                result.default_table = Some(id.to_string());
            }
            result.styles.insert(id.to_string(), style);
        }
        Ok(result)
    }

    /// Kette der Vorlage und ihrer Basen (begrenzt, ohne Schleifen).
    fn chain(&self, id: &str) -> Vec<&Style> {
        let mut result: Vec<&Style> = Vec::new();
        let mut current = self.styles.get(id);
        while let Some(style) = current {
            if result.len() >= MAX_CHAIN || result.iter().any(|seen| seen.id == style.id) {
                break;
            }
            result.push(style);
            current = style
                .based_on
                .as_deref()
                .and_then(|base| self.styles.get(base));
        }
        result
    }

    pub fn name(&self, id: &str) -> Option<&str> {
        self.styles.get(id).map(|style| style.name.as_str())
    }

    /// Bedeutung einer Absatzvorlage (eigene oder geerbte).
    pub fn semantic(&self, id: Option<&str>) -> Semantic {
        let Some(id) = id.or(self.default_paragraph.as_deref()) else {
            return Semantic::Normal;
        };
        for style in self.chain(id) {
            if let Some(semantic) = name_semantic(&style.name) {
                return semantic;
            }
            if let Some(level) = style.outline_level.filter(|level| *level < 9) {
                return Semantic::Heading((level + 1).min(6));
            }
        }
        Semantic::Normal
    }

    /// Nummerierung der Vorlage (`numId`, Ebene).
    pub fn numbering(&self, id: &str) -> Option<(i64, u8)> {
        for style in self.chain(id) {
            if let Some(num_id) = style.num_id {
                let level = self
                    .chain(id)
                    .into_iter()
                    .find_map(|style| style.num_level)
                    .unwrap_or(0);
                return Some((num_id, level));
            }
        }
        None
    }

    /// Zeichenformat einer Zeichenvorlage samt Basen.
    pub fn run_props(&self, id: &str) -> RunProps {
        let mut props = RunProps::default();
        for style in self.chain(id).into_iter().rev() {
            props.overlay(&style.run);
        }
        let lower = self.name(id).unwrap_or("").to_string();
        if matches!(
            lower.as_str(),
            "html code" | "html typewriter" | "source code" | "verbatim char" | "code"
        ) {
            props.code = Some(true);
        }
        // Hyperlink-Vorlage: Farbe/Unterstreichung gehören zum Link, nicht zum Text
        if lower == "hyperlink" || lower == "followedhyperlink" {
            props.color = None;
            props.underline = None;
        }
        props
    }

    /// Ausrichtung einer Absatzvorlage (geerbt).
    pub fn jc(&self, id: &str) -> Option<String> {
        self.chain(id)
            .into_iter()
            .find_map(|style| style.jc.clone())
    }

    /// Innenlinien einer Tabellenvorlage (geerbt).
    pub fn table_inner_borders(&self, id: Option<&str>) -> Option<bool> {
        let id = id.or(self.default_table.as_deref())?;
        self.chain(id)
            .into_iter()
            .find_map(|style| style.inner_borders)
    }
}

fn name_semantic(name: &str) -> Option<Semantic> {
    if let Some(level) = name.strip_prefix("heading ") {
        if let Ok(level) = level.trim().parse::<u8>() {
            if (1..=9).contains(&level) {
                return Some(Semantic::Heading(level.min(6)));
            }
        }
    }
    Some(match name {
        "title" => Semantic::Title,
        "subtitle" => Semantic::Subtitle,
        "author" => Semantic::Author,
        "caption" => Semantic::Caption,
        "quote" | "intense quote" | "block text" => Semantic::Quote,
        "html preformatted" | "source code" | "code" | "plain text" | "verbatim" => Semantic::Code,
        "table of figures" | "toc heading" => Semantic::TocEntry,
        other if other.starts_with("toc ") => Semantic::TocEntry,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLES: &str = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
      <w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri"/><w:sz w:val="22"/><w:lang w:val="de-DE"/></w:rPr></w:rPrDefault></w:docDefaults>
      <w:style w:type="paragraph" w:default="1" w:styleId="Standard"><w:name w:val="Normal"/></w:style>
      <w:style w:type="paragraph" w:styleId="berschrift1"><w:name w:val="heading 1"/><w:basedOn w:val="Standard"/></w:style>
      <w:style w:type="paragraph" w:styleId="Eigene"><w:name w:val="Meine Überschrift"/><w:basedOn w:val="berschrift1"/></w:style>
      <w:style w:type="paragraph" w:styleId="Gliederung"><w:name w:val="Gliederung"/><w:pPr><w:outlineLvl w:val="2"/></w:pPr></w:style>
      <w:style w:type="paragraph" w:styleId="Aufzhlungszeichen"><w:name w:val="List Bullet"/><w:pPr><w:numPr><w:numId w:val="4"/></w:numPr></w:pPr></w:style>
      <w:style w:type="character" w:styleId="Fett"><w:name w:val="Strong"/><w:rPr><w:b/></w:rPr></w:style>
      <w:style w:type="character" w:styleId="FettRot"><w:name w:val="Fett rot"/><w:basedOn w:val="Fett"/><w:rPr><w:color w:val="FF0000"/></w:rPr></w:style>
      <w:style w:type="paragraph" w:styleId="A"><w:name w:val="a"/><w:basedOn w:val="B"/></w:style>
      <w:style w:type="paragraph" w:styleId="B"><w:name w:val="b"/><w:basedOn w:val="A"/></w:style>
    </w:styles>"#;

    #[test]
    fn localized_ids_and_inheritance() {
        let styles = Styles::parse(STYLES).expect("styles");
        assert_eq!(styles.semantic(Some("berschrift1")), Semantic::Heading(1));
        assert_eq!(styles.semantic(Some("Eigene")), Semantic::Heading(1));
        assert_eq!(styles.semantic(Some("Gliederung")), Semantic::Heading(3));
        assert_eq!(styles.semantic(None), Semantic::Normal);
        assert_eq!(styles.numbering("Aufzhlungszeichen"), Some((4, 0)));
        let props = styles.run_props("FettRot");
        assert_eq!(props.bold, Some(true));
        assert_eq!(props.color.as_deref(), Some("#ff0000"));
        assert_eq!(styles.default_size_half, Some(22));
        assert_eq!(styles.default_lang.as_deref(), Some("de-DE"));
        // Schleife A → B → A endet
        assert_eq!(styles.semantic(Some("A")), Semantic::Normal);
    }
}
