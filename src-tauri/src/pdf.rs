//! PDF-Vorschau in reinem Rust (`hayro`): Seiten werden als PNG gerendert, das
//! Frontend zeigt nur Bilder an (kein PDF-Viewer im WebView nötig, kein
//! Größenlimit von data:-URLs, funktioniert auch unter WebKitGTK).

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// Höchstens so viele PDFs bleiben **je Fenster** im Speicher (älteste werden verworfen). Je PDF
/// liegen Bytes, geparste Struktur und SyncTeX-Daten im RAM – bei einer Abschlussarbeit schnell
/// 10–30 MB. Drei reichen: aktuelles Dokument, vorheriger Stand (noch angezeigt) und Folien/Export.
/// Je Fenster, damit zwei Fenster, die abwechselnd kompilieren, sich nicht verdrängen.
const MAX_DOCUMENTS: usize = 3;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageSize {
    /// Breite/Höhe in PostScript-Punkten (1/72 Zoll).
    pub width: f32,
    pub height: f32,
}

pub struct StoredPdf {
    pub bytes: Arc<Vec<u8>>,
    pdf: Pdf,
    pub pages: Vec<PageSize>,
    /// Zuordnung PDF ↔ Quelltext (nur beim Kompilieren des Dokuments)
    pub synctex: Option<crate::core::synctex::SyncTex>,
}

#[derive(Default)]
pub struct PdfStore {
    /// (Kennung, Fenster, PDF) – älteste zuerst
    documents: Mutex<VecDeque<(u64, String, Arc<StoredPdf>)>>,
    next_id: Mutex<u64>,
}

pub fn load(bytes: Vec<u8>) -> Result<StoredPdf, String> {
    load_with(bytes, |error| {
        format!("Das erzeugte PDF konnte nicht gelesen werden: {error:?}")
    })
}

/// Lädt ein **fremdes** PDF (kommentiertes PDF, R2.3) mit passender Fehlermeldung.
pub fn load_foreign(bytes: Vec<u8>) -> Result<StoredPdf, String> {
    load_with(bytes, crate::core::pdf_notes::unreadable_message)
}

impl StoredPdf {
    /// Das geparste PDF (z. B. für die Notizen, ohne es ein zweites Mal zu laden – Review M6 N4).
    pub fn document(&self) -> &Pdf {
        &self.pdf
    }
}

fn load_with(
    bytes: Vec<u8>,
    message: impl FnOnce(hayro::hayro_syntax::LoadPdfError) -> String,
) -> Result<StoredPdf, String> {
    let bytes = Arc::new(bytes);
    let pdf = Pdf::new(bytes.clone()).map_err(message)?;
    let pages = pdf
        .pages()
        .iter()
        .map(|page| {
            let (width, height) = page.render_dimensions();
            PageSize { width, height }
        })
        .collect();
    Ok(StoredPdf {
        bytes,
        pdf,
        pages,
        synctex: None,
    })
}

impl PdfStore {
    /// PDF des Fensters `window` ablegen; verdrängt nur ältere PDFs desselben Fensters.
    pub fn insert(&self, window: &str, stored: StoredPdf) -> (u64, Vec<PageSize>) {
        let pages = stored.pages.clone();
        let id = {
            let mut next = self.next_id.lock().unwrap_or_else(|p| p.into_inner());
            *next += 1;
            *next
        };
        let mut documents = self.documents.lock().unwrap_or_else(|p| p.into_inner());
        documents.push_back((id, window.to_string(), Arc::new(stored)));
        while documents
            .iter()
            .filter(|(_, owner, _)| owner == window)
            .count()
            > MAX_DOCUMENTS
        {
            match documents.iter().position(|(_, owner, _)| owner == window) {
                Some(oldest) => {
                    documents.remove(oldest);
                }
                None => break,
            }
        }
        (id, pages)
    }

    pub fn get(&self, id: u64) -> Result<Arc<StoredPdf>, String> {
        self.documents
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|(known, _, _)| *known == id)
            .map(|(_, _, stored)| stored.clone())
            .ok_or_else(|| "Das PDF ist nicht mehr verfügbar – bitte erneut kompilieren.".into())
    }

    /// Alle PDFs eines geschlossenen Fensters freigeben.
    pub fn remove_window(&self, window: &str) {
        self.documents
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|(_, owner, _)| owner != window);
    }
}

/// Schriftname ohne Teilmengen-Kennung (`ABCDEF+LMRoman10-Regular` → `LMRoman10-Regular`); die
/// Kennung wechselt mit dem Glyphenumfang des ganzen Dokuments, nicht mit dieser Seite.
fn base_font_name(name: &str) -> &str {
    match name.split_once('+') {
        Some((tag, rest)) if tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_uppercase()) => rest,
        _ => name,
    }
}

/// Ressourcen-Arten außer Schriften, deren Objekte in den Fingerabdruck eingehen.
const RESOURCE_KINDS: &[&[u8]] = &[
    b"XObject",
    b"ExtGState",
    b"Shading",
    b"Pattern",
    b"ColorSpace",
    b"Properties",
];

/// Hasht die Ressourcen `resources` (Schriftnamen ohne Teilmengen-Kennung; Bilder, Formulare,
/// Grafikzustände, Schattierungen, Muster, Farbräume mit Inhalt). Formulare und Muster werden
/// mit ihren eigenen Ressourcen verfolgt (Tiefe ≤ 4); Objekt-Prüfsummen werden je PDF nur einmal
/// berechnet (`cache`, Schlüssel = Objektnummer) – Review N9.
fn hash_resources(
    hasher: &mut sha2::Sha256,
    resources: &hayro::hayro_syntax::object::Dict<'_>,
    depth: u8,
    cache: &mut std::collections::HashMap<String, Vec<u8>>,
) {
    use hayro::hayro_syntax::object::{Dict, Name, Stream};
    use sha2::{Digest, Sha256};
    if let Some(fonts) = resources.get::<Dict<'_>>(b"Font") {
        let mut entries: Vec<(String, String)> = fonts
            .keys()
            .map(|key| {
                let base = fonts
                    .get::<Dict<'_>>(&key)
                    .and_then(|font| font.get::<Name<'_>>(b"BaseFont"))
                    .map(|name| base_font_name(name.as_str()).to_string())
                    .unwrap_or_default();
                (key.as_str().to_string(), base)
            })
            .collect();
        entries.sort();
        for (key, base) in entries {
            sha2::Digest::update(hasher, format!("F|{key}|{base}\n").as_bytes());
        }
    }
    for kind in RESOURCE_KINDS {
        let Some(group) = resources.get::<Dict<'_>>(kind) else {
            continue;
        };
        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        for key in group.keys() {
            let cache_key = group
                .get_ref(&key)
                .map(|reference| format!("{reference:?}"));
            if let Some(known) = cache_key.as_ref().and_then(|ck| cache.get(ck)) {
                entries.push((key.as_str().to_string(), known.clone()));
                continue;
            }
            let mut inner = Sha256::new();
            if let Some(stream) = group.get::<Stream<'_>>(&key) {
                inner.update(stream.dict().data());
                inner.update(stream.raw_data().as_ref());
                if depth < 4 {
                    if let Some(nested) = stream.dict().get::<Dict<'_>>(b"Resources") {
                        hash_resources(&mut inner, &nested, depth + 1, cache);
                    }
                }
            } else if let Some(dict) = group.get::<Dict<'_>>(&key) {
                inner.update(dict.data());
                if depth < 4 {
                    if let Some(nested) = dict.get::<Dict<'_>>(b"Resources") {
                        hash_resources(&mut inner, &nested, depth + 1, cache);
                    }
                }
            } else if let Some(name) = group.get::<Name<'_>>(&key) {
                inner.update(name.as_str().as_bytes());
            }
            let digest = inner.finalize().to_vec();
            if let Some(ck) = cache_key {
                cache.insert(ck, digest.clone());
            }
            entries.push((key.as_str().to_string(), digest));
        }
        entries.sort();
        for (key, digest) in entries {
            sha2::Digest::update(
                hasher,
                [*kind, &b"|"[..], key.as_bytes(), &b"|"[..]].concat(),
            );
            sha2::Digest::update(hasher, &digest);
        }
    }
}

/// Fingerabdruck je Seite (SHA-256, 16 Byte hex) über Seitengröße, entpackten Inhaltsstrom und
/// Ressourcen ([`hash_resources`]). Gleicher Fingerabdruck = gleicher Seiteninhalt (R3-5
/// Gleichheitsprüfung, R3-8 seitenweises Aktualisieren). Schriftdateien selbst gehen nicht ein
/// (Teilmengen ändern sich mit jeder Änderung im Dokument).
pub fn page_fingerprints(stored: &StoredPdf) -> Vec<String> {
    fingerprints_with(stored, None)
}

/// Grenzen für **fremde** PDFs (kommentiertes PDF, R2.3): entpackter Inhaltsstrom je Seite und
/// insgesamt, Anzahl der Inhaltsströme je Seite. Eine Flate-Bombe oder `/Contents [5 0 R 5 0 R …]`
/// wird so erkannt, bevor `hayro` den Strom entpackt (Review M6).
pub const FOREIGN_PAGE_CONTENT: u64 = 32 * 1024 * 1024;
pub const FOREIGN_TOTAL_CONTENT: u64 = 256 * 1024 * 1024;
const FOREIGN_STREAMS_PER_PAGE: usize = 256;

/// Höchstens so viele Seiten eines fremden PDFs bekommen einen Fingerabdruck (Größe der Antwort des
/// Kindprozesses, Review M6 M-3); weitere Seiten gelten als „passt nicht“ (Zuordnung ungefähr).
pub const FOREIGN_MAX_FINGERPRINT_PAGES: usize = 20_000;

/// Wie [`page_fingerprints`], aber für ein untrauenswürdiges PDF: Seiten über den Grenzen (oder mit
/// Filtern außer Flate) bekommen einen leeren Fingerabdruck (= „passt nicht“, Zuordnung ungefähr).
pub fn foreign_page_fingerprints(stored: &StoredPdf) -> Vec<String> {
    let mut limits = ForeignLimits {
        budget: FOREIGN_TOTAL_CONTENT,
        sizes: std::collections::HashMap::new(),
    };
    fingerprints_with(stored, Some(&mut limits))
}

/// Grenzen beim Fingerabdruck eines fremden PDFs: verbleibendes Entpack-Budget und die schon
/// gemessenen Inhaltsströme (Review M6 N2: je Objekt nur einmal entpacken).
struct ForeignLimits {
    budget: u64,
    /// Objekt → entpackte Größe (`None` = über der Grenze, nicht entpackbar, anderer Filter)
    sizes: std::collections::HashMap<hayro::hayro_syntax::object::ObjectIdentifier, Option<u64>>,
}

/// Entpackte Größe eines Inhaltsstroms, höchstens bis `limit` gezählt (ohne alles im Speicher zu halten);
/// `None` = größer als `limit`, nicht entpackbar oder anderer Filter. Zweiter Wert: tatsächlich
/// entpackte Bytes (auch bei Ablehnung – sie zählen gegen das Budget, Review M6 N2).
fn bounded_content_size(
    stream: &hayro::hayro_syntax::object::Stream<'_>,
    limit: u64,
) -> (Option<u64>, u64) {
    use hayro::hayro_syntax::Filter;
    use std::io::Read;
    let raw = stream.raw_data();
    let filters = stream.filters();
    let (size, work) = match filters.as_slice() {
        [] => (Some(raw.len() as u64), 0),
        [Filter::FlateDecode] => {
            let count = |reader: &mut dyn Read| {
                let mut counted = 0u64;
                let mut buffer = [0u8; 64 * 1024];
                let mut limited = reader.take(limit + 1);
                loop {
                    match limited.read(&mut buffer) {
                        Ok(0) => return (Some(counted), counted),
                        Ok(read) => counted += read as u64,
                        Err(_) => return (None, counted),
                    }
                }
            };
            match count(&mut flate2::read::ZlibDecoder::new(raw.as_ref())) {
                (Some(size), work) => (Some(size), work),
                (None, first) => {
                    let (size, second) =
                        count(&mut flate2::read::DeflateDecoder::new(raw.as_ref()));
                    (size, first + second)
                }
            }
        }
        _ => (None, 0),
    };
    (size.filter(|size| *size <= limit), work)
}

/// Prüft die Inhaltsströme einer fremden Seite gegen die Grenzen und zieht sie vom Gesamtbudget ab.
fn content_within_limits(
    page: &hayro::hayro_syntax::page::Page<'_>,
    limits: &mut ForeignLimits,
) -> bool {
    use hayro::hayro_syntax::object::{Array, Stream};
    let streams: Vec<Stream<'_>> = if let Some(stream) = page.raw().get::<Stream<'_>>(b"Contents") {
        vec![stream]
    } else if let Some(array) = page.raw().get::<Array<'_>>(b"Contents") {
        let streams: Vec<Stream<'_>> = array
            .iter::<Stream<'_>>()
            .take(FOREIGN_STREAMS_PER_PAGE + 1)
            .collect();
        if streams.len() > FOREIGN_STREAMS_PER_PAGE {
            return false;
        }
        streams
    } else {
        return true;
    };
    let mut page_total = 0u64;
    for stream in &streams {
        let limit = FOREIGN_PAGE_CONTENT
            .min(limits.budget)
            .saturating_sub(page_total);
        let size = match limits.sizes.get(&stream.obj_id()) {
            Some(known) => *known,
            None => {
                let (size, work) = bounded_content_size(stream, limit);
                // Entpackte Bytes zählen immer, auch wenn der Strom abgelehnt wird (N2)
                limits.budget = limits.budget.saturating_sub(work);
                limits.sizes.insert(stream.obj_id(), size);
                size
            }
        };
        match size {
            Some(size) if size <= limit => page_total += size,
            _ => return false,
        }
    }
    limits.budget = limits.budget.saturating_sub(page_total);
    true
}

fn fingerprints_with(stored: &StoredPdf, mut limits: Option<&mut ForeignLimits>) -> Vec<String> {
    use sha2::{Digest, Sha256};
    let mut cache = std::collections::HashMap::new();
    let pages = stored.pdf.pages();
    let count = if limits.is_some() {
        pages.len().min(FOREIGN_MAX_FINGERPRINT_PAGES)
    } else {
        pages.len()
    };
    pages
        .iter()
        .take(count)
        .map(|page| {
            if let Some(limits) = limits.as_deref_mut() {
                if !content_within_limits(page, limits) {
                    return String::new();
                }
            }
            let mut hasher = Sha256::new();
            let (width, height) = page.render_dimensions();
            hasher.update(width.to_bits().to_le_bytes());
            hasher.update(height.to_bits().to_le_bytes());
            if let Some(stream) = page.page_stream() {
                hasher.update((stream.len() as u64).to_le_bytes());
                hasher.update(stream);
            }
            if let Some(resources) = page
                .raw()
                .get::<hayro::hayro_syntax::object::Dict<'_>>(b"Resources")
            {
                hash_resources(&mut hasher, &resources, 0, &mut cache);
            } else {
                // geerbte Ressourcen (Seitenbaum): nur die von hayro aufgelösten Gruppen
                let resources = page.resources();
                for (kind, group) in [
                    (&b"Font"[..], &resources.fonts),
                    (&b"XObject"[..], &resources.x_objects),
                    (&b"ExtGState"[..], &resources.ext_g_states),
                    (&b"Shading"[..], &resources.shadings),
                    (&b"Pattern"[..], &resources.patterns),
                    (&b"ColorSpace"[..], &resources.color_spaces),
                ] {
                    hasher.update(kind);
                    hasher.update(group.data());
                }
            }
            hasher.finalize()[..16]
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        })
        .collect()
}
/// Längste Seite eines Rasterbilds aus [`render_region_png`] in Pixeln (Speichergrenze).
pub const MAX_RASTER_SIDE: f32 = 4000.0;

/// Rendert eine Seite als PNG. `scale` = Pixel je PostScript-Punkt (1.0 = 72 dpi).
pub fn render_page_png(stored: &StoredPdf, page: usize, scale: f32) -> Result<Vec<u8>, String> {
    render_pixmap(stored, page, scale)?
        .into_png()
        .map_err(|error| format!("PNG konnte nicht erzeugt werden: {error:?}"))
}

/// Ausschnitt einer Seite (Punkte) als PNG; liefert PNG-Daten und Größe in Pixeln.
/// `scale` = Pixel je PostScript-Punkt.
pub fn render_region_png(
    stored: &StoredPdf,
    page: usize,
    view: SvgView,
    scale: f32,
) -> Result<(Vec<u8>, u32, u32), String> {
    // längste Seite der gerenderten Seite begrenzen (Speicher: 4000² Pixel ≈ 64 MB RGBA)
    let longest = stored
        .pages
        .get(page)
        .map(|size| size.width.max(size.height))
        .unwrap_or(1.0)
        .max(1.0);
    let scale = scale
        .clamp(0.1, 8.0)
        .min(MAX_RASTER_SIDE / longest)
        .max(0.01);
    let pixmap = render_pixmap(stored, page, scale)?;
    let (width, height) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
    let x = ((view.x * scale).floor().max(0.0) as u32).min(width.saturating_sub(1));
    let y = ((view.y * scale).floor().max(0.0) as u32).min(height.saturating_sub(1));
    let crop_width = ((view.width * scale).ceil() as u32).clamp(1, width.saturating_sub(x).max(1));
    let crop_height =
        ((view.height * scale).ceil() as u32).clamp(1, height.saturating_sub(y).max(1));
    // nur den Ausschnitt kopieren (früher: ganze Seite kopiert, dann noch einmal beschnitten)
    let data = pixmap.data_as_u8_slice();
    let row_bytes = width as usize * 4;
    let mut pixels = Vec::with_capacity(crop_width as usize * crop_height as usize * 4);
    for row in y..y + crop_height {
        let start = row as usize * row_bytes + x as usize * 4;
        let end = start + crop_width as usize * 4;
        pixels.extend_from_slice(
            data.get(start..end)
                .ok_or("Rasterbild hat eine unerwartete Größe.")?,
        );
    }
    drop(pixmap);
    let cropped = image::RgbaImage::from_raw(crop_width, crop_height, pixels)
        .ok_or("Rasterbild hat eine unerwartete Größe.")?;
    let mut png = Vec::new();
    cropped
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|error| format!("PNG konnte nicht erzeugt werden: {error}"))?;
    Ok((png, crop_width, crop_height))
}

/// Rendert eine Seite als Rasterbild (RGBA, weißer Hintergrund).
fn render_pixmap(
    stored: &StoredPdf,
    page: usize,
    scale: f32,
) -> Result<hayro::vello_cpu::Pixmap, String> {
    let pages = stored.pdf.pages();
    let page = pages
        .get(page)
        .ok_or_else(|| format!("Seite {} existiert nicht.", page + 1))?;
    let scale = scale.clamp(0.01, 8.0);
    let (width, height) = page.render_dimensions();
    if (width * scale) > 16_000.0 || (height * scale) > 16_000.0 {
        return Err("Die angeforderte Vorschau ist zu groß.".into());
    }
    let cache = RenderCache::new();
    let settings = RenderSettings::default();
    let pixmap_settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };
    Ok(render(
        page,
        &cache,
        &InterpreterSettings::default(),
        &settings,
        &pixmap_settings,
    ))
}

// ------------------------------------------------------------------ Vektorgrafik (SVG)

/// Ausschnitt einer Seite in PostScript-Punkten (Ursprung oben links wie in der SVG).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvgView {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Rendert eine Seite als SVG (Vektorgrafik, scharf in jeder Vergrößerung).
pub fn render_page_svg(stored: &StoredPdf, page: usize) -> Result<String, String> {
    let pages = stored.pdf.pages();
    let page = pages
        .get(page)
        .ok_or_else(|| format!("Seite {} existiert nicht.", page + 1))?;
    let cache = hayro_svg::RenderCache::new();
    Ok(hayro_svg::convert(
        page,
        &cache,
        &InterpreterSettings::default(),
        &hayro_svg::SvgRenderSettings::default(),
    ))
}

/// Rendert eine ganze Seite als SVG mit weißem Hintergrund (PDF-Vorschau im rechten Bereich).
pub fn render_page_svg_white(stored: &StoredPdf, page: usize) -> Result<String, String> {
    let pages = stored.pdf.pages();
    let page = pages
        .get(page)
        .ok_or_else(|| format!("Seite {} existiert nicht.", page + 1))?;
    let cache = hayro_svg::RenderCache::new();
    let settings = hayro_svg::SvgRenderSettings {
        bg_color: [255, 255, 255, 255],
        ..Default::default()
    };
    Ok(hayro_svg::convert(
        page,
        &cache,
        &InterpreterSettings::default(),
        &settings,
    ))
}

/// Ganze Seite als Ausschnitt.
pub fn page_view(stored: &StoredPdf, page: usize) -> Option<SvgView> {
    stored.pages.get(page).map(|size| SvgView {
        x: 0.0,
        y: 0.0,
        width: size.width,
        height: size.height,
    })
}

/// Bereich mit sichtbarem Inhalt (in Punkten, plus `margin`) – bestimmt an einer groben
/// Rastervorschau (1 Pixel je Punkt). `None`: leere Seite.
pub fn content_view(
    stored: &StoredPdf,
    page: usize,
    margin: f32,
) -> Result<Option<SvgView>, String> {
    let full =
        page_view(stored, page).ok_or_else(|| format!("Seite {} existiert nicht.", page + 1))?;
    // Pixel direkt auswerten (früher: als PNG kodiert und gleich wieder dekodiert)
    let pixmap = render_pixmap(stored, page, 1.0)?;
    let (width, height) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (index, pixel) in pixmap.data_as_u8_slice().chunks_exact(4).enumerate() {
        let [r, g, b, a] = [pixel[0], pixel[1], pixel[2], pixel[3]];
        if a > 0 && (r < 245 || g < 245 || b < 245) {
            let (x, y) = (index as u32 % width.max(1), index as u32 / width.max(1));
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    if right <= left || bottom <= top {
        return Ok(None);
    }
    // Pixel → Punkte (Skalierung 1); Rasterbild und Seite können um Rundung abweichen
    let sx = full.width / width.max(1) as f32;
    let sy = full.height / height.max(1) as f32;
    let x = (left as f32 * sx - margin).max(0.0);
    let y = (top as f32 * sy - margin).max(0.0);
    let right = (right as f32 * sx + margin).min(full.width);
    let bottom = (bottom as f32 * sy + margin).min(full.height);
    Ok(Some(SvgView {
        x,
        y,
        width: right - x,
        height: bottom - y,
    }))
}

/// Inhalt einer von hayro-svg erzeugten SVG (zwischen dem öffnenden und schließenden Wurzelelement).
fn svg_body(svg: &str) -> &str {
    let start = svg
        .find("<svg")
        .and_then(|index| svg[index..].find('>').map(|end| index + end + 1))
        .unwrap_or(0);
    let end = svg
        .rfind("</svg>")
        .filter(|end| *end >= start)
        .unwrap_or(svg.len());
    &svg[start..end]
}

/// IDs und Verweise eindeutig machen, wenn mehrere Seiten in einer SVG landen.
fn prefix_ids(body: &str, prefix: &str) -> String {
    body.replace("id=\"", &format!("id=\"{prefix}"))
        .replace("url(#", &format!("url(#{prefix}"))
        .replace("href=\"#", &format!("href=\"#{prefix}"))
}

/// Ausschnitte (Seiten-SVG, Bereich) untereinander zu einer SVG zusammensetzen. Die
/// Ausgabegröße ist `scale` Pixel je Punkt – wie bei der gleichwertigen PNG-Vorschau, damit
/// die Anzeige im Editor genauso groß bleibt.
pub fn stack_svg(parts: &[(String, SvgView)], scale: f32) -> String {
    let width = parts
        .iter()
        .map(|(_, view)| view.width)
        .fold(1.0_f32, f32::max);
    let height: f32 = parts
        .iter()
        .map(|(_, view)| view.height)
        .sum::<f32>()
        .max(1.0);
    let mut output = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"{:.1}\" height=\"{:.1}\" viewBox=\"0 0 {width} {height}\">",
        width * scale,
        height * scale
    );
    let mut offset = 0.0_f32;
    for (index, (svg, view)) in parts.iter().enumerate() {
        output.push_str(&format!(
            "<svg x=\"0\" y=\"{offset}\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\" overflow=\"hidden\">",
            view.width, view.height, view.x, view.y, view.width, view.height
        ));
        output.push_str(&prefix_ids(svg_body(svg), &format!("v{index}-")));
        output.push_str("</svg>");
        offset += view.height;
    }
    output.push_str("</svg>");
    output
}

/// SVG als data:-URL.
pub fn svg_data_url(svg: &str) -> String {
    use base64::Engine;
    format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(svg)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "<svg viewBox=\"0 0 100 50\" width=\"100\" height=\"50\" xmlns=\"http://www.w3.org/2000/svg\"><defs><path id=\"g0\" d=\"M0 0\"/></defs><use xlink:href=\"#g0\"/><g clip-path=\"url(#c0)\"/></svg>";

    /// Kleinstes gültiges PDF (eine leere Seite) für Speichertests.
    fn tiny_pdf() -> StoredPdf {
        pdf_with_pages(&[("", "", 100)])
    }

    /// PDF mit Seiten aus (Inhaltsstrom, Schriftname, Breite); Schrift als /F1 mit /BaseFont.
    fn pdf_with_pages(pages: &[(&str, &str, u32)]) -> StoredPdf {
        let mut objects: Vec<String> = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            String::new(), // Seitenbaum, unten gefüllt
        ];
        let mut kids = Vec::new();
        for (content, font, width) in pages {
            let content_id = objects.len() + 1;
            objects.push(format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len() + 1
            ));
            let font_id = objects.len() + 1;
            objects.push(format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{} >>",
                if font.is_empty() { "Helvetica" } else { font }
            ));
            let page_id = objects.len() + 1;
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 100] /Contents {content_id} 0 R /Resources << /Font << /F1 {font_id} 0 R >> >> >>"
            ));
            kids.push(format!("{page_id} 0 R"));
        }
        objects[1] = format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            kids.len()
        );
        finish_pdf(objects)
    }

    /// Objekte (1 = Katalog) mit Querverweistabelle zu einem PDF zusammensetzen.
    fn finish_pdf(objects: Vec<String>) -> StoredPdf {
        finish_pdf_bytes(objects.into_iter().map(String::into_bytes).collect())
    }

    /// Wie [`finish_pdf`], Objekte als Bytes (binäre Ströme).
    fn finish_pdf_bytes(objects: Vec<Vec<u8>>) -> StoredPdf {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            pdf.extend_from_slice(object);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref = pdf.len();
        let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        for offset in offsets {
            tail.push_str(&format!("{offset:010} 00000 n \n"));
        }
        tail.push_str(&format!(
            "trailer << /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        ));
        pdf.extend_from_slice(tail.as_bytes());
        load(pdf).expect("Test-PDF")
    }

    /// Strom-Objekt mit Wörterbuch-Zusatz `extra` und rohen Daten.
    fn stream_object(extra: &str, data: &[u8]) -> Vec<u8> {
        let mut object = format!("<< /Length {}{extra} >>\nstream\n", data.len()).into_bytes();
        object.extend_from_slice(data);
        object.extend_from_slice(b"\nendstream");
        object
    }

    /// Zwei Seiten: Seite 1 normal, Seite 2 mit `/Contents contents` (Objekte ab 6 frei).
    fn pdf_with_second_contents(contents: &str, extra: Vec<Vec<u8>>) -> StoredPdf {
        let page = "BT /F1 12 Tf (A) Tj ET";
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 5 0 R >>".to_vec(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents {contents} >>")
                .into_bytes(),
            stream_object("", page.as_bytes()),
        ];
        objects.extend(extra);
        finish_pdf_bytes(objects)
    }

    fn deflate(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        encoder.write_all(data).expect("komprimieren");
        encoder.finish().expect("komprimieren")
    }

    #[test]
    fn foreign_fingerprints_match_for_ordinary_pages() {
        let small = deflate(b"BT /F1 12 Tf (B) Tj ET");
        let pdf = pdf_with_second_contents(
            "6 0 R",
            vec![stream_object(" /Filter /FlateDecode", &small)],
        );
        let own = page_fingerprints(&pdf);
        assert_eq!(own.len(), 2);
        assert!(own.iter().all(|print| !print.is_empty()));
        assert_eq!(foreign_page_fingerprints(&pdf), own);
    }

    #[test]
    fn foreign_fingerprints_skip_flate_bombs() {
        // Review M6: ~33 MB Leerzeichen, komprimiert wenige KB – wird nicht entpackt
        let bomb = deflate(&vec![b' '; FOREIGN_PAGE_CONTENT as usize + 1024]);
        assert!(bomb.len() < 1024 * 1024);
        let pdf =
            pdf_with_second_contents("6 0 R", vec![stream_object(" /Filter /FlateDecode", &bomb)]);
        let prints = foreign_page_fingerprints(&pdf);
        assert_eq!(prints.len(), 2);
        assert!(!prints[0].is_empty(), "normale Seite bleibt zuordenbar");
        assert!(prints[1].is_empty(), "Bombe: leerer Fingerabdruck");
    }

    /// Review M6 N2: auch ein abgelehnter Strom kostet Budget, und jeder Strom wird nur einmal
    /// entpackt (Ergebnis je Objekt gemerkt) – viele Seiten mit derselben Bombe kosten einmal.
    #[test]
    fn foreign_limits_charge_rejected_streams_once() {
        let bomb = deflate(&vec![b' '; FOREIGN_PAGE_CONTENT as usize + 1024]);
        let pdf =
            pdf_with_second_contents("6 0 R", vec![stream_object(" /Filter /FlateDecode", &bomb)]);
        let pages = pdf.pdf.pages();
        let mut limits = ForeignLimits {
            budget: FOREIGN_TOTAL_CONTENT,
            sizes: std::collections::HashMap::new(),
        };
        assert!(!content_within_limits(&pages[1], &mut limits));
        let after_first = limits.budget;
        assert!(
            after_first <= FOREIGN_TOTAL_CONTENT - FOREIGN_PAGE_CONTENT,
            "Ablehnung zieht die entpackten Bytes ab: {after_first}"
        );
        for _ in 0..10 {
            assert!(!content_within_limits(&pages[1], &mut limits));
        }
        assert_eq!(limits.budget, after_first, "gemerkt, nicht erneut entpackt");
        assert_eq!(limits.sizes.len(), 1);
        // Ist das Budget aufgebraucht, wird nichts Großes mehr entpackt
        limits.budget = 0;
        assert!(!content_within_limits(&pages[0], &mut limits));
    }

    #[test]
    fn foreign_fingerprints_limit_repeated_streams_and_unknown_filters() {
        // `/Contents [6 0 R 6 0 R …]`: derselbe Strom sehr oft
        let many = vec!["6 0 R"; FOREIGN_STREAMS_PER_PAGE + 1].join(" ");
        let pdf = pdf_with_second_contents(&format!("[{many}]"), vec![stream_object("", b"0 0 m")]);
        assert!(foreign_page_fingerprints(&pdf)[1].is_empty());
        let few = vec!["6 0 R"; 3].join(" ");
        let pdf = pdf_with_second_contents(&format!("[{few}]"), vec![stream_object("", b"0 0 m")]);
        assert!(!foreign_page_fingerprints(&pdf)[1].is_empty());
        // anderer Filter als Flate: nicht entpackt, nur „passt nicht“
        let pdf = pdf_with_second_contents(
            "6 0 R",
            vec![stream_object(" /Filter /ASCIIHexDecode", b"20202020>")],
        );
        assert!(foreign_page_fingerprints(&pdf)[1].is_empty());
    }

    /// Eine Seite, die ein Formular zeigt; das Formular nutzt einen Grafikzustand mit Deckkraft `alpha`.
    fn pdf_with_form(alpha: &str) -> StoredPdf {
        let form = "/G1 gs 0 0 10 10 re f";
        let page = "/Fm1 Do";
        finish_pdf(vec![
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /Fm1 5 0 R >> >> >>".into(),
            format!("<< /Length {} >>\nstream\n{page}\nendstream", page.len() + 1),
            format!(
                "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources << /ExtGState << /G1 6 0 R >> >> /Length {} >>\nstream\n{form}\nendstream",
                form.len() + 1
            ),
            format!("<< /Type /ExtGState /ca {alpha} >>"),
        ])
    }

    #[test]
    fn page_fingerprints_follow_nested_resources() {
        // Review N9: gleicher Seiten- und Formularinhalt, aber anderer Grafikzustand im Formular
        let a = page_fingerprints(&pdf_with_form("0.5"));
        let b = page_fingerprints(&pdf_with_form("0.7"));
        assert_eq!(a, page_fingerprints(&pdf_with_form("0.5")));
        assert_ne!(a, b);
    }

    #[test]
    fn page_fingerprints_follow_content_size_and_fonts() {
        let a = pdf_with_pages(&[
            ("BT /F1 12 Tf (A) Tj ET", "ABCDEF+LMRoman10-Regular", 100),
            ("BT /F1 12 Tf (B) Tj ET", "Helvetica", 100),
        ]);
        let fa = page_fingerprints(&a);
        assert_eq!(fa.len(), 2);
        assert_ne!(fa[0], fa[1]);
        // andere Teilmengen-Kennung derselben Schrift: gleicher Fingerabdruck
        let b = pdf_with_pages(&[
            ("BT /F1 12 Tf (A) Tj ET", "QWERTZ+LMRoman10-Regular", 100),
            ("BT /F1 12 Tf (B) Tj ET", "Helvetica", 100),
        ]);
        assert_eq!(fa, page_fingerprints(&b));
        // andere Schrift, anderer Inhalt oder andere Größe: anderer Fingerabdruck
        for (content, font, width) in [
            ("BT /F1 12 Tf (A) Tj ET", "LMRoman12-Regular", 100),
            ("BT /F1 12 Tf (C) Tj ET", "ABCDEF+LMRoman10-Regular", 100),
            ("BT /F1 12 Tf (A) Tj ET", "ABCDEF+LMRoman10-Regular", 120),
        ] {
            let c = pdf_with_pages(&[(content, font, width)]);
            assert_ne!(fa[0], page_fingerprints(&c)[0], "{content} {font} {width}");
        }
        assert_eq!(base_font_name("ABCDEF+Times"), "Times");
        assert_eq!(base_font_name("Ab+Times"), "Ab+Times");
    }

    #[test]
    fn keeps_pdfs_per_window() {
        let store = PdfStore::default();
        let (first_a, pages) = store.insert("main", tiny_pdf());
        assert_eq!(pages.len(), 1);
        let (first_b, _) = store.insert("dok-1", tiny_pdf());
        // Fenster „main“ kompiliert noch dreimal: nur sein ältestes PDF fällt heraus
        let mut latest_a = first_a;
        for _ in 0..MAX_DOCUMENTS {
            latest_a = store.insert("main", tiny_pdf()).0;
        }
        assert!(store.get(first_a).is_err());
        assert!(store.get(latest_a).is_ok());
        assert!(
            store.get(first_b).is_ok(),
            "anderes Fenster bleibt unberührt"
        );
        store.remove_window("dok-1");
        assert!(store.get(first_b).is_err());
        assert!(store.get(latest_a).is_ok());
    }

    #[test]
    fn stacks_svg_parts_with_unique_ids_and_scaled_size() {
        let view = SvgView {
            x: 10.0,
            y: 5.0,
            width: 40.0,
            height: 20.0,
        };
        let svg = stack_svg(&[(PAGE.into(), view), (PAGE.into(), view)], 2.0);
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(svg.contains("width=\"80.0\" height=\"80.0\" viewBox=\"0 0 40 40\""));
        assert!(svg.contains("viewBox=\"10 5 40 20\""));
        assert!(svg.contains("id=\"v0-g0\"") && svg.contains("id=\"v1-g0\""));
        assert!(svg.contains("href=\"#v1-g0\"") && svg.contains("url(#v1-c0)"));
        assert_eq!(svg.matches("<svg").count(), 3);
        assert_eq!(svg.matches("</svg>").count(), 3);
        assert!(svg_data_url(&svg).starts_with("data:image/svg+xml;base64,"));
    }
}
