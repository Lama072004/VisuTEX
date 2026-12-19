//! Folien-Editor: Datenmodell einer Präsentation und Export nach LaTeX-Beamer.
//!
//! Jede Folie ist eine freie Fläche (16:9 = 160 × 90 mm bzw. 4:3 = 128 × 96 mm,
//! wie `beamer` mit `aspectratio=169/43`). Elemente (Textfelder, Formen, Bilder,
//! Formeln) liegen absolut positioniert in Millimetern; der Export setzt sie mit
//! `textpos` + TikZ exakt an dieselbe Stelle. Text in Textfeldern ist Tiptap-JSON
//! und wird mit demselben Exporter wie der Dokumenteditor nach LaTeX übersetzt.
//!
//! Das erzeugte Dokument kompiliert mit pdfLaTeX, XeLaTeX, LuaLaTeX und der
//! eingebauten Engine (gleiche engine-neutrale Schrift-Einrichtung wie Dokumente).

use super::escape::escape_latex;
use super::export::{content_hash, css_color_to_hex, embedded_asset, EmbeddedAsset, Exporter};
use super::preamble::{self, Usage};
use super::settings::DocumentSettings;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

pub const FORMAT: &str = "visutex-slides";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SlideDeck {
    pub format: String,
    pub version: u32,
    pub title: String,
    pub subtitle: String,
    pub author: String,
    pub date: String,
    /// `ngerman` | `naustrian` | `english`
    pub language: String,
    /// `16:9` | `4:3`
    pub aspect: String,
    pub theme: SlideTheme,
    pub grid: SlideGrid,
    /// Folienmaster (leer bei Dateien der Version 1)
    pub layouts: Vec<SlideLayout>,
    pub slides: Vec<Slide>,
    /// Gesetzt bei geöffneten fremden Beamer-Dokumenten (`core::beamer`): Präambel und Rest bleiben wörtlich
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beamer: Option<BeamerSource>,
}

/// Wörtlicher Rest eines geöffneten Beamer-Dokuments.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BeamerSource {
    /// Alles bis einschließlich `\begin{document}`
    pub preamble: String,
    /// Alles hinter der letzten Folie (mit `\end{document}`)
    pub tail: String,
    /// Ordner der Originaldatei (relative Bilder beim Setzen)
    pub source_dir: String,
}

/// Fußzeile eines Layouts.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SlideFooter {
    pub number: bool,
    pub date: bool,
    pub text: String,
}

/// Layout des Folienmasters: Platzhalter (ihre Werte stehen aufgelöst in den Folien), feste
/// Elemente und Fußzeile (beide werden je Layout zu einem Makro).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SlideLayout {
    pub id: String,
    pub name: String,
    pub placeholders: Vec<SlideElement>,
    pub fixed: Vec<SlideElement>,
    pub footer: SlideFooter,
}

impl Default for SlideDeck {
    fn default() -> Self {
        Self {
            format: FORMAT.into(),
            version: 2,
            title: String::new(),
            subtitle: String::new(),
            author: String::new(),
            date: String::new(),
            language: "ngerman".into(),
            aspect: "16:9".into(),
            theme: SlideTheme::default(),
            grid: SlideGrid::default(),
            layouts: Vec::new(),
            slides: Vec::new(),
            beamer: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SlideTheme {
    pub background: String,
    pub text_color: String,
    pub accent: String,
    /// `sans` | `serif`
    pub font: String,
}

impl Default for SlideTheme {
    fn default() -> Self {
        Self {
            background: "#ffffff".into(),
            text_color: "#1f2937".into(),
            accent: "#2563eb".into(),
            font: "sans".into(),
        }
    }
}

/// Raster des Editors (wird nicht exportiert, aber mit der Datei gespeichert).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SlideGrid {
    /// Rasterweite in mm
    pub size: f64,
    pub snap: bool,
    pub show: bool,
    /// Hilfslinien an Folienmitte und anderen Elementen
    pub guides: bool,
}

impl Default for SlideGrid {
    fn default() -> Self {
        Self {
            size: 5.0,
            snap: true,
            show: true,
            guides: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Slide {
    pub id: String,
    /// Kennung des Layouts (leer: ohne)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub layout: String,
    /// Eigener Hintergrund (leer = Design)
    pub background: String,
    pub notes: String,
    pub hidden: bool,
    pub elements: Vec<SlideElement>,
    /// Beamer-Dokument: wörtlicher Code des Rahmens (`\begin{frame}…\end{frame}`); leer bei freien Folien
    #[serde(skip_serializing_if = "String::is_empty")]
    pub frame: String,
    /// Beamer-Dokument: wörtlicher Text zwischen der vorigen Folie und diesem Rahmen
    #[serde(skip_serializing_if = "String::is_empty")]
    pub before: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SlideElement {
    pub id: String,
    /// `text` | `shape` | `image` | `formula`
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Drehung im Uhrzeigersinn in Grad (wie CSS `rotate`)
    pub rotation: f64,
    /// `rect` | `roundRect` | `ellipse` | `triangle` | `diamond` | `line` | `arrow`
    pub shape: String,
    /// Linien/Pfeile: Endpunkte gespiegelt (von rechts bzw. unten)
    pub flip_h: bool,
    pub flip_v: bool,
    pub fill: String,
    pub stroke: String,
    /// Linienstärke in pt
    pub stroke_width: f64,
    /// Text (Tiptap-JSON `doc`) in Textfeldern und Formen
    pub content: Value,
    /// Grundschriftgröße in pt
    pub font_size: f64,
    pub color: String,
    /// `top` | `middle` | `bottom`
    pub vertical_align: String,
    /// Innenabstand in mm
    pub padding: f64,
    /// Bild als data:-URL (PNG, JPEG, SVG)
    pub src: String,
    /// Formel (LaTeX, Mathematikmodus)
    pub latex: String,
    /// Platzhalter-Rolle aus dem Folienlayout: `title` | `subtitle` | `body` | ``
    pub role: String,
    /// Gruppen-Kennung (nur für den Editor; der Export braucht sie nicht)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// Lage und Größe im Editor gesperrt
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// Platzhalter des Layouts, von dem das Element erbt
    #[serde(skip_serializing_if = "String::is_empty")]
    pub inherit: String,
    /// Diagramm/Skizze (`kind` = `tikz`): Inhalt der Bildumgebung
    #[serde(skip_serializing_if = "String::is_empty")]
    pub code: String,
    /// `tikzpicture` | `circuitikz`
    #[serde(skip_serializing_if = "String::is_empty")]
    pub environment: String,
    /// Tabelle (`kind` = `table`): Zeilen mit Zellentexten
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<Vec<String>>,
    /// erste Zeile der Tabelle ist eine Kopfzeile
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub header: bool,
    /// Schrittweises Aufdecken: ab dem n-ten Klick (Überlagerung) sichtbar; 0 und 1 = von Anfang an
    #[serde(skip_serializing_if = "is_zero")]
    pub reveal: u32,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

impl Default for SlideElement {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: "text".into(),
            x: 10.0,
            y: 10.0,
            w: 60.0,
            h: 20.0,
            rotation: 0.0,
            shape: "rect".into(),
            flip_h: false,
            flip_v: false,
            fill: String::new(),
            stroke: String::new(),
            stroke_width: 1.0,
            content: Value::Null,
            font_size: 18.0,
            color: String::new(),
            vertical_align: "top".into(),
            padding: 2.0,
            src: String::new(),
            latex: String::new(),
            role: String::new(),
            group: String::new(),
            locked: false,
            inherit: String::new(),
            code: String::new(),
            environment: String::new(),
            cells: Vec::new(),
            header: false,
            reveal: 0,
        }
    }
}

/// Foliengröße in mm (Beamer: `aspectratio=169` → 160 × 90 mm, `43` → 128 × 96 mm).
pub fn slide_size(aspect: &str) -> (f64, f64) {
    match aspect {
        "4:3" => (128.0, 96.0),
        _ => (160.0, 90.0),
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlidesLatex {
    pub latex: String,
    pub assets: Vec<EmbeddedAsset>,
    pub warnings: Vec<String>,
}

/// Liest eine Folien-Datei (tolerant: fehlende Felder erhalten Standardwerte).
pub fn parse_deck(source: &str) -> Result<SlideDeck, String> {
    let value: Value = serde_json::from_str(source)
        .map_err(|error| format!("Die Foliendatei ist kein gültiges JSON: {error}"))?;
    if value.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("Die Datei ist keine VisuTeX-Präsentation.".into());
    }
    let mut deck: SlideDeck = serde_json::from_value(value)
        .map_err(|error| format!("Die Foliendatei ist beschädigt: {error}"))?;
    sanitize(&mut deck);
    Ok(deck)
}

/// Begrenzt Werte auf sinnvolle Bereiche (Dateien können von Hand bearbeitet sein).
pub fn sanitize(deck: &mut SlideDeck) {
    deck.format = FORMAT.into();
    if !matches!(deck.aspect.as_str(), "16:9" | "4:3") {
        deck.aspect = "16:9".into();
    }
    if !deck.grid.size.is_finite() || deck.grid.size < 0.5 {
        deck.grid.size = 5.0;
    }
    deck.grid.size = deck.grid.size.min(20.0);
    let (width, height) = slide_size(&deck.aspect);
    deck.layouts.truncate(50);
    let elements = deck
        .slides
        .iter_mut()
        .flat_map(|slide| slide.elements.iter_mut())
        .chain(
            deck.layouts
                .iter_mut()
                .flat_map(|layout| layout.placeholders.iter_mut().chain(&mut layout.fixed)),
        );
    for element in elements {
        let clamp = |value: f64, min: f64, max: f64, fallback: f64| {
            if value.is_finite() {
                value.clamp(min, max)
            } else {
                fallback
            }
        };
        element.x = clamp(element.x, -width, 2.0 * width, 0.0);
        element.y = clamp(element.y, -height, 2.0 * height, 0.0);
        element.w = clamp(element.w, 0.0, 4.0 * width, 10.0);
        element.h = clamp(element.h, 0.0, 4.0 * height, 10.0);
        element.rotation = clamp(element.rotation, -360.0, 360.0, 0.0);
        element.font_size = clamp(element.font_size, 4.0, 200.0, 18.0);
        element.stroke_width = clamp(element.stroke_width, 0.0, 20.0, 1.0);
        element.reveal = element.reveal.min(20);
        element.padding = clamp(element.padding, 0.0, 20.0, 2.0);
        element.cells.truncate(MAX_TABLE_ROWS);
        for row in &mut element.cells {
            row.truncate(MAX_TABLE_COLUMNS);
        }
    }
}

const MAX_TABLE_ROWS: usize = 100;
const MAX_TABLE_COLUMNS: usize = 20;

fn number(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded == rounded.trunc() {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}

/// Farbe als `xcolor`-Ausdruck (`{HTML}{1F2937}`-Form für `\color[HTML]`), sonst `None`.
fn hex(color: &str) -> Option<String> {
    let color = color.trim();
    if color.is_empty() || color == "transparent" || color == "none" {
        return None;
    }
    css_color_to_hex(color).map(|value| value.trim_start_matches('#').to_uppercase())
}

struct Colors {
    names: Vec<(String, String)>,
}

impl Colors {
    /// Name einer (deduplizierten) Farbdefinition `vtxcN`.
    fn name(&mut self, color: &str) -> Option<String> {
        let value = hex(color)?;
        if let Some((name, _)) = self.names.iter().find(|(_, existing)| *existing == value) {
            return Some(name.clone());
        }
        let name = format!("vtxc{}", self.names.len() + 1);
        self.names.push((name.clone(), value));
        Some(name)
    }
}

struct SlideExport<'a> {
    exporter: Exporter<'a>,
    colors: Colors,
    assets: Vec<EmbeddedAsset>,
    warnings: Vec<String>,
}

impl SlideExport<'_> {
    fn element(&mut self, element: &SlideElement, slide_number: usize) -> String {
        let cx = element.x + element.w / 2.0;
        let cy = element.y + element.h / 2.0;
        // TikZ dreht gegen den Uhrzeigersinn, der Editor (CSS) im Uhrzeigersinn.
        let rotate = if element.rotation.abs() > 0.01 {
            format!(
                ", rotate around={{{}:({},{})}}",
                number(-element.rotation),
                number(cx),
                number(cy)
            )
        } else {
            String::new()
        };
        let node_rotate = if element.rotation.abs() > 0.01 {
            format!(", rotate={}", number(-element.rotation))
        } else {
            String::new()
        };
        let mut out = String::new();
        match element.kind.as_str() {
            "table" => out.push_str(&self.table(element, &node_rotate)),
            "image" => {
                let Some(file) = self.image_file(&element.src) else {
                    self.warnings.push(format!(
                        "Folie {slide_number}: Bild ohne gültige Bilddaten wurde übersprungen."
                    ));
                    return String::new();
                };
                out.push_str(&format!(
                    "  \\node[anchor=center, inner sep=0pt{node_rotate}] at ({},{}) {{\\includegraphics[width={}mm,height={}mm]{{{file}}}}};\n",
                    number(cx),
                    number(cy),
                    number(element.w.max(1.0)),
                    number(element.h.max(1.0)),
                ));
            }
            "formula" => {
                let latex = element.latex.trim();
                if latex.is_empty() {
                    return String::new();
                }
                self.exporter.usage.ams = true;
                if latex.contains("\\ce{") {
                    self.exporter.usage.mhchem = true;
                }
                let color = self
                    .colors
                    .name(&element.color)
                    .map(|name| format!(", text={name}"))
                    .unwrap_or_default();
                let size = element.font_size;
                out.push_str(&format!(
                    "  \\node[anchor=center, inner sep=0pt{color}{node_rotate}] at ({},{}) {{\\fontsize{{{}}}{{{}}}\\selectfont$\\displaystyle {latex}$}};\n",
                    number(cx),
                    number(cy),
                    number(size),
                    number(size * 1.2),
                ));
            }
            _ => {
                out.push_str(&self.shape(element, &rotate));
                if element.kind == "text" || has_text(&element.content) {
                    out.push_str(&self.text(element, &node_rotate, cx, cy));
                }
            }
        }
        out
    }

    fn shape(&mut self, element: &SlideElement, rotate: &str) -> String {
        let fill = self.colors.name(&element.fill);
        let stroke = self.colors.name(&element.stroke);
        let is_line = matches!(element.shape.as_str(), "line" | "arrow");
        if fill.is_none() && stroke.is_none() && !is_line {
            return String::new();
        }
        let mut options: Vec<String> = Vec::new();
        if let Some(fill) = &fill {
            if !is_line {
                options.push(format!("fill={fill}"));
            }
        }
        match &stroke {
            Some(stroke) => {
                options.push(format!("draw={stroke}"));
                options.push(format!(
                    "line width={}pt",
                    number(element.stroke_width.max(0.1))
                ));
            }
            None if is_line => {
                options.push("draw".into());
                options.push(format!(
                    "line width={}pt",
                    number(element.stroke_width.max(0.1))
                ));
            }
            None => {}
        }
        if element.shape == "arrow" {
            options.push("-{Stealth[length=3mm]}".into());
        }
        let options = options.join(", ");
        let (x, y, w, h) = (element.x, element.y, element.w, element.h);
        let path = match element.shape.as_str() {
            "ellipse" => format!(
                "({},{}) ellipse [x radius={}, y radius={}]",
                number(x + w / 2.0),
                number(y + h / 2.0),
                number(w / 2.0),
                number(h / 2.0)
            ),
            "triangle" => format!(
                "({},{}) -- ({},{}) -- ({},{}) -- cycle",
                number(x + w / 2.0),
                number(y),
                number(x + w),
                number(y + h),
                number(x),
                number(y + h)
            ),
            "diamond" => format!(
                "({},{}) -- ({},{}) -- ({},{}) -- ({},{}) -- cycle",
                number(x + w / 2.0),
                number(y),
                number(x + w),
                number(y + h / 2.0),
                number(x + w / 2.0),
                number(y + h),
                number(x),
                number(y + h / 2.0)
            ),
            "line" | "arrow" => {
                let (x1, x2) = if element.flip_h {
                    (x + w, x)
                } else {
                    (x, x + w)
                };
                let (y1, y2) = if element.flip_v {
                    (y + h, y)
                } else {
                    (y, y + h)
                };
                format!(
                    "({},{}) -- ({},{})",
                    number(x1),
                    number(y1),
                    number(x2),
                    number(y2)
                )
            }
            "roundRect" => format!(
                "[rounded corners={}mm] ({},{}) rectangle ({},{})",
                number((w.min(h) * 0.15).max(0.5)),
                number(x),
                number(y),
                number(x + w),
                number(y + h)
            ),
            _ => format!(
                "({},{}) rectangle ({},{})",
                number(x),
                number(y),
                number(x + w),
                number(y + h)
            ),
        };
        format!("  \\path[{options}{rotate}] {path};\n")
    }

    /// Elemente in Ebenen-Reihenfolge: gewöhnliche gemeinsam in einer Zeichenfläche, Diagramme und
    /// Skizzen (eigene `tikzpicture`, nicht verschachtelbar) in eigenen Textblöcken dazwischen.
    fn layers(
        &mut self,
        elements: &[SlideElement],
        slide_number: usize,
        (width, height): (f64, f64),
        extra: &str,
    ) -> String {
        let mut out = String::new();
        let mut body = String::new();
        // ab dem n-ten Klick sichtbar: Beamer-Überlagerung `\only<n->` (jede Überlagerung ist eine PDF-Seite)
        let reveal = |element: &SlideElement, code: String| {
            if element.reveal >= 2 && !code.is_empty() {
                format!("\\only<{}->{{%\n{code}}}\n", element.reveal)
            } else {
                code
            }
        };
        for element in elements {
            if element.kind == "tikz" {
                if !body.is_empty() {
                    out.push_str(&self.canvas(&body, width, height));
                    body.clear();
                }
                let code = self.picture(element);
                out.push_str(&reveal(element, code));
            } else {
                let code = self.element(element, slide_number);
                body.push_str(&reveal(element, code));
            }
        }
        body.push_str(extra);
        if !body.is_empty() {
            out.push_str(&self.canvas(&body, width, height));
        }
        out
    }

    /// Diagramm bzw. Skizze an seiner Stelle, auf die Elementgröße skaliert.
    fn picture(&mut self, element: &SlideElement) -> String {
        let code = element.code.trim();
        if code.is_empty() || element.w < 1.0 || element.h < 1.0 {
            return String::new();
        }
        let environment = if element.environment == "circuitikz" {
            self.exporter.usage.circuitikz = true;
            "circuitikz"
        } else {
            self.exporter.usage.tikz = true;
            "tikzpicture"
        };
        if super::chart::uses_pgfplots(code) {
            self.exporter.usage.pgfplots = true;
        }
        self.exporter.usage.graphics = true;
        let mut picture = format!(
            "\\resizebox{{{}mm}}{{{}mm}}{{\\begin{{{environment}}}\n{code}\n\\end{{{environment}}}}}",
            number(element.w),
            number(element.h),
        );
        if element.rotation.abs() > 0.01 {
            picture = format!(
                "\\rotatebox[origin=c]{{{}}}{{{picture}}}",
                number(-element.rotation)
            );
        }
        format!(
            "\\begin{{textblock*}}{{{}mm}}({}mm,{}mm)\n{picture}\n\\end{{textblock*}}\n",
            number(element.w),
            number(element.x),
            number(element.y),
        )
    }

    /// Tabelle als `tabularx` in der Breite des Elements.
    fn table(&mut self, element: &SlideElement, node_rotate: &str) -> String {
        let columns = element.cells.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return String::new();
        }
        self.exporter.usage.tabularx = true;
        self.exporter.usage.booktabs = true;
        let mut rows = String::new();
        for (index, row) in element.cells.iter().enumerate() {
            let head = element.header && index == 0;
            let cells: Vec<String> = (0..columns)
                .map(|column| {
                    let text = escape_latex(row.get(column).map(String::as_str).unwrap_or(""));
                    if head && !text.is_empty() {
                        format!("\\bfseries {text}")
                    } else {
                        text
                    }
                })
                .collect();
            rows.push_str(&cells.join(" & "));
            rows.push_str(" \\\\\n");
            if head {
                rows.push_str("\\midrule\n");
            }
        }
        let color = self
            .colors
            .name(&element.color)
            .map(|name| format!("\\color{{{name}}}"))
            .unwrap_or_default();
        let size = element.font_size;
        format!(
            "  \\node[anchor=north west, inner sep=0pt{node_rotate}] at ({},{}) {{\\fontsize{{{}}}{{{}}}\\selectfont{color}\\begin{{tabularx}}{{{}mm}}{{*{{{columns}}}{{X}}}}\n\\toprule\n{rows}\\bottomrule\n\\end{{tabularx}}}};\n",
            number(element.x),
            number(element.y),
            number(size),
            number(size * 1.2),
            number(element.w.max(10.0)),
        )
    }

    /// Ein `textblock*` über die ganze Folie mit einer TikZ-Zeichnung (mm, y nach unten).
    fn canvas(&self, body: &str, width: f64, height: f64) -> String {
        format!(
            "\\begin{{textblock*}}{{{w}mm}}(0mm,0mm)\n\\begin{{tikzpicture}}[x=1mm, y=-1mm, inner sep=0pt, outer sep=0pt]\n  \\useasboundingbox (0,0) rectangle ({w},{h});\n{body}\\end{{tikzpicture}}\n\\end{{textblock*}}\n",
            w = number(width),
            h = number(height),
        )
    }

    /// Feste Elemente und Fußzeile eines Layouts (leer: nichts zu zeichnen).
    fn master(&mut self, layout: &SlideLayout, deck: &SlideDeck, slide_number: usize) -> String {
        let (width, height) = slide_size(&deck.aspect);
        let mut body = String::new();
        let footer = &layout.footer;
        let baseline = number(height - 5.0);
        let mut line = |anchor: &str, x: f64, text: &str| {
            body.push_str(&format!(
                "  \\node[anchor={anchor}, inner sep=0pt, text=\\vtxmastercolor] at ({},{baseline}) {{\\fontsize{{9}}{{11}}\\selectfont {text}}};\n",
                number(x)
            ));
        };
        if footer.date {
            let date = deck.date.trim();
            let date = if date.is_empty() {
                "\\today".to_string()
            } else {
                escape_latex(date)
            };
            line("west", 6.0, &date);
        }
        if !footer.text.trim().is_empty() {
            line("center", width / 2.0, &escape_latex(footer.text.trim()));
        }
        if footer.number {
            line("east", width - 6.0, "\\insertframenumber");
        }
        self.layers(&layout.fixed, slide_number, (width, height), &body)
    }

    fn text(&mut self, element: &SlideElement, node_rotate: &str, cx: f64, cy: f64) -> String {
        let blocks = children_of(&element.content);
        let body = self.exporter.blocks(&blocks);
        let body = body.trim();
        if body.is_empty() {
            return String::new();
        }
        let padding = element.padding;
        let width = (element.w - 2.0 * padding).max(1.0);
        let height = (element.h - 2.0 * padding).max(1.0);
        let position = match element.vertical_align.as_str() {
            "middle" => "c",
            "bottom" => "b",
            _ => "t",
        };
        let color = self
            .colors
            .name(&element.color)
            .map(|name| format!("\\color{{{name}}}"))
            .unwrap_or_default();
        let size = element.font_size;
        format!(
            "  \\node[anchor=center, inner sep=0pt{node_rotate}] at ({},{}) {{\\begin{{minipage}}[c][{}mm][{position}]{{{}mm}}\\fontsize{{{}}}{{{}}}\\selectfont{color}\\raggedright\n{body}\n\\end{{minipage}}}};\n",
            number(cx),
            number(cy),
            number(height),
            number(width),
            number(size),
            number(size * 1.2),
        )
    }

    /// Bilddatei für `\includegraphics` (eingebettete Daten werden als Datei abgelegt).
    fn image_file(&mut self, src: &str) -> Option<String> {
        let (mime, base64_data) = super::export::parse_data_url(src)?;
        let asset = if mime == "image/svg+xml" {
            use base64::Engine;
            let svg = base64::engine::general_purpose::STANDARD
                .decode(base64_data.as_bytes())
                .ok()?;
            let pdf = svg_to_pdf(&svg)?;
            EmbeddedAsset {
                path: format!("Abbildungen/eingebettet-{}.pdf", content_hash(&pdf)),
                mime: "application/pdf".into(),
                base64: base64::engine::general_purpose::STANDARD.encode(&pdf),
            }
        } else {
            embedded_asset(src)?
        };
        let path = asset.path.clone();
        if !self.assets.iter().any(|existing| existing.path == path) {
            self.assets.push(asset);
        }
        self.exporter.usage.graphics = true;
        Some(path)
    }
}

/// SVG → PDF (für LaTeX); `None`, wenn die Daten nicht lesbar sind. Bildverweise in der SVG
/// werden nur als `data:`-URL gelesen (keine Dateien, keine Netzpfade, siehe `core::svg`).
fn svg_to_pdf(svg: &[u8]) -> Option<Vec<u8>> {
    super::svg::to_pdf(svg).ok()
}

fn children_of(content: &Value) -> Vec<Value> {
    content
        .get("content")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn has_text(content: &Value) -> bool {
    fn visit(node: &Value) -> bool {
        node.get("text")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
            || node.get("type").and_then(Value::as_str) == Some("inlineMath")
            || node
                .get("content")
                .and_then(Value::as_array)
                .is_some_and(|items| items.iter().any(visit))
    }
    visit(content)
}

/// Präsentation → vollständiges Beamer-Dokument (+ eingebettete Bilder als Dateien).
pub fn deck_to_latex(deck: &SlideDeck) -> SlidesLatex {
    if let Some(source) = &deck.beamer {
        return SlidesLatex {
            latex: super::beamer::deck_to_latex(deck, source),
            assets: Vec::new(),
            warnings: Vec::new(),
        };
    }
    let settings = DocumentSettings {
        language: deck.language.clone(),
        ..DocumentSettings::default()
    };
    let mut export = SlideExport {
        exporter: Exporter::new(&settings, false),
        colors: Colors { names: Vec::new() },
        assets: Vec::new(),
        warnings: Vec::new(),
    };
    let (width, height) = slide_size(&deck.aspect);
    let mut frames: Vec<String> = Vec::new();
    // Layout-Kennung → Aufruf bzw. (bei Verbatim-Inhalt) der Code selbst
    let mut masters: HashMap<String, String> = HashMap::new();
    let mut macros: Vec<String> = Vec::new();
    let visible: Vec<&Slide> = deck.slides.iter().filter(|slide| !slide.hidden).collect();
    for (index, slide) in visible.iter().enumerate() {
        let number_label = index + 1;
        let body = export.layers(&slide.elements, number_label, (width, height), "");
        let mut frame = format!("% Folie {number_label}\n");
        let background = export.colors.name(&slide.background);
        if let Some(name) = &background {
            frame.push_str(&format!(
                "{{\\setbeamercolor{{background canvas}}{{bg={name}}}\n"
            ));
        }
        frame.push_str("\\begin{frame}[plain]\n");
        let master = match deck.layouts.iter().find(|layout| layout.id == slide.layout) {
            Some(layout) => masters
                .entry(layout.id.clone())
                .or_insert_with(|| {
                    let code = export.master(layout, deck, number_label);
                    // Verbatim lässt sich nicht in ein Makro legen
                    if code.is_empty() || code.contains("verbatim") || code.contains("lstlisting") {
                        return code;
                    }
                    let name = format!("\\vtxlayout{}", letters(macros.len()));
                    macros.push(format!(
                        "% Folienmaster: {}\n\\newcommand{{{name}}}{{%\n{code}}}",
                        layout.name.replace(['\n', '\r'], " ")
                    ));
                    format!("{name}\n")
                })
                .clone(),
            None => String::new(),
        };
        // Master zuerst: er liegt hinter dem Inhalt der Folie
        if !master.is_empty() && is_dark(&slide.background) {
            // auf dunklem Hintergrund Fußzeile und feste Texte hell setzen
            frame.push_str(&format!(
                "\\begingroup\\def\\vtxmastercolor{{white}}\\color{{white}}\n{master}\\endgroup\n"
            ));
        } else {
            frame.push_str(&master);
        }
        if !body.is_empty() {
            frame.push_str(&body);
        } else if master.is_empty() {
            frame.push_str("\\mbox{}\n");
        }
        let notes = slide.notes.trim();
        if !notes.is_empty() {
            frame.push_str(&format!("\\note{{{}}}\n", escape_latex(notes)));
        }
        frame.push_str("\\end{frame}\n");
        if background.is_some() {
            frame.push_str("}\n");
        }
        frames.push(frame);
    }

    let usage = export.exporter.usage.clone();
    let mut lines: Vec<String> = vec![
        "%% Erzeugt mit dem VisuTeX-Folien-Editor (LaTeX-Beamer) – kompilierbar mit pdfLaTeX, XeLaTeX und LuaLaTeX.".into(),
        format!(
            "\\documentclass[aspectratio={},xcolor={{dvipsnames,table}}]{{beamer}}",
            if deck.aspect == "4:3" { "43" } else { "169" }
        ),
    ];
    // fontspec soll die Formelschriften nicht ersetzen (sonst OT1/cmr-„legacymaths“).
    lines.push("\\PassOptionsToPackage{no-math}{fontspec}".into());
    lines.extend(preamble::engine_font_lines(&settings, &usage));
    lines.push(super::languages::babel_line(&deck.language));
    lines.extend(slide_packages(&usage));
    lines.push("\\usepackage{tikz}".into());
    lines.push("\\usetikzlibrary{arrows.meta,babel}".into());
    lines.push("\\usepackage[absolute,overlay]{textpos}".into());
    lines.push("\\setlength{\\TPHorizModule}{1mm}".into());
    lines.push("\\setlength{\\TPVertModule}{1mm}".into());
    lines.push("\\setbeamertemplate{navigation symbols}{}".into());
    // Formeln in Latin Modern statt serifenloser cmss-Mathematik: Beamer unterlässt
    // dann die Schriftersetzung; die LM-Schriften sind stufenlos skalierbar und
    // überall (auch im mitgelieferten Bundle) als Type1 vorhanden.
    lines.extend(
        [
            "\\renewcommand{\\mathfamilydefault}{cmr}",
            "\\DeclareSymbolFont{operators}{OT1}{lmr}{m}{n}",
            "\\SetSymbolFont{operators}{bold}{OT1}{lmr}{bx}{n}",
            "\\DeclareSymbolFont{letters}{OML}{lmm}{m}{it}",
            "\\SetSymbolFont{letters}{bold}{OML}{lmm}{b}{it}",
            "\\DeclareSymbolFont{symbols}{OMS}{lmsy}{m}{n}",
            "\\SetSymbolFont{symbols}{bold}{OMS}{lmsy}{b}{n}",
            "\\DeclareSymbolFont{largesymbols}{OMX}{lmex}{m}{n}",
            "\\SetSymbolFont{largesymbols}{bold}{OMX}{lmex}{m}{n}",
            // Aufzählungspunkte als Kreise (wie im Editor), von PGF gezeichnet
            "\\setbeamertemplate{itemize items}[circle]",
        ]
        .map(String::from),
    );
    if deck.theme.font == "serif" {
        lines.push("\\renewcommand{\\familydefault}{\\rmdefault}".into());
    }
    let mut theme_colors: Vec<String> = Vec::new();
    for (name, color, target) in [
        (
            "vtxtext",
            &deck.theme.text_color,
            "\\setbeamercolor{normal text}{fg=vtxtext}",
        ),
        (
            "vtxaccent",
            &deck.theme.accent,
            "\\setbeamercolor{structure}{fg=vtxaccent}",
        ),
        (
            "vtxbackground",
            &deck.theme.background,
            "\\setbeamercolor{background canvas}{bg=vtxbackground}",
        ),
    ] {
        if let Some(value) = hex(color) {
            theme_colors.push(format!("\\definecolor{{{name}}}{{HTML}}{{{value}}}"));
            theme_colors.push(target.into());
        }
    }
    lines.extend(theme_colors);
    for (name, value) in &export.colors.names {
        lines.push(format!("\\definecolor{{{name}}}{{HTML}}{{{value}}}"));
    }
    for (command, value) in [
        ("title", &deck.title),
        ("subtitle", &deck.subtitle),
        ("author", &deck.author),
        ("date", &deck.date),
    ] {
        if !value.trim().is_empty() {
            lines.push(format!("\\{command}{{{}}}", escape_latex(value.trim())));
        }
    }
    if !masters.is_empty() {
        // „.“ = aktuelle Textfarbe; dunkle Folien setzen Weiß
        lines.push("\\def\\vtxmastercolor{.}".into());
    }
    lines.extend(macros);
    let mut latex = lines.join("\n");
    latex.push_str("\n\n\\begin{document}\n\n");
    if frames.is_empty() {
        latex.push_str("\\begin{frame}[plain]\n\\mbox{}\n\\end{frame}\n");
    } else {
        latex.push_str(&frames.join("\n"));
    }
    latex.push_str("\n\\end{document}\n");
    let mut warnings = export.warnings;
    warnings.extend(export.exporter.warnings);
    SlidesLatex {
        latex,
        assets: export.assets,
        warnings,
    }
}

/// Ist die Farbe so dunkel, dass dunkle Schrift darauf nicht lesbar wäre?
fn is_dark(color: &str) -> bool {
    hex(color).is_some_and(|value| {
        let channel = |at: usize| {
            value
                .get(at..at + 2)
                .and_then(|part| u8::from_str_radix(part, 16).ok())
                .map_or(255.0, f64::from)
        };
        // wahrgenommene Helligkeit
        0.299 * channel(0) + 0.587 * channel(2) + 0.114 * channel(4) < 110.0
    })
}

/// 0 → „a“, 25 → „z“, 26 → „aa“ (Makronamen dürfen keine Ziffern enthalten).
fn letters(mut index: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push((b'a' + (index % 26) as u8) as char);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    name.iter().rev().collect()
}

/// Zusatzpakete für Inhalte der Textfelder (Beamer lädt xcolor, hyperref, graphicx
/// und amsmath bereits selbst).
fn slide_packages(usage: &Usage) -> Vec<String> {
    let mut lines = vec!["\\usepackage{amssymb}".to_string()];
    if usage.underline {
        lines.push("\\usepackage[normalem]{ulem}".into());
    }
    if usage.line_spacing {
        lines.push("\\usepackage{setspace}".into());
    }
    for package in preamble::required_packages(usage) {
        if matches!(
            package,
            "amsmath"
                | "graphicx"
                | "xcolor"
                | "ulem"
                | "hyperref"
                | "setspace"
                | "float"
                | "tikz"
                | "natbib"
                | "pdflscape"
        ) {
            continue;
        }
        lines.push(format!("\\usepackage{{{package}}}"));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagrams_and_tables_keep_the_layer_order() {
        let deck: SlideDeck = serde_json::from_value(serde_json::json!({
            "format": "visutex-slides",
            "slides": [{ "id": "s1", "elements": [
                { "id": "a", "kind": "shape", "x": 10, "y": 10, "w": 60, "h": 20, "fill": "#ff0000" },
                { "id": "b", "kind": "tikz", "x": 20, "y": 30, "w": 60, "h": 40,
                  "code": "\\draw (0,0) -- (1,1);" },
                { "id": "c", "kind": "table", "w": 60, "header": true,
                  "cells": [["A & B", "x"], ["1"]] }
            ] }]
        }))
        .expect("Deck");
        let latex = deck_to_latex(&deck).latex;
        let shape = latex.find("rectangle (70,30)").expect("Form");
        let picture = latex
            .find("\\resizebox{60mm}{40mm}{\\begin{tikzpicture}")
            .expect("Bild");
        let table = latex
            .find("\\begin{tabularx}{60mm}{*{2}{X}}")
            .expect("Tabelle");
        assert!(shape < picture && picture < table, "{latex}");
        assert!(latex.contains("\\begin{textblock*}{60mm}(20mm,30mm)"));
        assert!(latex.contains("\\bfseries A \\& B & \\bfseries x \\\\"));
        assert!(latex.contains("\\usepackage{booktabs}"), "{latex}");
    }

    #[test]
    fn master_becomes_one_macro_per_layout() {
        let deck: SlideDeck = serde_json::from_value(serde_json::json!({
            "format": "visutex-slides", "version": 2, "aspect": "16:9",
            "layouts": [
                { "id": "titleContent", "name": "Titel und Inhalt",
                  "fixed": [{ "id": "logo", "kind": "shape", "x": 140, "y": 4, "w": 12, "h": 12, "fill": "#ff0000" }],
                  "footer": { "number": true, "date": true, "text": "A & B" } },
                { "id": "blank" }
            ],
            "slides": [
                { "id": "s1", "layout": "titleContent" },
                { "id": "s2", "layout": "titleContent" },
                { "id": "s3", "layout": "blank" },
                { "id": "s4" }
            ]
        }))
        .expect("Deck");
        let latex = deck_to_latex(&deck).latex;
        assert_eq!(
            latex.matches("\\newcommand{\\vtxlayouta}").count(),
            1,
            "{latex}"
        );
        // zweimal aufgerufen, einmal definiert
        assert_eq!(latex.matches("\\vtxlayouta").count(), 3);
        assert!(!latex.contains("\\vtxlayoutb"));
        assert!(latex.contains("\\insertframenumber"));
        assert!(latex.contains("\\today"));
        assert!(latex.contains("\\def\\vtxmastercolor{.}"));
        assert!(
            !latex.contains("\\begingroup"),
            "helle Folien: keine Umfärbung"
        );
        assert!(is_dark("#0f172a") && !is_dark("#ffffff") && !is_dark(""));
        assert!(latex.contains("A \\& B"));
        // Farbe des festen Elements ist definiert
        assert!(latex.contains("\\definecolor{vtxc1}{HTML}{FF0000}"));
        assert_eq!(letters(0), "a");
        assert_eq!(letters(27), "ab");
    }
    use serde_json::json;

    fn text(text: &str) -> Value {
        json!({ "type": "doc", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": text }] }] })
    }

    fn deck() -> SlideDeck {
        SlideDeck {
            title: "Vortrag & Test".into(),
            slides: vec![
                Slide {
                    id: "s1".into(),
                    notes: "Begrüßung".into(),
                    elements: vec![
                        SlideElement {
                            id: "e1".into(),
                            kind: "text".into(),
                            content: text("Titel mit 50 % Anteil"),
                            font_size: 36.0,
                            ..SlideElement::default()
                        },
                        SlideElement {
                            id: "e2".into(),
                            kind: "shape".into(),
                            shape: "ellipse".into(),
                            fill: "#ff0000".into(),
                            rotation: 30.0,
                            ..SlideElement::default()
                        },
                        SlideElement {
                            id: "e3".into(),
                            kind: "formula".into(),
                            latex: "\\int_0^1 x\\,dx".into(),
                            ..SlideElement::default()
                        },
                    ],
                    ..Slide::default()
                },
                Slide {
                    id: "s2".into(),
                    background: "#000000".into(),
                    elements: vec![SlideElement {
                        id: "e4".into(),
                        kind: "shape".into(),
                        shape: "arrow".into(),
                        stroke: "#ffffff".into(),
                        flip_h: true,
                        ..SlideElement::default()
                    }],
                    ..Slide::default()
                },
                Slide {
                    id: "s3".into(),
                    hidden: true,
                    ..Slide::default()
                },
            ],
            ..SlideDeck::default()
        }
    }

    #[test]
    fn exports_beamer_document() {
        let result = deck_to_latex(&deck());
        let latex = &result.latex;
        assert!(
            latex.contains("\\documentclass[aspectratio=169,xcolor={dvipsnames,table}]{beamer}")
        );
        assert!(latex.contains("\\usepackage[absolute,overlay]{textpos}"));
        assert!(latex.contains("\\title{Vortrag \\& Test}"));
        assert!(latex.contains("Titel mit 50 \\% Anteil"));
        assert!(latex.contains("\\fontsize{36}{43.2}\\selectfont"));
        assert!(latex.contains("ellipse [x radius=30, y radius=10]"));
        assert!(latex.contains("rotate around={-30:(40,20)}"));
        assert!(latex.contains("$\\displaystyle \\int_0^1 x\\,dx$"));
        assert!(latex.contains("\\note{Begrüßung}"));
        // Pfeil von rechts oben nach links unten, Folienhintergrund schwarz
        assert!(latex.contains("-{Stealth[length=3mm]}] (70,10) -- (10,30);"));
        assert!(latex.contains("{\\setbeamercolor{background canvas}{bg=vtxc"));
        // ausgeblendete Folie fehlt
        assert_eq!(latex.matches("\\begin{frame}").count(), 2);
        assert!(result.warnings.is_empty(), "{:?}", result.warnings);
        assert_eq!(latex.matches('{').count(), latex.matches('}').count());
    }

    #[test]
    fn elements_can_appear_step_by_step() {
        let mut deck = deck();
        deck.slides[0].elements[0].reveal = 3;
        let latex = deck_to_latex(&deck).latex;
        assert!(latex.contains("\\only<3->{%"), "{latex}");
        assert_eq!(latex.matches('{').count(), latex.matches('}').count());
        // 0 und 1: von Anfang an, keine Überlagerung
        deck.slides[0].elements[0].reveal = 1;
        assert!(!deck_to_latex(&deck).latex.contains("\\only<"));
        // Wert wird begrenzt und bleibt in der Datei erhalten
        let mut value = serde_json::to_value(&deck).unwrap();
        value["slides"][0]["elements"][0]["reveal"] = json!(999);
        let parsed = parse_deck(&value.to_string()).unwrap();
        assert_eq!(parsed.slides[0].elements[0].reveal, 20);
    }

    #[test]
    fn parses_and_sanitizes_deck_files() {
        let mut value = serde_json::to_value(deck()).unwrap();
        value["slides"][0]["elements"][0]["fontSize"] = json!(1000);
        value["aspect"] = json!("21:9");
        let parsed = parse_deck(&value.to_string()).unwrap();
        assert_eq!(parsed.aspect, "16:9");
        assert_eq!(parsed.slides[0].elements[0].font_size, 200.0);
        assert!(parse_deck("{\"format\":\"visutex-project\"}").is_err());
        assert!(parse_deck("kein json").is_err());
        // Minimaldatei: alles andere mit Standardwerten
        let minimal = parse_deck("{\"format\":\"visutex-slides\"}").unwrap();
        assert_eq!(minimal.grid.size, 5.0);
        assert!(minimal.slides.is_empty());
    }

    #[test]
    fn embeds_images_as_files() {
        let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let deck = SlideDeck {
            slides: vec![Slide {
                elements: vec![SlideElement {
                    kind: "image".into(),
                    src: png.into(),
                    ..SlideElement::default()
                }],
                ..Slide::default()
            }],
            ..SlideDeck::default()
        };
        let result = deck_to_latex(&deck);
        assert_eq!(result.assets.len(), 1);
        assert!(result.latex.contains(&format!(
            "\\includegraphics[width=60mm,height=20mm]{{{}}}",
            result.assets[0].path
        )));
    }
}
