//! Markdown-Ausgabe (CommonMark mit Tabellen, `$…$`-Formeln und Fußnoten).

use super::{citation_text, heading_level, quantity_text, references, Index, Source};
use crate::core::export::{attr_str, children, node_type};
use serde_json::Value;

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

struct Writer<'a> {
    source: &'a Source<'a>,
    index: &'a Index,
    footnotes: Vec<String>,
    heading: usize,
    warnings: Vec<String>,
}

impl Writer<'_> {
    fn inline(&mut self, nodes: &[Value]) -> String {
        let mut out = String::new();
        for node in nodes {
            match node_type(node) {
                "text" => out.push_str(&self.text(node)),
                "dataValue" => out.push_str(&escape(&attr_str(node, "text"))),
                "hardBreak" => out.push_str("\\\n"),
                "inlineMath" => out.push_str(&format!("${}$", attr_str(node, "latex"))),
                "quantity" => out.push_str(&escape(&quantity_text(node))),
                "citation" => out.push_str(&escape(&citation_text(
                    self.source,
                    self.index,
                    &attr_str(node, "keys"),
                ))),
                "crossReference" => {
                    let label = attr_str(node, "label");
                    let shown = self.index.labels.get(label.trim()).cloned();
                    out.push_str(&shown.unwrap_or_else(|| "??".into()));
                }
                "footnote" => {
                    self.footnotes.push(attr_str(node, "text"));
                    out.push_str(&format!("[^{}]", self.footnotes.len()));
                }
                "acronym" => {
                    let short = attr_str(node, "short");
                    out.push_str(&escape(&if short.is_empty() {
                        attr_str(node, "key")
                    } else {
                        short
                    }));
                }
                "glossaryTerm" => out.push_str(&escape(&attr_str(node, "name"))),
                "rawLatexInline" => {
                    out.push_str(&format!("`{}`", attr_str(node, "latex").replace('`', "'")))
                }
                _ => out.push_str(&self.inline(children(node))),
            }
        }
        out
    }

    fn text(&mut self, node: &Value) -> String {
        let raw = node.get("text").and_then(Value::as_str).unwrap_or("");
        let marks: Vec<&Value> = node
            .get("marks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .collect();
        if marks.iter().any(|mark| node_type(mark) == "code") {
            return format!("`{}`", raw.replace('`', "'"));
        }
        // Leerzeichen am Rand gehören vor bzw. hinter die Auszeichnung
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return raw.to_string();
        }
        let lead = &raw[..raw.len() - raw.trim_start().len()];
        let tail = &raw[raw.trim_end().len()..];
        let mut text = escape(trimmed);
        for mark in marks {
            text = match node_type(mark) {
                "bold" => format!("**{text}**"),
                "italic" => format!("*{text}*"),
                "strike" => format!("~~{text}~~"),
                "subscript" => format!("<sub>{text}</sub>"),
                "superscript" => format!("<sup>{text}</sup>"),
                "link" => {
                    let href = attr_str(mark, "href");
                    format!("[{text}]({})", href.replace([' ', '(', ')'], ""))
                }
                _ => text,
            };
        }
        format!("{lead}{text}{tail}")
    }

    fn cell(&mut self, cell: &Value) -> String {
        children(cell)
            .iter()
            .map(|child| self.inline(children(child)))
            .collect::<Vec<_>>()
            .join(" ")
            .replace('\n', " ")
    }

    fn table(&mut self, node: &Value) -> String {
        let rows: Vec<Vec<String>> = children(node)
            .iter()
            .map(|row| children(row).iter().map(|cell| self.cell(cell)).collect())
            .collect();
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return String::new();
        }
        let mut out = String::new();
        for (index, row) in rows.iter().enumerate() {
            let cells: Vec<&str> = (0..columns)
                .map(|i| row.get(i).map_or("", String::as_str))
                .collect();
            out.push_str(&format!("| {} |\n", cells.join(" | ")));
            if index == 0 {
                out.push_str(&format!("|{}\n", " --- |".repeat(columns)));
            }
        }
        out
    }

    fn caption(&self, node: &Value, name: &str) -> String {
        let caption = attr_str(node, "caption");
        if caption.trim().is_empty() {
            return String::new();
        }
        let number = self.index.labels.get(attr_str(node, "label").trim());
        let prefix = number.map(|n| format!("{name} {n}: ")).unwrap_or_default();
        format!("*{prefix}{}*\n", escape(&caption))
    }

    fn blocks(&mut self, nodes: &[Value]) -> String {
        let parts: Vec<String> = nodes
            .iter()
            .map(|node| self.block(node))
            .filter(|part| !part.trim().is_empty())
            .map(|part| part.trim_end().to_string())
            .collect();
        parts.join("\n\n")
    }

    fn block(&mut self, node: &Value) -> String {
        match node_type(node) {
            "paragraph" => self.inline(children(node)),
            "heading" => {
                let number = self
                    .index
                    .headings
                    .get(self.heading)
                    .map(|(_, number, ..)| number.clone())
                    .unwrap_or_default();
                self.heading += 1;
                let level = usize::from(heading_level(node)) + 1;
                let text = self.inline(children(node));
                format!("{} {number} {text}", "#".repeat(level.min(6))).replace("  ", " ")
            }
            "blockquote" => self
                .blocks(children(node))
                .lines()
                .map(|line| format!("> {line}"))
                .collect::<Vec<_>>()
                .join("\n"),
            "bulletList" | "orderedList" => {
                let ordered = node_type(node) == "orderedList";
                children(node)
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        let marker = if ordered {
                            format!("{}. ", index + 1)
                        } else {
                            "- ".into()
                        };
                        let indent = " ".repeat(marker.len());
                        let body = self.blocks(children(item));
                        let body = body.replace('\n', &format!("\n{indent}"));
                        format!("{marker}{body}")
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            "codeBlock" => {
                let code: String = children(node)
                    .iter()
                    .filter_map(|child| child.get("text").and_then(Value::as_str))
                    .collect();
                format!("```\n{code}\n```")
            }
            "horizontalRule" => "---".into(),
            "image" => format!(
                "![{}]({})\n{}",
                escape(&attr_str(node, "caption")),
                attr_str(node, "latexPath").replace(' ', "%20"),
                self.caption(node, "Abbildung")
            ),
            "subfigures" => {
                let items = node
                    .get("attrs")
                    .and_then(|a| a.get("items"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let mut out: String = items
                    .iter()
                    .filter_map(|item| item.get("latexPath").and_then(Value::as_str))
                    .map(|path| format!("![]({}) ", path.replace(' ', "%20")))
                    .collect();
                out.push('\n');
                out.push_str(&self.caption(node, "Abbildung"));
                out
            }
            "tikzBlock" => format!(
                "```latex\n{}\n```\n{}",
                attr_str(node, "code"),
                self.caption(node, "Abbildung")
            ),
            "table" => {
                let table = self.table(node);
                format!("{table}\n{}", self.caption(node, "Tabelle"))
            }
            "mathBlock" => format!("$$\n{}\n$$", attr_str(node, "latex")),
            "rawLatexBlock" => {
                self.warnings
                    .push("Roh-LaTeX steht als Code in der Ausgabe.".into());
                format!("```latex\n{}\n```", attr_str(node, "rawLatex"))
            }
            "titlePage" | "maketitle" | "pageBreak" | "verticalSpace" | "appendixMarker" => {
                String::new()
            }
            "directoryBlock" if attr_str(node, "kind") == "bibliography" => self.bibliography(),
            "directoryBlock" => String::new(),
            _ => self.blocks(children(node)),
        }
    }

    fn bibliography(&mut self) -> String {
        references(self.source, self.index)
            .iter()
            .enumerate()
            .map(|(i, (_, text))| format!("{}. {}", i + 1, escape(text)))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn document(source: &Source) -> (String, Vec<String>) {
    let index = Index::build(source.document);
    let mut writer = Writer {
        source,
        index: &index,
        footnotes: Vec::new(),
        heading: 0,
        warnings: Vec::new(),
    };
    let mut out = String::new();
    let metadata = &source.settings.metadata;
    if !metadata.title.trim().is_empty() {
        out.push_str(&format!("# {}\n\n", escape(&metadata.title)));
    }
    if !metadata.author.trim().is_empty() {
        out.push_str(&format!("*{}*\n\n", escape(&metadata.author)));
    }
    out.push_str(&writer.blocks(children(source.document)));
    out.push('\n');
    let listed = children(source.document).iter().any(|node| {
        node_type(node) == "directoryBlock" && attr_str(node, "kind") == "bibliography"
    });
    if !listed && !index.cited.is_empty() {
        out.push('\n');
        out.push_str(&writer.bibliography());
        out.push('\n');
    }
    if !writer.footnotes.is_empty() {
        out.push('\n');
        for (i, text) in writer.footnotes.iter().enumerate() {
            out.push_str(&format!("[^{}]: {}\n", i + 1, escape(text)));
        }
    }
    let mut warnings = writer.warnings;
    warnings.sort();
    warnings.dedup();
    (out, warnings)
}
