use super::*;
use serde_json::json;

fn document() -> Value {
    let text = |t: &str| json!({ "type": "text", "text": t });
    json!({ "type": "doc", "content": [
        { "type": "directoryBlock", "attrs": { "kind": "contents" } },
        { "type": "heading", "attrs": { "level": 1, "label": "sec:ein" }, "content": [text("Einleitung & Ziel")] },
        { "type": "paragraph", "content": [
            text("Siehe "), { "type": "crossReference", "attrs": { "label": "tab:a", "kind": "ref" } },
            text(" und "), { "type": "citation", "attrs": { "keys": "knuth1984" } },
            { "type": "footnote", "attrs": { "text": "Eine <Fußnote>" } },
            { "type": "text", "text": " fett ", "marks": [{ "type": "bold" }] },
            { "type": "inlineMath", "attrs": { "latex": "a^2" } },
            { "type": "text", "text": "böse", "marks": [{ "type": "link", "attrs": { "href": "javascript:alert(1)" } }] } ] },
        { "type": "table", "attrs": { "caption": "Werte", "label": "tab:a" }, "content": [
            { "type": "tableRow", "content": [
                { "type": "tableHeader", "content": [{ "type": "paragraph", "content": [text("U|V")] }] } ] },
            { "type": "tableRow", "content": [
                { "type": "tableCell", "content": [{ "type": "paragraph", "content": [text("5")] }] } ] } ] },
        { "type": "heading", "attrs": { "level": 1 }, "content": [text("Ende")] },
        { "type": "heading", "attrs": { "level": 2 }, "content": [text("Unter")] },
        { "type": "paragraph", "content": [ { "type": "crossReference", "attrs": { "label": "sec:ein", "kind": "ref" } } ] },
        { "type": "image", "attrs": { "latexPath": "Abbildungen/a.png", "caption": "Bild", "width": "0.5\\linewidth" } }
    ] })
}

fn with_source<R>(run: impl FnOnce(&Source) -> R) -> R {
    let document = document();
    let mut settings = DocumentSettings::default();
    settings.metadata.title = "Titel <1>".into();
    settings.metadata.author = "A. Muster".into();
    let bibliography = crate::core::bibtex::parse(
        "@book{knuth1984, title={The TeXbook}, author={Donald Knuth}, year={1984}}",
    );
    let math = HashMap::from([("a^2".to_string(), "<math><mi>a</mi></math>".to_string())]);
    let image = |path: &str| {
        (path == "Abbildungen/a.png").then(|| ("image/png".to_string(), vec![1, 2, 3]))
    };
    run(&Source {
        document: &document,
        settings: &settings,
        bibliography: &bibliography,
        math: &math,
        image: &image,
    })
}

#[test]
fn numbers_references_and_citations() {
    let index = Index::build(&document());
    assert_eq!(index.labels["sec:ein"], "1");
    assert_eq!(index.labels["tab:a"], "1");
    let headings: Vec<&str> = index.headings.iter().map(|h| h.1.as_str()).collect();
    assert_eq!(headings, ["1", "2", "2.1"]);
    assert_eq!(index.cited, ["knuth1984"]);
    assert_eq!(anchor("sec:Ein  Leitung!"), "sec-ein-leitung");
}

#[test]
fn html_is_complete_escaped_and_safe() {
    let (html, warnings) = with_source(html::document);
    assert!(warnings.is_empty(), "{warnings:?}");
    for part in [
        "<title>Titel &lt;1&gt;</title>",
        "<h1 id=\"sec-ein\">1 Einleitung &amp; Ziel</h1>",
        "<a href=\"#tab-a\">1</a>",
        "[1]",
        "<sup id=\"fnr1\">",
        "Eine &lt;Fußnote&gt;",
        "<strong> fett </strong>",
        "<math><mi>a</mi></math>",
        "<figcaption>Tabelle 1: Werte</figcaption>",
        "<img src=\"data:image/png;base64,AQID\" alt=\"Bild\" style=\"width:50%\"/>",
        "<ol class=\"references\">",
        "<nav><ul>",
    ] {
        assert!(html.contains(part), "fehlt: {part}\n{html}");
    }
    assert!(!html.contains("javascript:"));
}

#[test]
fn markdown_has_tables_math_and_footnotes() {
    let (markdown, _) = with_source(markdown::document);
    for part in [
        "# Titel \\<1\\>",
        "## 1 Einleitung & Ziel",
        "Siehe 1 und \\[1\\][^1] **fett** $a^2$",
        "| U\\|V |\n| --- |\n| 5 |",
        "*Tabelle 1: Werte*",
        "![Bild](Abbildungen/a.png)",
        "[^1]: Eine \\<Fußnote\\>",
        "1. Donald Knuth. The TeXbook. 1984",
    ] {
        assert!(markdown.contains(part), "fehlt: {part}\n{markdown}");
    }
}

#[test]
fn epub_is_a_valid_package_with_wellformed_chapters() {
    let (bytes, _) =
        with_source(|source| epub::document(source, "2026-12-14T10:00:00Z")).expect("EPUB");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("ZIP");
    {
        let first = zip.by_index(0).expect("Eintrag");
        assert_eq!(first.name(), "mimetype");
        assert_eq!(first.compression(), zip::CompressionMethod::Stored);
    }
    let names: Vec<String> = zip.file_names().map(str::to_string).collect();
    for name in [
        "META-INF/container.xml",
        "OEBPS/content.opf",
        "OEBPS/nav.xhtml",
        "OEBPS/kapitel-1.xhtml",
        "OEBPS/kapitel-2.xhtml",
        "OEBPS/images/bild-1.png",
    ] {
        assert!(names.iter().any(|n| n == name), "{name}: {names:?}");
    }
    let mut read = |name: &str| {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut zip.by_name(name).expect(name), &mut text).expect(name);
        text
    };
    for name in [
        "OEBPS/content.opf",
        "OEBPS/nav.xhtml",
        "OEBPS/kapitel-1.xhtml",
        "OEBPS/kapitel-2.xhtml",
    ] {
        let text = read(name);
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        };
        roxmltree::Document::parse_with_options(&text, options)
            .unwrap_or_else(|error| panic!("{name}: {error}\n{text}"));
    }
    // Verweis ins andere Kapitel nennt die Datei
    // Vorspann (Titel, Verzeichnis) ist Kapitel 1, „Einleitung“ Kapitel 2, „Ende“ Kapitel 3
    assert!(read("OEBPS/kapitel-3.xhtml").contains("href=\"kapitel-2.xhtml#sec-ein\""));
    assert!(read("OEBPS/nav.xhtml").contains("kapitel-2.xhtml#sec-ein"));
}
