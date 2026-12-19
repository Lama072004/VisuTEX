//! SVG → TikZ (F26): eine Vektorgrafik als bearbeitbare `tikzpicture` einfügen.
//!
//! Die SVG wird wie überall sicher gelesen (`core::svg`, `usvg`): Formen, Gruppen, Transformationen, `<use>`
//! und Text sind dort schon zu Pfaden in absoluten Koordinaten aufgelöst. Daraus entsteht je Pfad ein
//! `\path[…] … ;` mit Füllung, Linie, Deckkraft und Strichelung. Nicht umsetzbar (Verläufe, Muster, Bilder,
//! Masken, Filter, Beschneidung) wird vereinfacht bzw. weggelassen und als Hinweis gemeldet.
//! Koordinaten bleiben die der SVG (y nach unten): `x=S mm, y=-S mm` dreht und skaliert auf eine
//! Zeichnungsbreite von höchstens 14 cm.

use super::svg::with_tree;
use svg2pdf::usvg::{self, Node, Paint};

/// Mehr Pfadsegmente: die Zeichnung wäre als TikZ unbrauchbar (Kompilierzeit).
pub const MAX_SEGMENTS: usize = 40_000;
/// Größte Breite der Zeichnung in mm.
const MAX_WIDTH_MM: f64 = 140.0;
/// 1 mm in TeX-Punkten.
const PT_PER_MM: f64 = 2.845_276;

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TikzDrawing {
    /// Optionen der Umgebung (`x=…mm,y=-…mm,…`)
    pub options: String,
    /// Inhalt der `tikzpicture`
    pub code: String,
    /// Breite und Höhe in mm
    pub width_mm: f64,
    pub height_mm: f64,
    /// Was vereinfacht oder weggelassen wurde
    pub warnings: Vec<String>,
}

fn number(value: f32) -> String {
    let rounded = (f64::from(value) * 100.0).round() / 100.0;
    let text = format!("{rounded}");
    if text == "-0" {
        "0".into()
    } else {
        text
    }
}

fn color(color: usvg::Color) -> String {
    format!(
        "{{rgb,255:red,{};green,{};blue,{}}}",
        color.red, color.green, color.blue
    )
}

struct Writer {
    code: String,
    segments: usize,
    warnings: Vec<String>,
}

impl Writer {
    fn warn(&mut self, text: &str) {
        if !self.warnings.iter().any(|known| known == text) {
            self.warnings.push(text.to_string());
        }
    }

    fn group(&mut self, group: &usvg::Group) -> Result<(), String> {
        if group.clip_path().is_some() {
            self.warn("Beschneidungen (clip-path) werden nicht übernommen.");
        }
        if group.mask().is_some() {
            self.warn("Masken werden nicht übernommen.");
        }
        if !group.filters().is_empty() {
            self.warn("Filter (Unschärfe, Schatten …) werden nicht übernommen.");
        }
        for node in group.children() {
            match node {
                Node::Group(inner) => self.group(inner)?,
                Node::Path(path) => self.path(path)?,
                Node::Text(text) => self.group(text.flattened())?,
                Node::Image(_) => {
                    self.warn("Eingebettete Bilder in der SVG werden nicht übernommen.")
                }
            }
        }
        Ok(())
    }

    fn paint(&mut self, paint: &Paint) -> Option<String> {
        match paint {
            Paint::Color(value) => Some(color(*value)),
            Paint::LinearGradient(gradient) => {
                self.gradient_color(gradient.stops().first().map(|stop| stop.color()))
            }
            Paint::RadialGradient(gradient) => {
                self.gradient_color(gradient.stops().first().map(|stop| stop.color()))
            }
            Paint::Pattern(_) => {
                self.warn("Muster werden nicht übernommen (die Fläche bleibt leer).");
                None
            }
        }
    }

    fn gradient_color(&mut self, first: Option<usvg::Color>) -> Option<String> {
        self.warn("Farbverläufe werden durch die erste Farbe ersetzt.");
        first.map(color)
    }

    fn path(&mut self, path: &usvg::Path) -> Result<(), String> {
        if !path.is_visible() {
            return Ok(());
        }
        let transform = path.abs_transform();
        let map = |x: f32, y: f32| {
            let (px, py) = apply(&transform, x, y);
            format!("({},{})", number(px), number(py))
        };
        let mut options: Vec<String> = Vec::new();
        let scale = f64::from((transform.sx * transform.sx + transform.ky * transform.ky).sqrt());
        let mut has_paint = false;
        if let Some(fill) = path.fill() {
            if let Some(value) = self.paint(fill.paint()) {
                options.push(format!("fill={value}"));
                if fill.opacity().get() < 0.999 {
                    options.push(format!("fill opacity={}", number(fill.opacity().get())));
                }
                if fill.rule() == usvg::FillRule::EvenOdd {
                    options.push("even odd rule".into());
                }
                has_paint = true;
            }
        }
        if let Some(stroke) = path.stroke() {
            if let Some(value) = self.paint(stroke.paint()) {
                options.push(format!("draw={value}"));
                // Linienbreite in TeX-Punkten: SVG-Einheiten × Skalierung der Transformation × (mm je Einheit folgt aus x/y)
                options.push(format!(
                    "line width={{{}*\\vtxunit}}",
                    number(stroke.width().get() * scale as f32)
                ));
                if stroke.opacity().get() < 0.999 {
                    options.push(format!("draw opacity={}", number(stroke.opacity().get())));
                }
                match stroke.linecap() {
                    usvg::LineCap::Round => options.push("line cap=round".into()),
                    usvg::LineCap::Square => options.push("line cap=rect".into()),
                    usvg::LineCap::Butt => {}
                }
                match stroke.linejoin() {
                    usvg::LineJoin::Round => options.push("line join=round".into()),
                    usvg::LineJoin::Bevel => options.push("line join=bevel".into()),
                    _ => {}
                }
                if let Some(dashes) = stroke.dasharray() {
                    let pattern: Vec<String> = dashes
                        .iter()
                        .enumerate()
                        .map(|(index, value)| {
                            format!(
                                "{} {}\\vtxunit",
                                if index % 2 == 0 { "on" } else { "off" },
                                number(*value * scale as f32)
                            )
                        })
                        .collect();
                    if !pattern.is_empty() {
                        options.push(format!("dash pattern={}", pattern.join(" ")));
                    }
                }
                has_paint = true;
            }
        }
        if !has_paint {
            return Ok(());
        }
        let mut body = String::new();
        // zuletzt erreichter Punkt (abgebildet) – für quadratische Kurven
        let mut current = (0.0f32, 0.0f32);
        for segment in path.data().segments() {
            self.segments += 1;
            if self.segments > MAX_SEGMENTS {
                return Err(
                    "Die Grafik ist zu umfangreich für TikZ (mehr als 40 000 Pfadsegmente).".into(),
                );
            }
            use usvg::tiny_skia_path::PathSegment;
            match segment {
                PathSegment::MoveTo(point) => {
                    if !body.is_empty() {
                        body.push(' ');
                    }
                    body.push_str(&map(point.x, point.y));
                    current = apply(&transform, point.x, point.y);
                }
                PathSegment::LineTo(point) => {
                    body.push_str(&format!(" -- {}", map(point.x, point.y)));
                    current = apply(&transform, point.x, point.y);
                }
                PathSegment::QuadTo(control, point) => {
                    // quadratische Kurve als kubische: Steuerpunkte bei 2/3 zum Quadratpunkt
                    let control = apply(&transform, control.x, control.y);
                    let end = apply(&transform, point.x, point.y);
                    let c1 = (
                        current.0 + 2.0 / 3.0 * (control.0 - current.0),
                        current.1 + 2.0 / 3.0 * (control.1 - current.1),
                    );
                    let c2 = (
                        end.0 + 2.0 / 3.0 * (control.0 - end.0),
                        end.1 + 2.0 / 3.0 * (control.1 - end.1),
                    );
                    body.push_str(&format!(
                        " .. controls ({},{}) and ({},{}) .. ({},{})",
                        number(c1.0),
                        number(c1.1),
                        number(c2.0),
                        number(c2.1),
                        number(end.0),
                        number(end.1)
                    ));
                    current = end;
                }
                PathSegment::CubicTo(c1, c2, point) => {
                    body.push_str(&format!(
                        " .. controls {} and {} .. {}",
                        map(c1.x, c1.y),
                        map(c2.x, c2.y),
                        map(point.x, point.y)
                    ));
                    current = apply(&transform, point.x, point.y);
                }
                PathSegment::Close => body.push_str(" -- cycle"),
            }
        }
        if body.is_empty() {
            return Ok(());
        }
        self.code
            .push_str(&format!("\\path[{}] {body};\n", options.join(",")));
        Ok(())
    }
}

/// Punkt durch eine Transformation (Matrix `[sx kx tx; ky sy ty]`).
fn apply(transform: &usvg::Transform, x: f32, y: f32) -> (f32, f32) {
    (
        transform.sx * x + transform.kx * y + transform.tx,
        transform.ky * x + transform.sy * y + transform.ty,
    )
}

/// SVG-Daten → TikZ-Zeichnung.
pub fn convert(svg: &[u8]) -> Result<TikzDrawing, String> {
    with_tree(svg, true, |tree| {
        let size = tree.size();
        let (width, height) = (f64::from(size.width()), f64::from(size.height()));
        if !(width > 0.0 && height > 0.0) {
            return Err("Die SVG-Grafik hat keine Größe.".to_string());
        }
        let mut writer = Writer {
            code: String::new(),
            segments: 0,
            warnings: Vec::new(),
        };
        writer.group(tree.root())?;
        if writer.code.is_empty() {
            return Err("In der SVG-Grafik wurde nichts Darstellbares gefunden.".into());
        }
        // Einheit: so viele mm je SVG-Einheit, dass die Zeichnung höchstens 14 cm breit ist
        let unit_mm = (MAX_WIDTH_MM / width).min(0.3528);
        // `\vtxunit` = Länge einer SVG-Einheit (Linienbreiten und Striche wachsen mit der Zeichnung)
        let options = format!("x={}mm,y=-{}mm,line join=miter,/utils/exec=\\pgfmathsetlengthmacro{{\\vtxunit}}{{{}mm}}", number(unit_mm as f32), number(unit_mm as f32), number(unit_mm as f32));
        let _ = PT_PER_MM;
        Ok(TikzDrawing {
            options,
            code: writer.code.trim_end().to_string(),
            width_mm: width * unit_mm,
            height_mm: height * unit_mm,
            warnings: writer.warnings,
        })
    })?
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50" viewBox="0 0 100 50">
      <rect x="10" y="5" width="30" height="20" fill="#ff0000" stroke="#0000ff" stroke-width="2"/>
      <circle cx="70" cy="25" r="10" fill="none" stroke="black" stroke-dasharray="4 2"/>
      <g transform="translate(5,5)"><path d="M0 40 L20 40 Q30 20 40 40 Z" fill="#00ff00" fill-opacity="0.5" fill-rule="evenodd"/></g>
    </svg>"##;

    #[test]
    fn converts_shapes_to_paths_with_style() {
        let drawing = convert(SVG.as_bytes()).unwrap();
        assert!(drawing.options.starts_with("x="), "{}", drawing.options);
        assert!(
            drawing
                .code
                .contains("fill={rgb,255:red,255;green,0;blue,0}"),
            "{}",
            drawing.code
        );
        assert!(drawing
            .code
            .contains("draw={rgb,255:red,0;green,0;blue,255}"));
        assert!(
            drawing
                .code
                .contains("dash pattern=on 4\\vtxunit off 2\\vtxunit"),
            "{}",
            drawing.code
        );
        assert!(
            drawing.code.contains("fill opacity=0.5") && drawing.code.contains("even odd rule")
        );
        // Gruppe mit Verschiebung: der Pfad liegt um (5,5) versetzt
        assert!(drawing.code.contains("(5,45)"), "{}", drawing.code);
        assert!(drawing.code.contains("-- cycle") && drawing.code.contains("controls"));
        assert!((drawing.width_mm - 100.0 * 0.3528).abs() < 0.01);
        assert!(drawing.warnings.is_empty(), "{:?}", drawing.warnings);
    }

    #[test]
    fn reports_what_cannot_be_converted() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
          <defs><linearGradient id="g"><stop offset="0" stop-color="#112233"/><stop offset="1" stop-color="#ffffff"/></linearGradient>
          <clipPath id="c"><rect width="5" height="5"/></clipPath></defs>
          <rect width="20" height="20" fill="url(#g)" clip-path="url(#c)"/></svg>"##;
        let drawing = convert(svg.as_bytes()).unwrap();
        assert!(
            drawing.code.contains("red,17;green,34;blue,51"),
            "{}",
            drawing.code
        );
        assert!(
            drawing.warnings.iter().any(|w| w.contains("Farbverläufe")),
            "{:?}",
            drawing.warnings
        );
        assert!(
            drawing
                .warnings
                .iter()
                .any(|w| w.contains("Beschneidungen")),
            "{:?}",
            drawing.warnings
        );
    }

    #[test]
    fn rejects_empty_broken_and_hostile_input() {
        assert!(convert(b"kein svg").is_err());
        assert!(
            convert(br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#)
                .unwrap_err()
                .contains("nichts Darstellbares")
        );
        // externe Bilder werden nie gelesen
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image href="/etc/passwd" width="10" height="10"/></svg>"#;
        assert!(convert(svg).is_err());
    }
}
