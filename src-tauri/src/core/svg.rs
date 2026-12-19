//! SVG sicher lesen (eingefügte Bilder, Folienbilder, Bilder aus fremden Word-Dokumenten).
//!
//! `usvg` löst `<image href="…">` standardmäßig als **Dateipfad** auf: Eine SVG aus fremder Quelle
//! könnte so lokale Dateien unsichtbar in das erzeugte PDF holen oder über einen UNC-Pfad
//! (`\\rechner\freigabe\…`) eine Netzverbindung samt Windows-Anmeldung (NTLM) auslösen. Hier
//! werden nur eingebettete Daten (`data:`-URLs) gelesen; jeder andere Verweis wird verworfen,
//! **ohne** das Dateisystem zu berühren. Systemschriften werden einmal je Prozess geladen und
//! danach geteilt.
//!
//! Härtung gegen präparierte Dateien:
//! - Das XML wird selbst mit `roxmltree` gelesen, **nach** der Vorprüfung in
//!   [`crate::core::xml_guard`] (Verschachtelung auch hinter einer DTD, Entitäten-Explosion);
//!   danach wird die Tiefe am fertigen Dokument noch einmal gemessen.
//! - `usvg`/`svg2pdf` arbeiten rekursiv, auch über `<use>`-Ketten (bis 1024 Ebenen), die keine
//!   XML-Verschachtelung brauchen. Lesen, Umwandeln und Freigeben des Baums laufen deshalb in
//!   einem eigenen Faden mit großem Stapel ([`PARSE_STACK`]).
//! - Eingebettete Bilder haben ein Aufwandsbudget je Umwandlung ([`MAX_RESOLVED_BYTES`],
//!   [`MAX_NESTED_SVGS`]) – `<use>` kann dasselbe Bild beliebig oft auflösen lassen.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use svg2pdf::usvg;

/// Höchstgröße einer SVG-Datei (Text), die umgewandelt wird.
pub const MAX_SVG_BYTES: usize = 32 * 1024 * 1024;

/// Höchste Verschachtelung von Elementen: der XML-Leser und `usvg` arbeiten rekursiv, eine
/// präparierte, sehr tief verschachtelte SVG liefe sonst über den Stapel (Abbruch der App).
pub const MAX_SVG_NESTING: usize = 200;

/// Höchstzahl XML-Knoten einer SVG (`usvg` selbst erlaubt höchstens 1 Mio. SVG-Elemente).
const SVG_NODES_LIMIT: u32 = 4_000_000;

/// Stapelgröße des Fadens, in dem gelesen und umgewandelt wird (nur reserviert, nicht belegt).
pub const PARSE_STACK: usize = 64 * 1024 * 1024;

/// Summe der eingebetteten Bilddaten, die je Umwandlung aufgelöst werden (danach: weggelassen).
pub const MAX_RESOLVED_BYTES: usize = 128 * 1024 * 1024;

/// Höchstzahl eingebetteter SVG-Bilder, die je Umwandlung gelesen werden.
pub const MAX_NESTED_SVGS: usize = 64;

/// Systemschriften, einmal geladen.
fn system_fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut database = usvg::fontdb::Database::new();
            database.load_system_fonts();
            Arc::new(database)
        })
        .clone()
}

/// Aufwandsbudget für eingebettete Bilder (eine Umwandlung).
struct Budget {
    bytes: AtomicUsize,
    svgs: AtomicUsize,
}

impl Budget {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            bytes: AtomicUsize::new(MAX_RESOLVED_BYTES),
            svgs: AtomicUsize::new(MAX_NESTED_SVGS),
        })
    }
}

fn take(counter: &AtomicUsize, amount: usize) -> bool {
    counter
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
            left.checked_sub(amount)
        })
        .is_ok()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Raster {
    Png,
    Jpeg,
    Gif,
    Webp,
}

/// Rasterformat nach Signatur (vorrangig) oder MIME-Typ.
fn raster_format(data: &[u8], mime: &str) -> Option<Raster> {
    let by_signature = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Raster::Png)
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Raster::Jpeg)
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some(Raster::Gif)
    } else if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        Some(Raster::Webp)
    } else {
        None
    };
    by_signature.or(match mime {
        "image/png" => Some(Raster::Png),
        "image/jpg" | "image/jpeg" => Some(Raster::Jpeg),
        "image/gif" => Some(Raster::Gif),
        "image/webp" => Some(Raster::Webp),
        _ => None,
    })
}

/// Bildverweise werden nie aufgelöst (eingebettete SVGs dürfen selbst keine Bilder haben – wie
/// in `usvg`).
fn no_images() -> usvg::ImageHrefResolver<'static> {
    usvg::ImageHrefResolver {
        resolve_data: Box::new(|_, _, _| None),
        resolve_string: Box::new(|_, _| None),
    }
}

/// Optionen für eine eingebettete SVG (wie `usvg::load_sub_svg`, aber ohne Bildverweise).
fn nested_options(parent: &usvg::Options) -> usvg::Options<'static> {
    usvg::Options {
        resources_dir: None,
        dpi: parent.dpi,
        font_family: parent.font_family.clone(),
        font_size: parent.font_size,
        languages: parent.languages.clone(),
        shape_rendering: parent.shape_rendering,
        text_rendering: parent.text_rendering,
        image_rendering: parent.image_rendering,
        default_size: parent.default_size,
        image_href_resolver: no_images(),
        fontdb: parent.fontdb.clone(),
        ..usvg::Options::default()
    }
}

/// Leseoptionen: Bildverweise nur als `data:`-URL (mit Budget), keine Dateien, keine Netzpfade.
/// `fonts`: Systemschriften mitgeben (für Text in der SVG; Größenbestimmung braucht sie nicht).
fn safe_options(fonts: bool) -> usvg::Options<'static> {
    let budget = Budget::new();
    let mut options = usvg::Options {
        resources_dir: None,
        ..usvg::Options::default()
    };
    options.image_href_resolver = usvg::ImageHrefResolver {
        resolve_data: Box::new(move |mime, data, options| {
            if !take(&budget.bytes, data.len()) {
                return None;
            }
            // Rasterbilder (auch mit MIME `text/plain` o. Ä.) nach ihrer Signatur
            if let Some(format) = raster_format(&data, mime) {
                return Some(match format {
                    Raster::Png => usvg::ImageKind::PNG(data),
                    Raster::Jpeg => usvg::ImageKind::JPEG(data),
                    Raster::Gif => usvg::ImageKind::GIF(data),
                    Raster::Webp => usvg::ImageKind::WEBP(data),
                });
            }
            if !matches!(mime, "image/svg+xml" | "text/plain") || !take(&budget.svgs, 1) {
                return None;
            }
            // eingebettete SVG: dieselben Prüfungen wie die äußere
            let text = plain_svg(&data).ok()?;
            build_tree(&text, &nested_options(options))
                .ok()
                .map(usvg::ImageKind::SVG)
        }),
        // alles andere (Dateipfad, UNC, URL) wird nie geöffnet
        resolve_string: Box::new(|_, _| None),
    };
    if fonts {
        options.fontdb = system_fonts();
    }
    options
}

/// SVG als Text (SVGZ entpackt, höchstens [`MAX_SVG_BYTES`]).
fn plain_svg(svg: &[u8]) -> Result<std::borrow::Cow<'_, str>, String> {
    use std::borrow::Cow;
    use std::io::Read;
    let too_large = || "Die SVG-Grafik ist zu groß.".to_string();
    if svg.len() > MAX_SVG_BYTES {
        return Err(too_large());
    }
    if svg.starts_with(&[0x1f, 0x8b]) {
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(svg)
            .take(MAX_SVG_BYTES as u64 + 1)
            .read_to_end(&mut decoded)
            .map_err(|_| "Die SVGZ-Grafik ist beschädigt.".to_string())?;
        if decoded.len() > MAX_SVG_BYTES {
            return Err(too_large());
        }
        Ok(Cow::Owned(
            String::from_utf8(decoded).map_err(|_| "Die SVG-Grafik ist kein UTF-8-Text.")?,
        ))
    } else {
        Ok(Cow::Borrowed(
            std::str::from_utf8(svg).map_err(|_| "Die SVG-Grafik ist kein UTF-8-Text.")?,
        ))
    }
}

/// Vorprüfung, eigenes Parsen (DTD erlaubt, Entitäten geprüft), Tiefe messen, `usvg`-Baum.
fn build_tree(text: &str, options: &usvg::Options) -> Result<usvg::Tree, String> {
    use crate::core::xml_guard::{self, XmlProblem};
    match xml_guard::check(text, MAX_SVG_NESTING) {
        Ok(()) => {}
        Err(XmlProblem::TooDeep) => return Err("Die SVG-Grafik ist zu tief verschachtelt.".into()),
        Err(XmlProblem::Malformed) => {
            return Err("Die SVG-Grafik ist unvollständig oder ungültig.".into())
        }
        Err(XmlProblem::UnsafeEntity | XmlProblem::EntityExpansion) => {
            return Err("Die SVG-Grafik enthält unzulässige Entitäten (DTD).".into())
        }
    }
    let document = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            nodes_limit: SVG_NODES_LIMIT,
        },
    )
    .map_err(|error| format!("SVG konnte nicht gelesen werden: {error}"))?;
    if xml_guard::max_depth(&document) > MAX_SVG_NESTING {
        return Err("Die SVG-Grafik ist zu tief verschachtelt.".into());
    }
    usvg::Tree::from_xmltree(&document, options)
        .map_err(|error| format!("SVG konnte nicht gelesen werden: {error}"))
}

/// Führt `work` in einem Faden mit großem Stapel aus (Panik → Fehler statt Abbruch).
fn on_large_stack<R: Send>(work: impl FnOnce() -> Result<R, String> + Send) -> Result<R, String> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("visutex-svg".into())
            .stack_size(PARSE_STACK)
            .spawn_scoped(scope, work)
            .map_err(|error| format!("SVG konnte nicht gelesen werden: {error}"))?
            .join()
            .map_err(|_| "SVG konnte nicht gelesen werden (interner Fehler).".to_string())?
    })
}

/// SVG sicher lesen und mit dem Baum arbeiten; Lesen, `work` und Freigeben laufen im Faden mit
/// großem Stapel.
pub fn with_tree<R: Send>(
    svg: &[u8],
    fonts: bool,
    work: impl FnOnce(&usvg::Tree) -> R + Send,
) -> Result<R, String> {
    let text = plain_svg(svg)?;
    let text: &str = &text;
    on_large_stack(move || {
        let tree = build_tree(text, &safe_options(fonts))?;
        let result = work(&tree);
        drop(tree);
        Ok(result)
    })
}

/// SVG → PDF (Vektor bleibt Vektor), ohne Datei- oder Netzzugriff.
pub fn to_pdf(svg: &[u8]) -> Result<Vec<u8>, String> {
    with_tree(svg, true, |tree| {
        svg2pdf::to_pdf(
            tree,
            svg2pdf::ConversionOptions::default(),
            svg2pdf::PageOptions::default(),
        )
        .map_err(|error| format!("SVG konnte nicht nach PDF konvertiert werden: {error}"))
    })?
}

/// Größe in Pixeln (`None`, wenn nicht lesbar).
pub fn size(svg: &[u8]) -> (Option<u32>, Option<u32>) {
    with_tree(svg, false, |tree| {
        let size = tree.size();
        (
            Some(size.width().round() as u32),
            Some(size.height().round() as u32),
        )
    })
    .unwrap_or((None, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    /// 1×1-PNG
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

    fn count_images(group: &usvg::Group) -> usize {
        group
            .children()
            .iter()
            .map(|node| match node {
                usvg::Node::Image(_) => 1,
                usvg::Node::Group(inner) => count_images(inner),
                _ => 0,
            })
            .sum()
    }

    /// Anzahl gelesener Bilder (Fehler: die SVG ist nicht lesbar).
    fn images_in(svg: &[u8]) -> Result<usize, String> {
        with_tree(svg, false, |tree| count_images(tree.root()))
    }

    fn svg_with_href(href: &str) -> Vec<u8> {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="20" height="20"><image width="10" height="10" href="{href}"/><image x="10" width="10" height="10" xlink:href="{href}"/><filter id="f"><feImage href="{href}"/></filter><rect width="5" height="5" filter="url(#f)"/></svg>"#
        )
        .into_bytes()
    }

    fn base64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn local_and_unc_references_are_never_read() {
        let dir = std::env::temp_dir().join(format!("visutex-svg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("Ordner");
        let file = dir.join("geheim.png");
        std::fs::write(
            &file,
            base64::engine::general_purpose::STANDARD
                .decode(PNG)
                .expect("PNG"),
        )
        .expect("schreiben");
        let path = file.display().to_string();
        let local = svg_with_href(&path);
        // Gegenprobe: die Standardoptionen von usvg lesen die Datei tatsächlich
        let unsafe_tree =
            usvg::Tree::from_data(&local, &usvg::Options::default()).expect("Standard");
        assert!(count_images(unsafe_tree.root()) > 0, "Gegenprobe");
        // sichere Optionen: kein Bild, kein Dateizugriff
        assert_eq!(images_in(&local), Ok(0));
        let url = format!("file:///{}", path.replace('\\', "/"));
        for href in [
            url.as_str(),
            r"\\visutex-test-host.invalid\freigabe\bild.png",
            "//visutex-test-host.invalid/freigabe/bild.png",
            "geheim.png",
        ] {
            assert_eq!(images_in(&svg_with_href(href)), Ok(0), "{href}");
        }
        // PDF ohne das Bild (gleich groß wie eine SVG ganz ohne Verweis)
        let pdf = to_pdf(&local).expect("PDF");
        let reference = to_pdf(&svg_with_href("")).expect("PDF");
        assert_eq!(pdf.len(), reference.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deeply_nested_svg_is_rejected_without_stack_overflow() {
        let deep = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="5" height="5">{}<rect width="1" height="1"/>{}</svg>"#,
            "<g>".repeat(50_000),
            "</g>".repeat(50_000)
        );
        assert!(images_in(deep.as_bytes()).is_err_and(|error| error.contains("verschachtelt")));
        assert!(to_pdf(deep.as_bytes()).is_err());
        // dieselbe SVG als eingebettetes Bild: wird verworfen, die äußere SVG bleibt lesbar
        let outer = svg_with_href(&format!(
            "data:image/svg+xml;base64,{}",
            base64(deep.as_bytes())
        ));
        assert_eq!(images_in(&outer), Ok(0));
        // normale Verschachtelung bleibt erlaubt
        let normal = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="5" height="5">{}<rect width="1" height="1"/>{}</svg>"#,
            "<g>".repeat(50),
            "</g>".repeat(50)
        );
        assert!(images_in(normal.as_bytes()).is_ok());
    }

    /// Befund M1: eine DTD mit `>` in einem Entitätswert versteckte die Tiefe vor der Vorprüfung.
    #[test]
    fn nesting_hidden_behind_a_dtd_is_rejected() {
        let tspans = "<tspan>".repeat(100_000);
        let deep = format!(
            r#"<!DOCTYPE svg [<!ENTITY a ">x<b c='">]><svg xmlns="http://www.w3.org/2000/svg" width="5" height="5"><text>{tspans}</text></svg>"#
        );
        assert!(images_in(deep.as_bytes()).is_err_and(|error| error.contains("verschachtelt")));
        assert!(to_pdf(deep.as_bytes()).is_err());
        assert_eq!(size(deep.as_bytes()), (None, None));
        // ohne verdächtige Entität, nur DTD davor: ebenso
        let deep = format!(
            r#"<!DOCTYPE svg [<!ENTITY a "ok">]><svg xmlns="http://www.w3.org/2000/svg" width="5" height="5"><text>{tspans}</text></svg>"#
        );
        assert!(images_in(deep.as_bytes()).is_err_and(|error| error.contains("verschachtelt")));
        // auch als eingebettetes Bild
        let outer = svg_with_href(&format!(
            "data:image/svg+xml;base64,{}",
            base64(deep.as_bytes())
        ));
        assert_eq!(images_in(&outer), Ok(0));
    }

    /// Befund M2: viele Verweise auf eine große Entität dürfen den Speicher nicht füllen.
    #[test]
    fn entity_expansion_is_rejected_before_parsing() {
        let started = std::time::Instant::now();
        let bomb = format!(
            r#"<!DOCTYPE svg [<!ENTITY a "{}">]><svg xmlns="http://www.w3.org/2000/svg" width="5" height="5"><text>{}</text></svg>"#,
            "x".repeat(1000),
            "&a;".repeat(2_000_000)
        );
        assert!(images_in(bomb.as_bytes()).is_err_and(|error| error.contains("Entitäten")));
        // Entität mit Markup (könnte Elemente erzeugen) ebenso
        let markup = r#"<!DOCTYPE svg [<!ENTITY a "<g><g><g>">]><svg xmlns="http://www.w3.org/2000/svg" width="5" height="5">&a;</svg>"#;
        assert!(images_in(markup.as_bytes()).is_err_and(|error| error.contains("Entitäten")));
        assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
        // Illustrator-Stil: Namensräume als Entitäten bleiben lesbar
        let illustrator = r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
	<!ENTITY ns_svg "http://www.w3.org/2000/svg">
	<!ENTITY ns_xlink "http://www.w3.org/1999/xlink">
]>
<svg version="1.1" xmlns="&ns_svg;" xmlns:xlink="&ns_xlink;" width="30" height="12"><rect width="30" height="12"/></svg>"#;
        assert_eq!(size(illustrator.as_bytes()), (Some(30), Some(12)));
    }

    #[test]
    fn embedded_data_images_still_work() {
        let svg = svg_with_href(&format!("data:image/png;base64,{PNG}"));
        assert!(images_in(&svg).expect("lesbar") >= 2);
        assert_eq!(size(&svg), (Some(20), Some(20)));
        assert!(to_pdf(&svg).expect("PDF").starts_with(b"%PDF"));
    }

    /// Befund N3: Rasterbild mit MIME `text/plain` (oder ohne Typ) wird an der Signatur erkannt.
    #[test]
    fn raster_with_text_mime_is_recognised_by_signature() {
        for href in [
            format!("data:text/plain;base64,{PNG}"),
            format!("data:;base64,{PNG}"),
            format!("data:application/octet-stream;base64,{PNG}"),
        ] {
            assert!(
                images_in(&svg_with_href(&href)).expect("lesbar") >= 2,
                "{href}"
            );
        }
        assert_eq!(
            raster_format(b"GIF89a....", "text/plain"),
            Some(Raster::Gif)
        );
        assert_eq!(
            raster_format(b"RIFF\0\0\0\0WEBPVP8 ", "text/plain"),
            Some(Raster::Webp)
        );
        assert_eq!(raster_format(b"<svg/>", "text/plain"), None);
        // eingebettete SVG mit MIME text/plain bleibt eine SVG
        let inner = r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4"/></svg>"#;
        let svg = svg_with_href(&format!(
            "data:text/plain;base64,{}",
            base64(inner.as_bytes())
        ));
        assert!(images_in(&svg).expect("lesbar") >= 2);
    }

    /// Befund N2: per `<use>` beliebig oft aufgelöste eingebettete SVG hat ein Budget.
    #[test]
    fn repeatedly_used_embedded_svg_is_limited() {
        let inner = r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4"/></svg>"#;
        let href = format!("data:image/svg+xml;base64,{}", base64(inner.as_bytes()));
        let uses: String = (0..300)
            .map(|index| format!(r##"<use href="#bild" x="{index}"/>"##))
            .collect();
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="10"><defs><image id="bild" width="4" height="4" href="{href}"/></defs>{uses}</svg>"#
        );
        let count = images_in(svg.as_bytes()).expect("lesbar");
        assert!(count > 0 && count <= MAX_NESTED_SVGS, "{count}");
    }

    /// `<use>`-Ketten brauchen keine XML-Verschachtelung, lassen `usvg` aber tief rekursiv
    /// arbeiten: der große Stapel des Lesefadens fängt das ab.
    #[test]
    fn long_use_chain_does_not_overflow_the_stack() {
        let levels = 500;
        let mut defs = String::new();
        for level in 0..levels {
            defs.push_str(&format!(
                r##"<g id="g{level}"><use href="#g{}"/></g>"##,
                level + 1
            ));
        }
        defs.push_str(&format!(
            r#"<g id="g{levels}"><rect width="1" height="1"/></g>"#
        ));
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="5" height="5"><defs>{defs}</defs><use href="#g0"/></svg>"##
        );
        // lesbar oder abgelehnt – aber kein Abbruch
        let _ = images_in(svg.as_bytes());
        let _ = to_pdf(svg.as_bytes());
    }
}
