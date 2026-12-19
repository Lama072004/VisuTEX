//! EPUB 3: ein Kapitel je Überschrift der obersten Ebene, Bilder als Dateien, Inhaltsverzeichnis.

use super::html::{escape, Images, Writer, STYLE};
use super::{heading_level, Index, Source};
use crate::core::export::{children, node_type};
use serde_json::Value;
use std::io::{Cursor, Write};

fn xhtml(language: &str, title: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{language}\" xml:lang=\"{language}\">\n<head><title>{title}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/></head>\n<body>\n{body}</body>\n</html>\n"
    )
}

/// Teilt die obersten Blöcke an Überschriften der höchsten vorkommenden Ebene.
fn chapters(blocks: &[Value]) -> Vec<&[Value]> {
    let top = blocks
        .iter()
        .filter(|node| node_type(node) == "heading")
        .map(heading_level)
        .min()
        .unwrap_or(1);
    let mut result = Vec::new();
    let mut start = 0;
    for (index, node) in blocks.iter().enumerate() {
        if index > start && node_type(node) == "heading" && heading_level(node) == top {
            result.push(&blocks[start..index]);
            start = index;
        }
    }
    result.push(&blocks[start..]);
    result
}

/// `modified`: Zeitstempel `JJJJ-MM-TTThh:mm:ssZ`.
pub fn document(source: &Source, modified: &str) -> Result<(Vec<u8>, Vec<String>), String> {
    let index = Index::build(source.document);
    let mut writer = Writer::new(source, &index, Images::Files(Vec::new()));
    let language = crate::core::languages::get(&source.settings.language)
        .bcp47
        .clone();
    let metadata = &source.settings.metadata;
    let title = if metadata.title.trim().is_empty() {
        "Dokument".to_string()
    } else {
        metadata.title.clone()
    };

    // Kapitel rendern; Sprungziele merken, damit Verweise auf die richtige Datei zeigen
    let blocks = children(source.document);
    let mut bodies: Vec<String> = Vec::new();
    for part in chapters(blocks) {
        let mut body = if bodies.is_empty() {
            writer.title()
        } else {
            String::new()
        };
        body.push_str(&writer.blocks(part));
        bodies.push(body);
    }
    if let Some(last) = bodies.last_mut() {
        if !index.cited.is_empty() && !last.contains("class=\"references\"") {
            last.push_str(&writer.bibliography());
        }
        last.push_str(&writer.footnote_list());
    }
    let names: Vec<String> = (1..=bodies.len())
        .map(|n| format!("kapitel-{n}.xhtml"))
        .collect();
    let file_of = |id: &str| {
        let needle = format!("id=\"{id}\"");
        bodies
            .iter()
            .position(|body| body.contains(&needle))
            .map(|at| names[at].clone())
    };
    let linked: Vec<String> = bodies
        .iter()
        .enumerate()
        .map(|(at, body)| {
            let mut out = String::new();
            let mut rest = body.as_str();
            while let Some(found) = rest.find("href=\"#") {
                let (before, after) = rest.split_at(found + 6);
                out.push_str(before);
                let id = after[1..].split('"').next().unwrap_or("");
                if let Some(file) = file_of(id).filter(|file| *file != names[at]) {
                    out.push_str(&file);
                }
                rest = after;
            }
            out.push_str(rest);
            out
        })
        .collect();

    let toc: String = index
        .headings
        .iter()
        .filter(|(level, ..)| *level <= 3)
        .map(|(_, number, text, id)| {
            let file = file_of(id).unwrap_or_else(|| names[0].clone());
            format!(
                "<li><a href=\"{file}#{id}\">{}</a></li>\n",
                escape(format!("{number} {text}").trim())
            )
        })
        .collect();
    let toc = if toc.is_empty() {
        format!("<li><a href=\"{}\">{}</a></li>\n", names[0], escape(&title))
    } else {
        toc
    };
    let nav = xhtml(
        &language,
        &escape(&title),
        &format!("<nav epub:type=\"toc\"><ol>\n{toc}</ol></nav>\n"),
    );

    let Images::Files(images) = std::mem::replace(&mut writer.images, Images::Inline) else {
        return Err("Interner Fehler beim EPUB-Export.".into());
    };
    let mut manifest = String::new();
    let mut spine = String::new();
    for (at, name) in names.iter().enumerate() {
        let properties = if linked[at].contains("<math") {
            " properties=\"mathml\""
        } else {
            ""
        };
        manifest.push_str(&format!(
            "<item id=\"k{at}\" href=\"{name}\" media-type=\"application/xhtml+xml\"{properties}/>\n"
        ));
        spine.push_str(&format!("<itemref idref=\"k{at}\"/>\n"));
    }
    for (at, (name, mime, _)) in images.iter().enumerate() {
        manifest.push_str(&format!(
            "<item id=\"b{at}\" href=\"images/{name}\" media-type=\"{mime}\"/>\n"
        ));
    }
    // stabile Kennung aus Titel und Autor
    let identifier = {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(format!("{title}\n{}", metadata.author).as_bytes());
        digest
            .iter()
            .take(16)
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id\">\n<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n<dc:identifier id=\"id\">urn:visutex:{identifier}</dc:identifier>\n<dc:title>{}</dc:title>\n<dc:creator>{}</dc:creator>\n<dc:language>{language}</dc:language>\n<meta property=\"dcterms:modified\">{modified}</meta>\n</metadata>\n<manifest>\n<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n<item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>\n{manifest}</manifest>\n<spine>\n{spine}</spine>\n</package>\n",
        escape(&title),
        escape(&metadata.author),
    );

    let failed =
        |error: zip::result::ZipError| format!("EPUB konnte nicht gepackt werden: {error}");
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut add = |name: &str, data: &[u8], options| -> Result<(), String> {
        zip.start_file(name, options).map_err(failed)?;
        zip.write_all(data)
            .map_err(|error| format!("EPUB konnte nicht gepackt werden: {error}"))
    };
    // `mimetype` muss der erste Eintrag und unkomprimiert sein
    add("mimetype", b"application/epub+zip", stored)?;
    add(
        "META-INF/container.xml",
        b"<?xml version=\"1.0\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>\n",
        deflated,
    )?;
    add("OEBPS/content.opf", opf.as_bytes(), deflated)?;
    add("OEBPS/nav.xhtml", nav.as_bytes(), deflated)?;
    add("OEBPS/style.css", STYLE.as_bytes(), deflated)?;
    for (at, name) in names.iter().enumerate() {
        add(
            &format!("OEBPS/{name}"),
            xhtml(&language, &escape(&title), &linked[at]).as_bytes(),
            deflated,
        )?;
    }
    for (name, _, bytes) in &images {
        add(&format!("OEBPS/images/{name}"), bytes, stored)?;
    }
    let data = zip.finish().map_err(failed)?.into_inner();
    let mut warnings = writer.warnings;
    warnings.sort();
    warnings.dedup();
    Ok((data, warnings))
}
