//! Vorschau-Bilder für den visuellen Modus.
//!
//! - Roh-LaTeX-Blöcke (Tabellen mit eigenen Befehlen, Titelseiten, Abbildungen
//!   mit mehreren Bildern, eigene Umgebungen …) werden mit der Präambel des
//!   Dokuments in **einem** Lauf kompiliert; jeder Block beginnt auf einer neuen
//!   Seite, die Seitenzuordnung steht in der .aux-Datei. Die Seiten werden auf
//!   den Inhalt zugeschnitten und als **SVG** (Vektorgrafik, data:-URL) geliefert.
//! - Projektbilder werden wie in LaTeX aufgelöst (Unterordner, `\graphicspath`,
//!   Dateinamen ohne Endung); PDF-Grafiken werden als SVG gerendert.

use crate::compile::{compile, CompileRequest};
use crate::texbundle::BundleConfig;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Höchstens so viele Blöcke je Anfrage.
const MAX_BLOCKS: usize = 80;
/// Höchstens so viele Seiten je Block.
const MAX_PAGES: usize = 3;
/// Ausgabegröße der Vorschau-SVG: Pixel je PostScript-Punkt (wie früher die 144-dpi-PNGs –
/// das Frontend zeigt sie mit `zoom: 0.6667` in Originalgröße).
const SCALE: f32 = 2.0;

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BlockPreview {
    /// SVG als data:-URL
    pub image: Option<String>,
    pub error: Option<String>,
    /// Ganzseitiger Block (`titlepage`): Bild ist die ganze Seite samt Rändern, nicht beschnitten.
    pub full_page: bool,
}

/// Füllt der Block eine eigene Seite (Titelseite)? Kommentarzeilen davor zählen nicht.
pub fn is_full_page_block(latex: &str) -> bool {
    latex
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('%'))
        .is_some_and(|line| line.starts_with("\\begin{titlepage}"))
}

/// Präambel bis vor `\begin{document}`.
fn preamble_only(preamble: &str) -> &str {
    match preamble.find("\\begin{document}") {
        Some(index) => &preamble[..index],
        None => preamble,
    }
}

fn batch_document(preamble: &str, blocks: &[&str]) -> String {
    let mut document = String::with_capacity(preamble.len() + 4096);
    document.push_str(preamble_only(preamble).trim_end());
    // Absolute Seitennummer (unabhängig von \pagenumbering) je Block in die .aux schreiben.
    document.push_str(
        "\n\\makeatletter\n\\newcount\\visutex@abspage\n\\AddToHook{shipout/before}{\\global\\advance\\visutex@abspage\\@ne}\n\\newcommand\\visutexblock[1]{\\clearpage\\write\\@auxout{\\string\\visutexblockpage{#1}{\\the\\visutex@abspage}}}\n\\makeatother\n\\begin{document}\n\\pagestyle{empty}\n",
    );
    for (index, block) in blocks.iter().enumerate() {
        document.push_str(&format!("\\visutexblock{{{index}}}\n{block}\n"));
    }
    document.push_str("\\clearpage\n\\end{document}\n");
    document
}

/// `\visutexblockpage{N}{P}` aus der .aux-Datei → Block N beginnt auf Seite P (1-basiert).
fn block_pages(aux: &str) -> HashMap<usize, usize> {
    let mut pages = HashMap::new();
    for line in aux.lines() {
        let Some(rest) = line.trim().strip_prefix("\\visutexblockpage{") else {
            continue;
        };
        let mut parts = rest.split(['{', '}']).filter(|part| !part.is_empty());
        if let (Some(block), Some(page)) = (parts.next(), parts.next()) {
            if let (Ok(block), Ok(page)) = (block.parse(), page.parse()) {
                pages.insert(block, page);
            }
        }
    }
    pages
}

/// Seiten eines Blocks auf den Inhalt zuschneiden (mit etwas Rand) und als **eine** SVG
/// untereinandersetzen – Vektorgrafik, im Editor in jeder Vergrößerung scharf.
fn crop_and_stack(stored: &crate::pdf::StoredPdf, pages: &[usize]) -> Result<String, String> {
    let mut parts = Vec::new();
    for &page in pages {
        // 4 pt Rand (entspricht den bisherigen 8 Pixeln bei 144 dpi)
        if let Some(view) = crate::pdf::content_view(stored, page, 4.0)? {
            parts.push((crate::pdf::render_page_svg(stored, page)?, view));
        }
    }
    if parts.is_empty() {
        return Err("Der Block erzeugt keine sichtbare Ausgabe.".into());
    }
    Ok(crate::pdf::stack_svg(&parts, SCALE))
}

/// Ganze Seite als SVG (Titelseiten, PDF-Grafiken).
fn full_page_svg(
    stored: &crate::pdf::StoredPdf,
    page: usize,
    scale: f32,
) -> Result<String, String> {
    let view = crate::pdf::page_view(stored, page).ok_or("Die Seite existiert nicht.")?;
    let svg = crate::pdf::render_page_svg(stored, page)?;
    Ok(crate::pdf::stack_svg(&[(svg, view)], scale))
}

fn data_url(svg: &str) -> String {
    crate::pdf::svg_data_url(svg)
}

/// Kompiliert Blöcke und liefert pro Block ein Bild oder einen Fehler.
fn compile_blocks(
    preamble: &str,
    blocks: &[&str],
    root: Option<&Path>,
    search_paths: &[PathBuf],
    bundle: &BundleConfig,
) -> Result<Vec<BlockPreview>, String> {
    let latex = batch_document(preamble, blocks);
    let latex = format!("{}{latex}", crate::fonts::hint_prefix(&latex));
    let output = compile(
        CompileRequest {
            latex,
            project_root: root.map(Path::to_path_buf),
            extra_search_paths: search_paths.to_vec(),
        },
        bundle,
        &mut |_| {},
    )
    .map_err(|failure| failure.message)?;
    let stored = crate::pdf::load(output.pdf)?;
    let starts = block_pages(&output.aux);
    let total = stored.pages.len();
    let mut previews = Vec::with_capacity(blocks.len());
    for index in 0..blocks.len() {
        let Some(&start) = starts.get(&index) else {
            previews.push(BlockPreview {
                image: None,
                error: Some("Keine Ausgabe für diesen Block.".into()),
                full_page: false,
            });
            continue;
        };
        // Ende: Seite vor dem nächsten Block (bzw. letzte Seite)
        let next = (index + 1..blocks.len())
            .find_map(|other| starts.get(&other).copied())
            .unwrap_or(total + 1);
        let end = next.saturating_sub(1).max(start).min(total);
        if is_full_page_block(blocks[index]) {
            // Titelseite: ganze Seite unbeschnitten, damit sie im Editor genau auf dem Blatt liegt
            let svg = full_page_svg(&stored, start - 1, SCALE)?;
            previews.push(BlockPreview {
                image: Some(data_url(&svg)),
                error: None,
                full_page: true,
            });
            continue;
        }
        let pages: Vec<usize> = (start..=end.min(start + MAX_PAGES - 1))
            .map(|page| page - 1)
            .collect();
        previews.push(match crop_and_stack(&stored, &pages) {
            Ok(svg) => BlockPreview {
                image: Some(data_url(&svg)),
                error: None,
                full_page: false,
            },
            Err(error) => BlockPreview {
                image: None,
                error: Some(error),
                full_page: false,
            },
        });
    }
    Ok(previews)
}

/// Vorschauen für Roh-LaTeX-Blöcke. Scheitert der gemeinsame Lauf, wird jeder
/// Block einzeln kompiliert (Fehler werden dem richtigen Block zugeordnet).
pub fn render_blocks(
    preamble: &str,
    blocks: &[String],
    root: Option<&Path>,
    search_paths: &[PathBuf],
    bundle: &BundleConfig,
) -> Vec<BlockPreview> {
    let blocks: Vec<&str> = blocks.iter().take(MAX_BLOCKS).map(String::as_str).collect();
    if blocks.is_empty() {
        return Vec::new();
    }
    match compile_blocks(preamble, &blocks, root, search_paths, bundle) {
        Ok(previews) => previews,
        Err(_) if blocks.len() > 1 => blocks
            .iter()
            .map(
                |block| match compile_blocks(preamble, &[block], root, search_paths, bundle) {
                    Ok(mut single) => single.pop().unwrap_or_default(),
                    Err(error) => BlockPreview {
                        image: None,
                        error: Some(error),
                        full_page: false,
                    },
                },
            )
            .collect(),
        Err(error) => vec![BlockPreview {
            image: None,
            error: Some(error),
            full_page: false,
        }],
    }
}

/// Gesetzter Block als Rasterbild (Export nach Word).
pub struct BlockImage {
    pub png: Vec<u8>,
    /// Größe in PostScript-Punkten
    pub width_pt: f32,
    pub height_pt: f32,
}

/// Pixel je Punkt für Rasterbilder im Word-Export (216 dpi: scharf im Druck, Datei klein genug).
const PNG_SCALE: f32 = 3.0;

fn compile_blocks_png(
    preamble: &str,
    blocks: &[&str],
    root: Option<&Path>,
    search_paths: &[PathBuf],
    bundle: &BundleConfig,
) -> Result<Vec<Option<BlockImage>>, String> {
    let latex = batch_document(preamble, blocks);
    let latex = format!("{}{latex}", crate::fonts::hint_prefix(&latex));
    let output = compile(
        CompileRequest {
            latex,
            project_root: root.map(Path::to_path_buf),
            extra_search_paths: search_paths.to_vec(),
        },
        bundle,
        &mut |_| {},
    )
    .map_err(|failure| failure.message)?;
    let stored = crate::pdf::load(output.pdf)?;
    let starts = block_pages(&output.aux);
    let mut images = Vec::with_capacity(blocks.len());
    for (index, block) in blocks.iter().enumerate() {
        let image = starts.get(&index).and_then(|&start| {
            let page = start.checked_sub(1)?;
            let view = if is_full_page_block(block) {
                crate::pdf::page_view(&stored, page)?
            } else {
                crate::pdf::content_view(&stored, page, 4.0)
                    .ok()
                    .flatten()?
            };
            let (png, _, _) = crate::pdf::render_region_png(&stored, page, view, PNG_SCALE).ok()?;
            Some(BlockImage {
                png,
                width_pt: view.width,
                height_pt: view.height,
            })
        });
        images.push(image);
    }
    Ok(images)
}

/// Gesamtzeit für das Setzen der Blöcke beim Word-Export; danach werden fehlerhafte Gruppen nicht
/// weiter aufgeteilt (die Blöcke kommen als LaTeX-Code in die Word-Datei, mit Hinweis).
const PNG_TIME_BUDGET: std::time::Duration = std::time::Duration::from_secs(180);

/// LaTeX-Blöcke als PNG setzen (erste Seite je Block, auf den Inhalt zugeschnitten); `None` =
/// nicht setzbar. Scheitert ein gemeinsamer Lauf, wird die Gruppe **halbiert** (statt jeden Block
/// einzeln zu setzen): ein fehlerhafter Block unter 80 kostet so etwa 14 statt 80 Läufe. Nach
/// [`PNG_TIME_BUDGET`] wird nicht weiter geteilt. `progress(fertig, gesamt)` meldet den Stand.
pub fn render_blocks_png(
    preamble: &str,
    blocks: &[String],
    root: Option<&Path>,
    search_paths: &[PathBuf],
    bundle: &BundleConfig,
    progress: &mut dyn FnMut(usize, usize),
    cancelled: &dyn Fn() -> bool,
) -> Vec<Option<BlockImage>> {
    let started = std::time::Instant::now();
    let mut compile = |chunk: &[&str]| {
        // Abgebrochen: nichts mehr setzen (die laufende Gruppe wird noch fertig)
        if cancelled() {
            return Err("Abgebrochen".to_string());
        }
        if started.elapsed() > PNG_TIME_BUDGET {
            return Err("Zeitgrenze".to_string());
        }
        compile_blocks_png(preamble, chunk, root, search_paths, bundle)
    };
    render_in_halves(blocks, &mut compile, progress)
}

/// Blöcke in Gruppen zu `MAX_BLOCKS` setzen; fehlgeschlagene Gruppen halbieren, bis die
/// fehlerhaften Blöcke einzeln feststehen (oder `compile` wegen der Zeitgrenze aufgibt).
fn render_in_halves<T>(
    blocks: &[String],
    compile: &mut dyn FnMut(&[&str]) -> Result<Vec<Option<T>>, String>,
    progress: &mut dyn FnMut(usize, usize),
) -> Vec<Option<T>> {
    fn run<T>(
        chunk: &[&str],
        compile: &mut dyn FnMut(&[&str]) -> Result<Vec<Option<T>>, String>,
        done: &mut usize,
        total: usize,
        progress: &mut dyn FnMut(usize, usize),
        out: &mut Vec<Option<T>>,
    ) {
        match compile(chunk) {
            Ok(images) if images.len() == chunk.len() => {
                out.extend(images);
                *done += chunk.len();
                progress(*done, total);
            }
            Ok(_) | Err(_) if chunk.len() > 1 => {
                let (left, right) = chunk.split_at(chunk.len() / 2);
                run(left, compile, done, total, progress, out);
                run(right, compile, done, total, progress, out);
            }
            _ => {
                out.push(None);
                *done += 1;
                progress(*done, total);
            }
        }
    }
    let total = blocks.len();
    let mut out = Vec::with_capacity(total);
    let mut done = 0;
    progress(0, total);
    for chunk in blocks.chunks(MAX_BLOCKS) {
        let chunk: Vec<&str> = chunk.iter().map(String::as_str).collect();
        run(&chunk, compile, &mut done, total, progress, &mut out);
    }
    out
}

// ------------------------------------------------------------------ Bilder

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedImage {
    /// Gefundene Datei (absolut), für das Asset-Protokoll.
    pub file: Option<String>,
    /// Pfad relativ zum Projektordner (falls darin)
    pub relative: Option<String>,
    /// Gerenderte Vorschau (PDF-Grafiken bzw. Dateien außerhalb des Projektordners)
    pub data_url: Option<String>,
    /// image | pdf | eps | missing
    pub kind: String,
}

type PdfCache = Mutex<HashMap<(PathBuf, u64), String>>;

fn pdf_cache() -> &'static PdfCache {
    static CACHE: std::sync::OnceLock<PdfCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn modified_stamp(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

/// Erste Seite einer PDF-Grafik als SVG (zwischengespeichert; gelesen mit Größengrenze).
fn pdf_preview(path: &Path) -> Result<String, String> {
    let key = (path.to_path_buf(), modified_stamp(path));
    if let Some(cached) = pdf_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&key)
    {
        return Ok(cached.clone());
    }
    let bytes = crate::pathguard::read_limited(path, MAX_PREVIEW_PDF)?;
    let stored = crate::pdf::load(bytes)?;
    let page = stored
        .pages
        .first()
        .ok_or("Die PDF-Grafik hat keine Seite.")?;
    // höchstens ca. 1600 Pixel breit
    let scale = (1600.0 / page.width.max(1.0)).clamp(0.5, 3.0);
    let svg = full_page_svg(&stored, 0, scale)?;
    let url = data_url(&svg);
    let mut cache = pdf_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // Grenze nach Anzahl und Größe (SVGs großer PDF-Grafiken können einige MB groß sein)
    let bytes: usize = cache.values().map(String::len).sum();
    if cache.len() >= 64 || bytes + url.len() > 32 * 1024 * 1024 {
        cache.clear();
    }
    cache.insert(key, url.clone());
    Ok(url)
}

/// Größte Bilddatei außerhalb des Projektordners, die als `data:`-URL angezeigt wird.
const MAX_PREVIEW_IMAGE: u64 = 32 * 1024 * 1024;
/// Größte PDF-Grafik, deren erste Seite als Vorschau gerendert wird.
const MAX_PREVIEW_PDF: u64 = 100 * 1024 * 1024;

/// Bild wie LaTeX auflösen (für die Anzeige im Editor). Netz- und Gerätepfade aus dem Dokument
/// werden nie angefasst (`crate::pathguard`); ob die Datei im Projektordner liegt, entscheidet
/// `canonicalize` (nicht der Text des Pfads). Gelesen wird nur mit Größengrenze.
pub fn resolve_image(root: &Path, path: &str, preamble: &str) -> ResolvedImage {
    let search = crate::files::graphics_paths(preamble);
    let Some(found) = crate::files::resolve_graphic(root, path, &search) else {
        return ResolvedImage {
            kind: "missing".into(),
            ..Default::default()
        };
    };
    let extension = found
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    // im Projektordner: bereinigter Pfad unterhalb des (nicht kanonischen) Projektordners, damit
    // die Freigabe für das Asset-Protokoll zum angefragten Pfad passt
    let inside = crate::pathguard::relative_inside(root, &found);
    let relative = inside
        .as_ref()
        .map(|relative| relative.to_string_lossy().replace('\\', "/"));
    let found = match &inside {
        Some(relative) => root.join(relative),
        None => found,
    };
    let file = Some(found.display().to_string());
    match extension.as_str() {
        "pdf" => ResolvedImage {
            data_url: pdf_preview(&found).ok(),
            file,
            relative,
            kind: "pdf".into(),
        },
        "eps" | "ps" => ResolvedImage {
            file,
            relative,
            kind: "eps".into(),
            ..Default::default()
        },
        _ => {
            // Außerhalb des Projektordners (z. B. ../abbildungen) erlaubt das
            // Asset-Protokoll keinen Zugriff → als data:-URL liefern.
            let data_url = if relative.is_none() {
                crate::pathguard::read_limited(&found, MAX_PREVIEW_IMAGE)
                    .ok()
                    .map(|bytes| {
                        use base64::Engine;
                        let mime = if extension == "png" {
                            "image/png"
                        } else {
                            "image/jpeg"
                        };
                        format!(
                            "data:{mime};base64,{}",
                            base64::engine::general_purpose::STANDARD.encode(bytes)
                        )
                    })
            } else {
                None
            };
            ResolvedImage {
                file,
                relative,
                data_url,
                kind: "image".into(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_full_page_blocks() {
        assert!(is_full_page_block(
            "% Titelseite\n\\begin{titlepage}\nx\n\\end{titlepage}"
        ));
        assert!(!is_full_page_block("\\begin{tabular}{l}x\\end{tabular}"));
    }

    #[test]
    fn reads_block_pages_from_aux() {
        let aux = "\\relax\n\\visutexblockpage{0}{1}\n\\visutexblockpage{1}{2}\n\\visutexblockpage{2}{4}\n";
        let pages = block_pages(aux);
        assert_eq!(pages.get(&0), Some(&1));
        assert_eq!(pages.get(&2), Some(&4));
        let document = batch_document(
            "\\documentclass{article}\n\\begin{document}\nalt",
            &["A", "B"],
        );
        assert!(document.starts_with("\\documentclass{article}\n\\makeatletter"));
        assert!(!document.contains("alt"));
        assert!(document.contains("\\visutexblock{1}\nB\n"));
    }

    #[test]
    fn failing_groups_are_halved_not_split_into_single_runs() {
        let blocks: Vec<String> = (0..80)
            .map(|index| {
                if index == 37 {
                    "FEHLER".to_string()
                } else {
                    format!("b{index}")
                }
            })
            .collect();
        let mut runs = 0;
        let mut compile = |chunk: &[&str]| {
            runs += 1;
            if chunk.contains(&"FEHLER") {
                Err("Fehler".to_string())
            } else {
                Ok(chunk.iter().map(|block| Some(block.to_string())).collect())
            }
        };
        let mut steps = Vec::new();
        let images = render_in_halves(&blocks, &mut compile, &mut |done, total| {
            steps.push((done, total))
        });
        assert_eq!(images.len(), 80);
        assert!(images[37].is_none());
        assert_eq!(images[36].as_deref(), Some("b36"));
        assert_eq!(images[38].as_deref(), Some("b38"));
        assert_eq!(images.iter().filter(|image| image.is_none()).count(), 1);
        assert!(runs <= 16, "{runs} Läufe");
        assert_eq!(steps.first(), Some(&(0, 80)));
        assert_eq!(steps.last(), Some(&(80, 80)));
    }

    #[test]
    fn resolves_images_like_latex() {
        let root = std::env::temp_dir().join(format!("visutex-preview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Pictures Nelprof")).unwrap();
        std::fs::create_dir_all(root.join("abb")).unwrap();
        std::fs::write(root.join("Pictures Nelprof/RE_Gain.png"), b"png").unwrap();
        std::fs::write(root.join("abb/logo.jpg"), b"jpg").unwrap();
        let direct = resolve_image(&root, "Pictures Nelprof/RE_Gain.png", "");
        assert_eq!(direct.kind, "image");
        assert_eq!(
            direct.relative.as_deref(),
            Some("Pictures Nelprof/RE_Gain.png")
        );
        let via_path = resolve_image(&root, "logo", "\\graphicspath{{abb/}}");
        assert_eq!(via_path.relative.as_deref(), Some("abb/logo.jpg"));
        assert_eq!(resolve_image(&root, "fehlt", "").kind, "missing");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Nachprüfung R2.2 M3: Netzpfade nie anfassen, „im Projekt“ erst nach `canonicalize`,
    /// absolute lokale Pfade weiter anzeigen, Lesen mit Größengrenze.
    #[test]
    fn image_paths_from_foreign_documents_are_guarded() {
        let base = std::env::temp_dir().join(format!("visutex-preview-m3-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("projekt");
        std::fs::create_dir_all(root.join("abb")).expect("Ordner");
        std::fs::write(root.join("abb").join("innen.png"), b"png").expect("schreiben");
        std::fs::write(base.join("aussen.png"), b"aussen").expect("schreiben");
        // Netzpfade (direkt und als Suchordner): nicht gefunden, ohne Zugriff
        for path in [
            r"\\visutex-test-host.invalid\freigabe\bild.png",
            "//visutex-test-host.invalid/freigabe/bild.png",
            r"\\?\UNC\visutex-test-host.invalid\freigabe\bild.png",
        ] {
            assert_eq!(resolve_image(&root, path, "").kind, "missing", "{path}");
        }
        let unc_search = resolve_image(
            &root,
            "bild",
            r"\graphicspath{{//visutex-test-host.invalid/freigabe/}}",
        );
        assert_eq!(unc_search.kind, "missing");
        // textlich im Projekt, tatsächlich außerhalb: nicht als Projektdatei (keine Freigabe),
        // aber als data:-URL angezeigt
        let escaped = resolve_image(&root, "abb/../../aussen.png", "");
        assert_eq!(escaped.kind, "image");
        assert_eq!(escaped.relative, None);
        assert!(escaped
            .data_url
            .as_deref()
            .is_some_and(|url| url.starts_with("data:image/png;base64,")));
        // absoluter lokaler Pfad (eigenes Dokument) wird weiter angezeigt
        let absolute = base.join("aussen.png").display().to_string();
        let shown = resolve_image(&root, &absolute, "");
        assert_eq!(shown.kind, "image");
        assert!(shown.data_url.is_some());
        // im Projekt über `..` im Pfad: bereinigter relativer Pfad, Datei unterhalb des Projektordners
        let inside = resolve_image(&root, "abb/../abb/innen.png", "");
        assert_eq!(inside.relative.as_deref(), Some("abb/innen.png"));
        assert_eq!(
            inside.file.as_deref(),
            Some(
                root.join("abb")
                    .join("innen.png")
                    .display()
                    .to_string()
                    .as_str()
            )
        );
        assert_eq!(inside.data_url, None);
        let _ = std::fs::remove_dir_all(&base);
    }
}
