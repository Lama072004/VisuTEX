//! HTML-Ausgabe (XHTML-verträglich, damit dieselben Bausteine auch im EPUB gelten).

use super::{anchor, citation_text, heading_level, quantity_text, references, Index, Source};
use crate::core::export::{attr_str, children, node_type};
use base64::Engine;
use serde_json::Value;

pub const STYLE: &str = "body{font:17px/1.6 Georgia,'Times New Roman',serif;max-width:46rem;margin:2rem auto;padding:0 1rem;color:#111}\
h1,h2,h3{line-height:1.25}figure{margin:1.5rem 0;text-align:center}figure img{max-width:100%;height:auto}\
figcaption{font-size:.9em;margin:.4rem 0}table{border-collapse:collapse;margin:0 auto}td,th{border:1px solid #999;padding:.25rem .6rem;text-align:left}\
pre{background:#f4f4f4;padding:.8rem;overflow:auto}code{font-size:.92em}blockquote{border-left:3px solid #bbb;margin-left:0;padding-left:1rem}\
.equation{display:flex;justify-content:center;align-items:center;gap:1.5rem;margin:1rem 0}.nr{margin-left:auto}\
.footnotes{font-size:.9em;border-top:1px solid #ccc;margin-top:3rem}nav ul{list-style:none;padding-left:1rem}";

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Ziele von Links: keine Skript- oder Datenadressen.
fn safe_href(href: &str) -> Option<String> {
    let lower = href.trim().to_lowercase();
    ["http://", "https://", "mailto:", "#"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
        .then(|| escape(href.trim()))
}

/// Wie Bilder in die Ausgabe kommen: eingebettet (HTML) oder als Dateien (EPUB).
pub enum Images {
    Inline,
    Files(Vec<(String, String, Vec<u8>)>),
}

pub struct Writer<'a> {
    source: &'a Source<'a>,
    index: &'a Index,
    pub images: Images,
    pub footnotes: Vec<String>,
    heading: usize,
    pub warnings: Vec<String>,
}

impl<'a> Writer<'a> {
    pub fn new(source: &'a Source<'a>, index: &'a Index, images: Images) -> Self {
        Self {
            source,
            index,
            images,
            footnotes: Vec::new(),
            heading: 0,
            warnings: Vec::new(),
        }
    }

    fn math(&self, latex: &str, display: bool) -> String {
        match self.source.math.get(latex) {
            Some(mathml) => mathml.clone(),
            None if display => format!("<code>\\[{}\\]</code>", escape(latex)),
            None => format!("<code>\\({}\\)</code>", escape(latex)),
        }
    }

    fn image_source(&mut self, mime: &str, bytes: Vec<u8>) -> String {
        match &mut self.images {
            Images::Inline => format!(
                "data:{mime};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            ),
            Images::Files(files) => {
                let extension = match mime {
                    "image/png" => "png",
                    "image/jpeg" => "jpg",
                    "image/svg+xml" => "svg",
                    "image/gif" => "gif",
                    _ => "bin",
                };
                let name = format!("bild-{}.{extension}", files.len() + 1);
                files.push((name.clone(), mime.to_string(), bytes));
                format!("images/{name}")
            }
        }
    }

    fn picture(&mut self, path: &str, alt: &str, width: &str) -> String {
        let Some((mime, bytes)) = (self.source.image)(path) else {
            self.warnings
                .push(format!("Bild „{path}“ fehlt oder hat ein anderes Format."));
            return format!("<p>[{}]</p>", escape(path));
        };
        let src = self.image_source(&mime, bytes);
        let width = width
            .trim_end_matches("\\linewidth")
            .trim_end_matches("\\textwidth")
            .parse::<f32>()
            .ok()
            .filter(|factor| *factor > 0.0 && *factor <= 1.0)
            .map(|factor| format!(" style=\"width:{}%\"", (factor * 100.0).round()))
            .unwrap_or_default();
        format!("<img src=\"{src}\" alt=\"{}\"{width}/>", escape(alt))
    }

    /// Vorschaubild einer Zeichnung (SVG als data-URL aus dem Editor).
    fn drawing(&mut self, node: &Value) -> String {
        let preview = attr_str(node, "preview");
        let decoded = preview
            .strip_prefix("data:")
            .and_then(|rest| rest.split_once(";base64,"))
            .and_then(|(mime, data)| {
                base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .ok()
                    .map(|bytes| (mime.to_string(), bytes))
            });
        match decoded {
            Some((mime, bytes)) => {
                let src = self.image_source(&mime, bytes);
                format!("<img src=\"{src}\" alt=\"Zeichnung\"/>")
            }
            None => {
                self.warnings
                    .push("Eine Zeichnung ohne Vorschaubild steht als Code in der Ausgabe.".into());
                format!(
                    "<pre><code>{}</code></pre>",
                    escape(&attr_str(node, "code"))
                )
            }
        }
    }

    fn figure(&mut self, node: &Value, content: String) -> String {
        let caption = attr_str(node, "caption");
        let label = attr_str(node, "label");
        let id = if label.trim().is_empty() {
            String::new()
        } else {
            format!(" id=\"{}\"", anchor(&label))
        };
        let number = self.index.labels.get(label.trim());
        let name = if node_type(node) == "table" {
            "Tabelle"
        } else {
            "Abbildung"
        };
        let caption = if caption.trim().is_empty() {
            String::new()
        } else {
            let prefix = number.map(|n| format!("{name} {n}: ")).unwrap_or_default();
            format!("<figcaption>{prefix}{}</figcaption>", escape(&caption))
        };
        format!("<figure{id}>{content}{caption}</figure>\n")
    }

    pub fn inline(&mut self, nodes: &[Value]) -> String {
        let mut out = String::new();
        for node in nodes {
            match node_type(node) {
                "text" => out.push_str(&self.text(node)),
                "dataValue" => out.push_str(&escape(&attr_str(node, "text"))),
                "hardBreak" => out.push_str("<br/>"),
                "inlineMath" => out.push_str(&self.math(&attr_str(node, "latex"), false)),
                "quantity" => out.push_str(&escape(&quantity_text(node))),
                "citation" => {
                    let text = citation_text(self.source, self.index, &attr_str(node, "keys"));
                    out.push_str(&format!("<span class=\"cite\">{}</span>", escape(&text)));
                }
                "crossReference" => {
                    let label = attr_str(node, "label");
                    let shown = self
                        .index
                        .labels
                        .get(label.trim())
                        .cloned()
                        .unwrap_or_else(|| "??".into());
                    let shown = if attr_str(node, "kind") == "eqref" {
                        format!("({shown})")
                    } else {
                        shown
                    };
                    out.push_str(&format!(
                        "<a href=\"#{}\">{}</a>",
                        anchor(&label),
                        escape(&shown)
                    ));
                }
                "footnote" => {
                    self.footnotes.push(attr_str(node, "text"));
                    let n = self.footnotes.len();
                    out.push_str(&format!(
                        "<sup id=\"fnr{n}\"><a href=\"#fn{n}\">{n}</a></sup>"
                    ));
                }
                "acronym" => {
                    let short = attr_str(node, "short");
                    let short = if short.is_empty() {
                        attr_str(node, "key")
                    } else {
                        short
                    };
                    out.push_str(&format!(
                        "<abbr title=\"{}\">{}</abbr>",
                        escape(&attr_str(node, "long")),
                        escape(&short)
                    ));
                }
                "glossaryTerm" => out.push_str(&format!(
                    "<dfn title=\"{}\">{}</dfn>",
                    escape(&attr_str(node, "description")),
                    escape(&attr_str(node, "name"))
                )),
                "rawLatexInline" => {
                    out.push_str(&format!(
                        "<code>{}</code>",
                        escape(&attr_str(node, "latex"))
                    ));
                }
                _ => out.push_str(&self.inline(children(node))),
            }
        }
        out
    }

    fn text(&mut self, node: &Value) -> String {
        let mut text = escape(node.get("text").and_then(Value::as_str).unwrap_or(""));
        let marks = node.get("marks").and_then(Value::as_array);
        for mark in marks.into_iter().flatten() {
            let (open, close) = match node_type(mark) {
                "bold" => ("<strong>".to_string(), "</strong>"),
                "italic" => ("<em>".into(), "</em>"),
                "underline" => ("<u>".into(), "</u>"),
                "strike" => ("<s>".into(), "</s>"),
                "code" => ("<code>".into(), "</code>"),
                "subscript" => ("<sub>".into(), "</sub>"),
                "superscript" => ("<sup>".into(), "</sup>"),
                "link" => match safe_href(&attr_str(mark, "href")) {
                    Some(href) => (format!("<a href=\"{href}\">"), "</a>"),
                    None => continue,
                },
                _ => continue,
            };
            text = format!("{open}{text}{close}");
        }
        text
    }

    fn table(&mut self, node: &Value) -> String {
        let mut rows = String::new();
        for row in children(node) {
            rows.push_str("<tr>");
            for cell in children(row) {
                let tag = if node_type(cell) == "tableHeader" {
                    "th"
                } else {
                    "td"
                };
                let span = |name: &str, key: &str| {
                    cell.get("attrs")
                        .and_then(|a| a.get(key))
                        .and_then(Value::as_u64)
                        .filter(|n| *n > 1)
                        .map(|n| format!(" {name}=\"{n}\""))
                        .unwrap_or_default()
                };
                let content: Vec<String> = children(cell)
                    .iter()
                    .map(|child| {
                        if node_type(child) == "paragraph" {
                            self.inline(children(child))
                        } else {
                            self.block(child)
                        }
                    })
                    .collect();
                rows.push_str(&format!(
                    "<{tag}{}{}>{}</{tag}>",
                    span("colspan", "colspan"),
                    span("rowspan", "rowspan"),
                    content.join("<br/>")
                ));
            }
            rows.push_str("</tr>\n");
        }
        format!("<table>\n{rows}</table>")
    }

    pub fn blocks(&mut self, nodes: &[Value]) -> String {
        nodes.iter().map(|node| self.block(node)).collect()
    }

    pub fn block(&mut self, node: &Value) -> String {
        match node_type(node) {
            "paragraph" => {
                let content = self.inline(children(node));
                if content.trim().is_empty() {
                    String::new()
                } else {
                    let align = attr_str(node, "textAlign");
                    let style = if matches!(align.as_str(), "center" | "right") {
                        format!(" style=\"text-align:{align}\"")
                    } else {
                        String::new()
                    };
                    format!("<p{style}>{content}</p>\n")
                }
            }
            "heading" => {
                let level = heading_level(node);
                let entry = self.index.headings.get(self.heading);
                self.heading += 1;
                let (number, id) = entry.map_or_else(
                    || (String::new(), String::new()),
                    |(_, number, _, id)| (number.clone(), id.clone()),
                );
                let number = if number.is_empty() {
                    number
                } else {
                    format!("{number} ")
                };
                let content = self.inline(children(node));
                format!("<h{level} id=\"{id}\">{number}{content}</h{level}>\n")
            }
            "blockquote" => format!(
                "<blockquote>\n{}</blockquote>\n",
                self.blocks(children(node))
            ),
            "bulletList" | "orderedList" => {
                let tag = if node_type(node) == "orderedList" {
                    "ol"
                } else {
                    "ul"
                };
                let items: String = children(node)
                    .iter()
                    .map(|item| format!("<li>{}</li>\n", self.blocks(children(item))))
                    .collect();
                format!("<{tag}>\n{items}</{tag}>\n")
            }
            "codeBlock" => {
                let code: String = children(node)
                    .iter()
                    .filter_map(|child| child.get("text").and_then(Value::as_str))
                    .collect();
                format!("<pre><code>{}</code></pre>\n", escape(&code))
            }
            "horizontalRule" => "<hr/>\n".into(),
            "image" => {
                let picture = self.picture(
                    &attr_str(node, "latexPath"),
                    &attr_str(node, "caption"),
                    &attr_str(node, "width"),
                );
                self.figure(node, picture)
            }
            "subfigures" => {
                let items = node
                    .get("attrs")
                    .and_then(|a| a.get("items"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let pictures: String = items
                    .iter()
                    .map(|item| {
                        let field = |key: &str| {
                            item.get(key)
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string()
                        };
                        let picture = self.picture(&field("latexPath"), &field("caption"), "");
                        format!(
                            "<span>{picture}<br/><small>{}</small></span> ",
                            escape(&field("caption"))
                        )
                    })
                    .collect();
                self.figure(node, pictures)
            }
            "tikzBlock" => {
                let drawing = self.drawing(node);
                self.figure(node, drawing)
            }
            "table" => {
                let table = self.table(node);
                self.figure(node, table)
            }
            "mathBlock" => {
                let math = self.math(&attr_str(node, "latex"), true);
                let label = attr_str(node, "label");
                let number = self
                    .index
                    .labels
                    .get(label.trim())
                    .map(|n| format!("<span class=\"nr\">({n})</span>"))
                    .unwrap_or_default();
                let id = if label.trim().is_empty() {
                    String::new()
                } else {
                    format!(" id=\"{}\"", anchor(&label))
                };
                format!("<div class=\"equation\"{id}>{math}{number}</div>\n")
            }
            "rawLatexBlock" => {
                self.warnings
                    .push("Roh-LaTeX steht als Code in der Ausgabe.".into());
                format!(
                    "<pre><code>{}</code></pre>\n",
                    escape(&attr_str(node, "rawLatex"))
                )
            }
            "titlePage" | "maketitle" => String::new(),
            "directoryBlock" => match attr_str(node, "kind").as_str() {
                "contents" => self.contents(),
                "bibliography" => self.bibliography(),
                _ => String::new(),
            },
            "pageBreak" | "verticalSpace" | "appendixMarker" => String::new(),
            _ => self.blocks(children(node)),
        }
    }

    pub fn contents(&mut self) -> String {
        let items: String = self
            .index
            .headings
            .iter()
            .filter(|(level, ..)| *level <= 3)
            .map(|(level, number, text, id)| {
                format!(
                    "<li style=\"margin-left:{}em\"><a href=\"#{id}\">{}</a></li>\n",
                    level - 1,
                    escape(format!("{number} {text}").trim())
                )
            })
            .collect();
        format!("<nav><ul>\n{items}</ul></nav>\n")
    }

    pub fn bibliography(&mut self) -> String {
        let numeric = super::numeric_citations(&self.source.settings.bibliography.style);
        let items: String = references(self.source, self.index)
            .iter()
            .map(|(_, text)| format!("<li>{}</li>\n", escape(text)))
            .collect();
        if items.is_empty() {
            return String::new();
        }
        let tag = if numeric { "ol" } else { "ul" };
        format!("<{tag} class=\"references\">\n{items}</{tag}>\n")
    }

    pub fn footnote_list(&self) -> String {
        if self.footnotes.is_empty() {
            return String::new();
        }
        let items: String = self
            .footnotes
            .iter()
            .enumerate()
            .map(|(i, text)| {
                let n = i + 1;
                format!(
                    "<li id=\"fn{n}\">{} <a href=\"#fnr{n}\">↩</a></li>\n",
                    escape(text)
                )
            })
            .collect();
        format!("<section class=\"footnotes\"><ol>\n{items}</ol></section>\n")
    }

    /// Titelblock aus den Dokumentangaben.
    pub fn title(&self) -> String {
        let metadata = &self.source.settings.metadata;
        let mut out = String::new();
        if !metadata.title.trim().is_empty() {
            out.push_str(&format!("<h1>{}</h1>\n", escape(&metadata.title)));
        }
        if !metadata.author.trim().is_empty() {
            out.push_str(&format!("<p><em>{}</em></p>\n", escape(&metadata.author)));
        }
        out
    }
}

/// Vollständige HTML-Datei mit eingebetteten Bildern.
pub fn document(source: &Source) -> (String, Vec<String>) {
    let index = Index::build(source.document);
    let mut writer = Writer::new(source, &index, Images::Inline);
    let mut body = writer.title();
    body.push_str(&writer.blocks(children(source.document)));
    let has_bibliography = body.contains("class=\"references\"");
    if !has_bibliography && !index.cited.is_empty() {
        body.push_str(&writer.bibliography());
    }
    body.push_str(&writer.footnote_list());
    let language = crate::core::languages::get(&source.settings.language)
        .bcp47
        .clone();
    let title = escape(&source.settings.metadata.title);
    let html = format!(
        "<!DOCTYPE html>\n<html lang=\"{language}\">\n<head>\n<meta charset=\"utf-8\"/>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"/>\n<title>{title}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n{body}</body>\n</html>\n"
    );
    let mut warnings = writer.warnings;
    warnings.sort();
    warnings.dedup();
    (html, warnings)
}
