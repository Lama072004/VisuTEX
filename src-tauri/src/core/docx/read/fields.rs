//! Word-Felder beim Import: Anfang/Trennung/Ende (`w:fldChar`, `w:fldSimple`), Verzeichnisse,
//! Querverweise, Hyperlinks, Beschriftungsnummern und die VisuTeX-eigenen `ADDIN VISUTEX_*`-Felder.
//! Grenzen: höchstens `MAX_FIELDS` offene Felder (tiefere nur gezählt), Anfang/Ende unausgeglichen →
//! offene Felder enden mit dem Absatz (`lenient_fields`, siehe `paragraph`).

use super::{
    safe_link, toc_kind, Builder, Field, FieldKind, Reader, RunContext, MAX_FIELDS, SEQ_MARK,
};
use crate::core::escape::is_valid_key;
use serde_json::json;

impl Reader<'_, '_, '_> {
    pub(super) fn field_begin(&mut self) {
        if self.fields.len() < MAX_FIELDS && self.field_overflow == 0 {
            self.fields.push(Field {
                instruction: String::new(),
                separated: false,
                kind: FieldKind::Plain,
                result: String::new(),
            });
        } else {
            // nur zählen, damit das passende Ende nicht ein äußeres Feld schließt
            self.field_overflow += 1;
            self.warnings
                .add("Zu tief verschachtelte Felder – Ergebnis als Text übernommen");
        }
    }

    pub(super) fn field_separate(&mut self, context: &RunContext, out: &mut Builder) {
        if self.field_overflow > 0 {
            return;
        }
        let outer_suppressing = self
            .fields
            .iter()
            .rev()
            .skip(1)
            .any(|field| !field.separated || field.kind == FieldKind::Suppress);
        let Some(field) = self.fields.last_mut() else {
            return;
        };
        if field.separated {
            return;
        }
        field.separated = true;
        let instruction = field.instruction.trim().to_string();
        let mut words = instruction.split_whitespace();
        let name = words.next().unwrap_or("").to_ascii_uppercase();
        let argument = words.next().unwrap_or("").trim_matches('"').to_string();
        let addin = name == "ADDIN";
        let citation =
            (addin && argument == "VISUTEX_CITE").then(|| visutex_citation(&instruction));
        field.kind = match name.as_str() {
            "TOC" => FieldKind::Suppress,
            "REF" | "PAGEREF" if !argument.is_empty() => FieldKind::Reference {
                bookmark: argument.clone(),
                kind: if name == "PAGEREF" { "pageref" } else { "ref" }.into(),
            },
            "HYPERLINK" if safe_link(&argument) => FieldKind::Hyperlink(argument.clone()),
            "SEQ" if !argument.is_empty() => FieldKind::Sequence(argument.clone()),
            // VisuTeX-eigene Felder (Export): Ergebnis ist nur die Anzeige für Word. Nur bei genau
            // diesen Namen – und ein Zitat nur mit gültigen Schlüsseln, sonst bleibt der Text.
            "ADDIN"
                if matches!(
                    argument.as_str(),
                    "VISUTEX_BIBLIOGRAPHY" | "VISUTEX_ACRONYMS"
                ) =>
            {
                FieldKind::Suppress
            }
            "ADDIN" if matches!(&citation, Some(Some(_))) => FieldKind::Suppress,
            _ => FieldKind::Plain,
        };
        if outer_suppressing {
            return;
        }
        match name.as_str() {
            "TOC" => {
                let kind = toc_kind(&instruction);
                out.block(json!({ "type": "directoryBlock", "attrs": { "kind": kind } }));
            }
            "ADDIN" if argument == "VISUTEX_BIBLIOGRAPHY" => {
                out.block(json!({ "type": "directoryBlock", "attrs": { "kind": "bibliography" } }));
            }
            "ADDIN" if argument == "VISUTEX_ACRONYMS" => {
                out.block(json!({ "type": "directoryBlock", "attrs": { "kind": "acronyms" } }));
            }
            "ADDIN" if argument == "VISUTEX_CITE" => match citation.flatten() {
                Some((command, keys)) => {
                    let marks = self.context_marks(context);
                    out.node(
                        json!({
                            "type": "citation",
                            "attrs": { "keys": keys, "command": command, "prenote": "", "postnote": "" }
                        }),
                        marks,
                    );
                }
                None => self
                    .warnings
                    .add("Zitatfeld ohne gültigen Literaturschlüssel als Text übernommen"),
            },
            "ADDIN" if instruction.contains("ZOTERO_ITEM") || instruction.contains("Mendeley") => {
                self.warnings.add(
                    "Zitate aus Zotero oder einem anderen Literaturprogramm als Text übernommen (Literatur über Zotero neu einfügen)",
                );
            }
            "ADDIN"
                if instruction.contains("ZOTERO_BIBL")
                    || instruction.contains("CSL_BIBLIOGRAPHY") =>
            {
                self.warnings.add(
                    "Literaturverzeichnis aus Zotero oder einem anderen Literaturprogramm als Text übernommen",
                );
            }
            _ => {}
        }
    }

    pub(super) fn field_end(&mut self, context: &RunContext, out: &mut Builder) {
        if self.field_overflow > 0 {
            self.field_overflow -= 1;
            return;
        }
        let Some(field) = self.fields.pop() else {
            return;
        };
        if !field.separated {
            // Feld ohne Ergebnisteil (z. B. nur Anweisung) – nichts zu tun
            return;
        }
        if self.suppressing() {
            return;
        }
        match field.kind {
            FieldKind::Reference { bookmark, kind } => {
                let marks = self.context_marks(context);
                out.node(
                    json!({
                        "type": "crossReference",
                        "attrs": { "label": "", "kind": kind, "_bookmark": bookmark, "_fallback": field.result }
                    }),
                    marks,
                );
            }
            FieldKind::Sequence(name) => {
                if out.sequence.is_none() {
                    out.sequence = Some(name);
                    out.current().push(json!({ "type": SEQ_MARK }));
                }
            }
            _ => {}
        }
    }
}

/// `ADDIN VISUTEX_CITE <befehl> <schlüssel,…>` → (Befehl, gültige Schlüssel); `None` ohne
/// gültigen Schlüssel.
fn visutex_citation(instruction: &str) -> Option<(&'static str, String)> {
    let rest: Vec<&str> = instruction.split_whitespace().skip(2).collect();
    let command = rest
        .first()
        .and_then(|command| {
            ["cite", "citep", "citet", "citeauthor", "citeyear", "nocite"]
                .into_iter()
                .find(|known| known == command)
        })
        .unwrap_or("cite");
    let keys: Vec<&str> = rest
        .get(1)
        .copied()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|key| is_valid_key(key))
        .collect();
    (!keys.is_empty()).then(|| (command, keys.join(",")))
}
