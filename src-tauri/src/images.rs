//! Bilder in den Projektordner übernehmen (`Abbildungen/`).
//!
//! LaTeX (alle Engines) unterstützt PNG, JPEG und PDF. Andere Formate werden
//! beim Einfügen konvertiert: GIF/WebP/BMP/TIFF → PNG, SVG → PDF (Vektor bleibt
//! Vektor). EPS wird abgelehnt (bräuchte Ghostscript/Shell-Escape).

use crate::core::export::{content_hash, parse_data_url};
use base64::Engine;
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const IMAGE_FOLDER: &str = "Abbildungen";
/// Zählernamen je Bildname (`bild.png`, `bild-1.png` …), bevor der Inhalts-Prüfwert den Namen bildet.
const STORE_COUNTER_NAMES: usize = 8;
/// Weitere Versuche mit Prüfwert im Namen (nur bei Kollision oder gesperrten Dateien).
const STORE_HASH_NAMES: usize = 16;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedImage {
    /// Relativer Pfad im Projektordner, z. B. `Abbildungen/messung.png`.
    pub latex_path: String,
    pub converted_from: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// Dateiname ohne Sonderzeichen (LaTeX-/Engine-sicher).
pub fn sanitize_stem(stem: &str) -> String {
    let mut result = String::new();
    for character in stem.chars() {
        match character {
            'ä' => result.push_str("ae"),
            'ö' => result.push_str("oe"),
            'ü' => result.push_str("ue"),
            'Ä' => result.push_str("Ae"),
            'Ö' => result.push_str("Oe"),
            'Ü' => result.push_str("Ue"),
            'ß' => result.push_str("ss"),
            c if c.is_ascii_alphanumeric() || c == '-' || c == '_' => result.push(c),
            _ => {
                if !result.ends_with('-') {
                    result.push('-');
                }
            }
        }
    }
    let trimmed = result
        .trim_matches('-')
        .chars()
        .take(60)
        .collect::<String>();
    if trimmed.is_empty() {
        "bild".into()
    } else {
        trimmed
    }
}

/// Schreibt `bytes` als `Abbildungen/<stem>.<ext>`; gleicher Inhalt wird
/// wiederverwendet, abweichender Inhalt bekommt einen Zähler-Suffix (nach einigen Versuchen den
/// Prüfwert des Inhalts).
fn store(project_root: &Path, stem: &str, extension: &str, bytes: &[u8]) -> Result<String, String> {
    let folder = project_root.join(IMAGE_FOLDER);
    std::fs::create_dir_all(&folder).map_err(|error| {
        format!("Ordner „{IMAGE_FOLDER}“ konnte nicht angelegt werden: {error}")
    })?;
    let stem = sanitize_stem(stem);
    // Wenige Zählernamen (`bild-1.png` …), danach ein Name aus dem Inhalt: So bleibt die Zahl der
    // Vergleiche je Bild klein, auch wenn ein (präpariertes) Word-Dokument tausende Bilder mit
    // gleichem Namen enthält (früher wurden dann alle Vorgänger gelesen – quadratisch).
    let hash = content_hash(bytes);
    let candidates = (0..STORE_COUNTER_NAMES)
        .map(|counter| {
            if counter == 0 {
                format!("{stem}.{extension}")
            } else {
                format!("{stem}-{counter}.{extension}")
            }
        })
        .chain((0..STORE_HASH_NAMES).map(|counter| {
            if counter == 0 {
                format!("{stem}-{hash}.{extension}")
            } else {
                format!("{stem}-{hash}-{counter}.{extension}")
            }
        }));
    for name in candidates {
        let target = folder.join(&name);
        // andere Größe = anderer Inhalt: ohne Lesen weiter
        if std::fs::metadata(&target).is_ok_and(|metadata| metadata.len() != bytes.len() as u64) {
            continue;
        }
        match std::fs::read(&target) {
            Ok(existing) if existing == bytes => return Ok(format!("{IMAGE_FOLDER}/{name}")),
            Ok(_) => continue,
            // Nur „nicht vorhanden“ heißt frei; Zugriff verweigert/gesperrt darf nie überschreiben.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match create_new(&target, bytes) {
                    Ok(()) => return Ok(format!("{IMAGE_FOLDER}/{name}")),
                    // gleichzeitig angelegt: Namen erneut prüfen (gleicher Inhalt wird wiederverwendet)
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        if std::fs::read(&target).is_ok_and(|existing| existing == bytes) {
                            return Ok(format!("{IMAGE_FOLDER}/{name}"));
                        }
                    }
                    Err(error) => {
                        return Err(format!("Bild konnte nicht gespeichert werden: {error}"))
                    }
                }
            }
            Err(error) => {
                return Err(format!(
                    "„{}“ konnte nicht geprüft werden: {error}",
                    target.display()
                ))
            }
        }
    }
    Err("Kein freier Dateiname im Bildordner gefunden.".into())
}

/// Legt `target` nur an, wenn es noch nicht existiert (`create_new`), und schreibt es auf den
/// Datenträger; bei einem Fehler beim Schreiben bleibt keine halbe Datei zurück.
fn create_new(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    if result.is_err() {
        drop(file);
        let _ = std::fs::remove_file(target);
    }
    result
}

fn dimensions(bytes: &[u8]) -> (Option<u32>, Option<u32>) {
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_dimensions().ok())
        .map(|(width, height)| (Some(width), Some(height)))
        .unwrap_or((None, None))
}

fn to_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let image = image::load_from_memory(bytes)
        .map_err(|error| format!("Bild konnte nicht gelesen werden: {error}"))?;
    let mut output = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut output, image::ImageFormat::Png)
        .map_err(|error| format!("Bild konnte nicht nach PNG konvertiert werden: {error}"))?;
    Ok(output.into_inner())
}

/// SVG → PDF ohne Datei- oder Netzzugriff (Bildverweise nur als `data:`-URL, siehe `core::svg`).
pub fn svg_to_pdf(svg: &[u8]) -> Result<Vec<u8>, String> {
    crate::core::svg::to_pdf(svg)
}

/// Konvertiert Bilddaten in ein LaTeX-taugliches Format und legt sie ab.
pub fn store_image_bytes(
    project_root: &Path,
    stem: &str,
    extension: &str,
    bytes: &[u8],
) -> Result<ImportedImage, String> {
    let extension = extension.to_ascii_lowercase();
    let (target_extension, data, converted_from) = match extension.as_str() {
        "png" => ("png", bytes.to_vec(), None),
        "jpg" | "jpeg" => ("jpg", bytes.to_vec(), None),
        "pdf" => ("pdf", bytes.to_vec(), None),
        "gif" | "webp" | "bmp" | "tif" | "tiff" => ("png", to_png(bytes)?, Some(extension.clone())),
        "svg" => ("pdf", svg_to_pdf(bytes)?, Some(extension.clone())),
        "eps" | "ps" => {
            return Err(
                "EPS-Grafiken werden nicht unterstützt – bitte als PDF oder SVG exportieren."
                    .into(),
            )
        }
        other => return Err(format!("Das Bildformat „{other}“ wird nicht unterstützt.")),
    };
    let (width, height) = if target_extension == "pdf" {
        (None, None)
    } else {
        dimensions(&data)
    };
    let latex_path = store(project_root, stem, target_extension, &data)?;
    Ok(ImportedImage {
        latex_path,
        converted_from,
        width,
        height,
    })
}

pub fn import_image_file(source: &Path, project_root: &Path) -> Result<ImportedImage, String> {
    let bytes = std::fs::read(source).map_err(|error| {
        format!(
            "Bild „{}“ konnte nicht gelesen werden: {error}",
            source.display()
        )
    })?;
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "bild".into());
    let extension = source
        .extension()
        .map(|extension| extension.to_string_lossy().into_owned())
        .unwrap_or_default();
    store_image_bytes(project_root, &stem, &extension, &bytes)
}

/// Eingefügtes/abgelegtes Bild (data:-URL aus der Zwischenablage).
pub fn import_image_data_url(data_url: &str, project_root: &Path) -> Result<ImportedImage, String> {
    let (mime, base64) =
        parse_data_url(data_url).ok_or("Die eingefügten Bilddaten sind ungültig.")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(base64.as_bytes())
        .map_err(|_| "Die eingefügten Bilddaten sind ungültig.".to_string())?;
    let extension = match mime.as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/svg+xml" => "svg",
        "application/pdf" => "pdf",
        other => return Err(format!("Das Bildformat „{other}“ wird nicht unterstützt.")),
    };
    store_image_bytes(
        project_root,
        &format!("eingefuegt-{}", content_hash(&bytes)),
        extension,
        &bytes,
    )
}

/// Absoluter Pfad einer Projektdatei (nur sichere relative Pfade).
pub fn resolve_in_project(project_root: &Path, relative: &str) -> Option<PathBuf> {
    let relative = relative.replace('\\', "/");
    crate::core::settings::is_safe_relative_path(&relative).then(|| project_root.join(relative))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_and_converts() {
        assert_eq!(
            sanitize_stem("Messung März 2026 (final)"),
            "Messung-Maerz-2026-final"
        );
        assert_eq!(sanitize_stem("###"), "bild");
        let root = std::env::temp_dir().join(format!("visutex-images-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // 1×1-GIF
        let gif = base64::engine::general_purpose::STANDARD
            .decode("R0lGODlhAQABAIAAAP///wAAACH5BAEAAAAALAAAAAABAAEAAAICRAEAOw==")
            .unwrap();
        let first = store_image_bytes(&root, "Test Bild", "gif", &gif).unwrap();
        assert_eq!(first.latex_path, "Abbildungen/Test-Bild.png");
        assert_eq!(first.converted_from.as_deref(), Some("gif"));
        assert_eq!(first.width, Some(1));
        // Gleicher Inhalt → gleiche Datei
        let again = store_image_bytes(&root, "Test Bild", "gif", &gif).unwrap();
        assert_eq!(again.latex_path, first.latex_path);
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="red"/></svg>"#;
        let vector = store_image_bytes(&root, "vektor", "svg", svg).unwrap();
        assert_eq!(vector.latex_path, "Abbildungen/vektor.pdf");
        let pdf = std::fs::read(root.join("Abbildungen/vektor.pdf")).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
        assert!(store_image_bytes(&root, "x", "eps", b"%!PS").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn word_export_reads_only_project_images() {
        let base = std::env::temp_dir().join(format!("visutex-docx-img-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("projekt");
        std::fs::create_dir_all(root.join("abb")).unwrap();
        let gif = base64::engine::general_purpose::STANDARD
            .decode("R0lGODlhAQABAIAAAP///wAAACH5BAEAAAAALAAAAAABAAEAAAICRAEAOw==")
            .unwrap();
        let png = to_png(&gif).unwrap();
        std::fs::write(root.join("abb/logo.png"), &png).unwrap();
        std::fs::write(base.join("draussen.png"), &png).unwrap();
        let outside_abs = base.join("draussen.png").display().to_string();
        assert!(matches!(
            docx_project_image(&root, "abb/logo.png", ""),
            Ok(Some(_))
        ));
        assert!(matches!(
            docx_project_image(&root, "logo", "\\graphicspath{{abb/}}"),
            Ok(Some(_))
        ));
        assert!(matches!(
            docx_project_image(&root, "fehlt.png", ""),
            Ok(None)
        ));
        for refused in [
            "../draussen.png",
            outside_abs.as_str(),
            r"\\visutex-test-host.invalid\freigabe\bild.png",
            "//visutex-test-host.invalid/freigabe/bild.png",
        ] {
            assert_eq!(
                docx_project_image(&root, refused, "").err(),
                Some(DocxImageSkip::Outside),
                "{refused}"
            );
        }
        // Suchordner außerhalb des Projekts werden nicht benutzt
        assert!(matches!(
            docx_project_image(&root, "draussen", "\\graphicspath{{../}}"),
            Ok(None)
        ));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn many_images_with_the_same_name_get_distinct_files_quickly() {
        let root = std::env::temp_dir().join(format!("visutex-images-many-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut paths = std::collections::HashSet::new();
        for index in 0..60u32 {
            let bytes = format!("Inhalt {index}").into_bytes();
            let path = store(&root, "image1", "png", &bytes).expect("gespeichert");
            assert!(paths.insert(path.clone()), "{path}");
            // gleicher Inhalt → gleiche Datei
            assert_eq!(store(&root, "image1", "png", &bytes).expect("wieder"), path);
        }
        assert!(paths.contains("Abbildungen/image1.png"));
        assert!(paths.contains("Abbildungen/image1-7.png"));
        let hashed = format!("Abbildungen/image1-{}.png", content_hash(b"Inhalt 8"));
        assert!(paths.contains(&hashed), "{hashed}");
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Bild für den Folien-Editor: als data:-URL (PNG/JPEG/SVG bleiben erhalten,
/// GIF/WebP/BMP/TIFF werden zu PNG, PDF wird mit der ersten Seite gerastert).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideImage {
    pub src: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

pub fn slide_image(source: &Path) -> Result<SlideImage, String> {
    let bytes = std::fs::read(source).map_err(|error| {
        format!(
            "Bild „{}“ konnte nicht gelesen werden: {error}",
            source.display()
        )
    })?;
    let extension = source
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(extension.as_str(), "png" | "jpg" | "jpeg")
        && image::load_from_memory(&bytes).is_err()
    {
        return Err(format!("Das Bild „{}“ ist beschädigt.", source.display()));
    }
    let (mime, data) = match extension.as_str() {
        "png" => ("image/png", bytes),
        "jpg" | "jpeg" => ("image/jpeg", bytes),
        "svg" => {
            // Prüfen, ob die SVG auch für LaTeX (PDF) umwandelbar ist.
            svg_to_pdf(&bytes)?;
            let (width, height) = svg_size(&bytes);
            return Ok(SlideImage {
                src: format!(
                    "data:image/svg+xml;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&bytes)
                ),
                width,
                height,
            });
        }
        "gif" | "webp" | "bmp" | "tif" | "tiff" => ("image/png", to_png(&bytes)?),
        "pdf" => {
            // Vektorgrafik statt Rasterbild (Größe wie bisher: 3 Pixel je Punkt)
            let stored = crate::pdf::load(bytes)?;
            let view =
                crate::pdf::page_view(&stored, 0).ok_or("Die PDF-Grafik hat keine Seite.")?;
            let svg = crate::pdf::render_page_svg(&stored, 0)?;
            let svg = crate::pdf::stack_svg(&[(svg, view)], 3.0);
            return Ok(SlideImage {
                src: crate::pdf::svg_data_url(&svg),
                width: Some((view.width * 3.0).round() as u32),
                height: Some((view.height * 3.0).round() as u32),
            });
        }
        "eps" | "ps" => {
            return Err(
                "EPS-Grafiken werden nicht unterstützt – bitte als PDF oder SVG exportieren."
                    .into(),
            )
        }
        other => return Err(format!("Das Bildformat „{other}“ wird nicht unterstützt.")),
    };
    let (width, height) = dimensions(&data);
    Ok(SlideImage {
        src: format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&data)
        ),
        width,
        height,
    })
}

fn svg_size(svg: &[u8]) -> (Option<u32>, Option<u32>) {
    crate::core::svg::size(svg)
}

// ------------------------------------------------------------------ Word-Export

/// Höchstgröße einer Bilddatei für den Word-Export.
const MAX_EXPORT_IMAGE: u64 = 64 * 1024 * 1024;
/// EMU je Pixel bei 96 dpi (Word-Maß)
const EMU_PER_PIXEL: u64 = 9_525;
/// EMU je PostScript-Punkt
const EMU_PER_POINT: f32 = 12_700.0;

/// Bilddaten für Word: PNG/JPEG/GIF/BMP/TIFF unverändert, WebP → PNG, PDF-Grafik → PNG (erste
/// Seite). `None`: nicht lesbar oder kein unterstütztes Format.
pub fn docx_image(extension: &str, bytes: Vec<u8>) -> Option<crate::core::docx::LoadedImage> {
    let extension = extension.to_ascii_lowercase();
    let raster = |extension: &str, bytes: Vec<u8>| {
        let (width, height) = match dimensions(&bytes) {
            (Some(width), Some(height)) => (width, height),
            _ => return None,
        };
        Some(crate::core::docx::LoadedImage {
            bytes,
            extension: extension.to_string(),
            width_emu: u64::from(width) * EMU_PER_PIXEL,
            height_emu: u64::from(height) * EMU_PER_PIXEL,
        })
    };
    match extension.as_str() {
        "png" | "gif" | "bmp" => raster(&extension, bytes),
        "jpg" | "jpeg" => raster("jpeg", bytes),
        "tif" | "tiff" => raster("tiff", bytes),
        "webp" => raster("png", to_png(&bytes).ok()?),
        "pdf" => {
            let stored = crate::pdf::load(bytes).ok()?;
            let view = crate::pdf::page_view(&stored, 0)?;
            let (png, _, _) = crate::pdf::render_region_png(&stored, 0, view, 3.0).ok()?;
            Some(crate::core::docx::LoadedImage {
                bytes: png,
                extension: "png".into(),
                width_emu: (view.width * EMU_PER_POINT) as u64,
                height_emu: (view.height * EMU_PER_POINT) as u64,
            })
        }
        _ => None,
    }
}

/// Warum ein Projektbild nicht in die Word-Datei kam (für die Hinweise nach dem Export).
#[derive(Clone, Debug, PartialEq)]
pub enum DocxImageSkip {
    /// Pfad zeigt aus dem Projektordner heraus (absolut, `..`, Netzpfad, Verknüpfung nach außen)
    Outside,
    /// größer als [`MAX_EXPORT_IMAGE`]
    TooLarge,
}

/// Projektbild für den Word-Export: nur Dateien **innerhalb** des Projektordners (auch nach
/// Auflösen von Verknüpfungen) und höchstens [`MAX_EXPORT_IMAGE`] groß; die Größe wird vor dem
/// Lesen geprüft. Absolute Pfade, `..` und Netzpfade (`\\rechner\…`) werden abgelehnt, **ohne**
/// das Dateisystem zu berühren. `Ok(None)`: nicht gefunden bzw. nicht lesbar.
pub fn docx_project_image(
    root: &Path,
    latex_path: &str,
    preamble: &str,
) -> Result<Option<crate::core::docx::LoadedImage>, DocxImageSkip> {
    use crate::core::settings::is_safe_relative_path;
    let path = latex_path.trim().trim_matches('"');
    if path.is_empty() {
        return Ok(None);
    }
    if !is_safe_relative_path(path) {
        return Err(DocxImageSkip::Outside);
    }
    // nur Suchordner aus \graphicspath, die im Projektordner liegen
    let search: Vec<String> = crate::files::graphics_paths(preamble)
        .into_iter()
        .filter(|folder| {
            let folder = folder.replace('\\', "/");
            let folder = folder.trim_start_matches("./");
            folder.is_empty() || is_safe_relative_path(folder)
        })
        .collect();
    let Some(found) = crate::files::resolve_graphic(root, path, &search) else {
        return Ok(None);
    };
    let (Ok(found), Ok(root)) = (found.canonicalize(), root.canonicalize()) else {
        return Ok(None);
    };
    if !found.starts_with(&root) {
        return Err(DocxImageSkip::Outside);
    }
    let Ok(metadata) = std::fs::metadata(&found) else {
        return Ok(None);
    };
    if metadata.len() > MAX_EXPORT_IMAGE {
        return Err(DocxImageSkip::TooLarge);
    }
    let Some(extension) = found
        .extension()
        .map(|extension| extension.to_string_lossy().to_string())
    else {
        return Ok(None);
    };
    Ok(std::fs::read(&found)
        .ok()
        .and_then(|bytes| docx_image(&extension, bytes)))
}
