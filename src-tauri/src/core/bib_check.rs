//! Literaturansicht: prüft eine `.bib` auf doppelte und unvollständige Einträge und darauf, was
//! im Dokument zitiert wird.

use super::bibtex::BibEntry;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LiteratureEntry {
    pub key: String,
    pub entry_type: String,
    pub author: String,
    pub year: String,
    pub title: String,
    pub container: String,
    /// im Dokument zitiert
    pub cited: bool,
    /// fehlende Pflichtfelder (BibTeX-Namen)
    pub missing: Vec<&'static str>,
    /// Schlüssel weiterer Einträge, die dasselbe Werk meinen dürften
    pub duplicates: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LiteratureReport {
    pub entries: Vec<LiteratureEntry>,
    /// im Dokument zitiert, aber nicht in der Datei
    pub unknown: Vec<String>,
}

/// Wert eines Felds im Quelltext eines Eintrags (grob: `name = {…}` oder `name = "…"`).
fn field(raw: &str, name: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let before = lower[..at].chars().next_back();
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let Some(value) = raw[at + name.len()..].trim_start().strip_prefix('=') else {
            continue;
        };
        let value: String = value
            .trim_start()
            .trim_start_matches(['{', '"'])
            .chars()
            .take_while(|c| !matches!(c, '}' | '"' | ',' | '\n'))
            .collect();
        let value = value.trim().to_string();
        return (!value.is_empty()).then_some(value);
    }
    None
}

/// Pflichtfelder je Eintragsart; `a|b` heißt: eines von beiden.
fn required(entry_type: &str) -> &'static [&'static str] {
    match entry_type.to_ascii_lowercase().as_str() {
        "article" => &["author", "title", "journal|journaltitle", "year|date"],
        "book" => &["author|editor", "title", "publisher", "year|date"],
        "inproceedings" | "conference" | "incollection" => {
            &["author", "title", "booktitle", "year|date"]
        }
        "phdthesis" | "mastersthesis" => &["author", "title", "school|institution", "year|date"],
        "techreport" => &["author", "title", "institution", "year|date"],
        "online" | "electronic" | "www" => &["title", "url"],
        _ => &["title"],
    }
}

/// Titel für den Vergleich: nur Buchstaben und Ziffern, klein.
fn normalized_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn report(entries: &[BibEntry], cited: &[String]) -> LiteratureReport {
    let cited: BTreeSet<&str> = cited.iter().map(String::as_str).collect();
    // gleiche Werke: gleicher Schlüssel, gleiche DOI oder gleicher Titel im selben Jahr
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, entry) in entries.iter().enumerate() {
        groups
            .entry(format!("k{}", entry.key))
            .or_default()
            .push(index);
        if let Some(doi) = field(&entry.raw, "doi") {
            groups
                .entry(format!("d{}", doi.to_ascii_lowercase()))
                .or_default()
                .push(index);
        }
        let title = normalized_title(&entry.title);
        if title.len() >= 10 {
            groups
                .entry(format!("t{title} {}", entry.year))
                .or_default()
                .push(index);
        }
    }
    let mut duplicates: Vec<BTreeSet<String>> = vec![BTreeSet::new(); entries.len()];
    for members in groups.values().filter(|members| members.len() > 1) {
        for &a in members {
            for &b in members {
                if a != b {
                    duplicates[a].insert(entries[b].key.clone());
                }
            }
        }
    }
    let list = entries
        .iter()
        .zip(duplicates)
        .map(|(entry, duplicates)| LiteratureEntry {
            key: entry.key.clone(),
            entry_type: entry.entry_type.clone(),
            author: entry.author.clone(),
            year: entry.year.clone(),
            title: entry.title.clone(),
            container: entry.container.clone(),
            cited: cited.contains(entry.key.as_str()),
            missing: required(&entry.entry_type)
                .iter()
                .filter(|names| {
                    names
                        .split('|')
                        .all(|name| field(&entry.raw, name).is_none())
                })
                .copied()
                .collect(),
            duplicates: duplicates.into_iter().collect(),
        })
        .collect();
    let known: BTreeSet<&str> = entries.iter().map(|entry| entry.key.as_str()).collect();
    LiteratureReport {
        entries: list,
        unknown: cited
            .into_iter()
            .filter(|key| !known.contains(key))
            .map(str::to_string)
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_duplicates_missing_fields_and_citations() {
        let entries = crate::core::bibtex::parse(
            "@article{a, author={X Y}, title={Schutz in Netzen heute}, journal={J}, year={2020}, doi={10.1/AB}}\n\
             @article{b, author={X Y}, title={Schutz in Netzen, heute!}, year={2020}}\n\
             @misc{c, title={Anderes}, DOI = \"10.1/ab\"}\n\
             @book{d, editor={E}, title={Buch mit Titel}, publisher={P}, date={2001-01-01}}\n\
             @online{e, title={Seite}}",
        );
        let report = report(&entries, &["a".into(), "fehlt".into()]);
        let by = |key: &str| report.entries.iter().find(|e| e.key == key).expect(key);
        assert!(by("a").cited && !by("b").cited);
        assert_eq!(by("a").duplicates, ["b", "c"]);
        assert_eq!(by("b").duplicates, ["a"]);
        assert_eq!(by("b").missing, ["journal|journaltitle"]);
        assert!(by("d").missing.is_empty() && by("d").duplicates.is_empty());
        assert_eq!(by("e").missing, ["url"]);
        assert_eq!(report.unknown, ["fehlt"]);
        // „booktitle“ zählt nicht als „title“
        assert_eq!(field("@x{k, booktitle={B}}", "title"), None);
    }
}
