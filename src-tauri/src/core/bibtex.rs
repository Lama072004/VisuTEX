//! Minimaler, robuster BibTeX-Parser für die Zitatauswahl und zum Einfügen
//! von Zotero-Einträgen in die Projekt-.bib-Datei.

use super::import::latex_to_plain_text;
use super::import::read_group;
use serde::Serialize;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BibEntry {
    pub key: String,
    pub entry_type: String,
    pub title: String,
    pub author: String,
    pub year: String,
    pub container: String,
    /// Unveränderter Quelltext des Eintrags.
    pub raw: String,
}

fn field_value(source: &str, start: usize) -> Option<(String, usize)> {
    let bytes = source.as_bytes();
    let mut index = start;
    let mut value = String::new();
    loop {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        match bytes.get(index)? {
            b'{' => {
                let (content, end) = read_group(source, index, b'{', b'}')?;
                value.push_str(content);
                index = end;
            }
            b'"' => {
                let mut depth = 0;
                let mut end = index + 1;
                while end < bytes.len() {
                    match bytes[end] {
                        b'\\' => end += 1,
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        b'"' if depth == 0 => break,
                        _ => {}
                    }
                    end += 1;
                }
                value.push_str(source.get(index + 1..end)?);
                index = end + 1;
            }
            _ => {
                let end = source[index..]
                    .find(|c: char| {
                        c == ',' || c == '}' || c == ')' || c == '#' || c.is_whitespace()
                    })
                    .map(|i| index + i)
                    .unwrap_or(bytes.len());
                value.push_str(&source[index..end]);
                index = end;
            }
        }
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if bytes.get(index) == Some(&b'#') {
            index += 1;
            continue;
        }
        return Some((value, index));
    }
}

/// Parst alle Einträge einer .bib-Datei (Kommentare/@string/@preamble werden übersprungen).
pub fn parse(source: &str) -> Vec<BibEntry> {
    let mut entries = Vec::new();
    let bytes = source.as_bytes();
    let mut index = 0;
    while let Some(offset) = source[index..].find('@') {
        let start = index + offset;
        let type_end = source[start + 1..]
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
            .map(|i| start + 1 + i)
            .unwrap_or(bytes.len());
        let entry_type = source[start + 1..type_end].to_ascii_lowercase();
        let mut open = type_end;
        while open < bytes.len() && bytes[open].is_ascii_whitespace() {
            open += 1;
        }
        let (body, end) = match bytes.get(open) {
            Some(b'{') => match read_group(source, open, b'{', b'}') {
                Some(group) => group,
                None => break,
            },
            Some(b'(') => match read_group(source, open, b'(', b')') {
                Some(group) => group,
                None => break,
            },
            _ => {
                index = start + 1;
                continue;
            }
        };
        index = end;
        if matches!(entry_type.as_str(), "comment" | "string" | "preamble") || entry_type.is_empty()
        {
            continue;
        }
        let Some(comma) = body.find(',') else {
            continue;
        };
        let key = body[..comma].trim().to_string();
        if key.is_empty() {
            continue;
        }
        let mut fields: Vec<(String, String)> = Vec::new();
        let mut cursor = comma + 1;
        while cursor < body.len() {
            let rest = &body[cursor..];
            let Some(equals) = rest.find('=') else { break };
            let name = rest[..equals]
                .trim()
                .trim_start_matches(',')
                .trim()
                .to_ascii_lowercase();
            let Some((value, value_end)) = field_value(body, cursor + equals + 1) else {
                break;
            };
            fields.push((name, value));
            cursor = value_end;
            while cursor < body.len()
                && (body.as_bytes()[cursor] == b','
                    || body.as_bytes()[cursor].is_ascii_whitespace())
            {
                cursor += 1;
            }
        }
        let get = |name: &str| -> String {
            fields
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, value)| latex_to_plain_text(value))
                .unwrap_or_default()
        };
        let year = {
            let year = get("year");
            if year.is_empty() {
                get("date").chars().take(4).collect()
            } else {
                year
            }
        };
        let container = [
            get("journal"),
            get("journaltitle"),
            get("booktitle"),
            get("publisher"),
            get("school"),
            get("institution"),
        ]
        .into_iter()
        .find(|value| !value.is_empty())
        .unwrap_or_default();
        entries.push(BibEntry {
            key,
            entry_type,
            title: get("title"),
            author: get("author").replace(" and ", "; "),
            year,
            container,
            raw: source[start..end].to_string(),
        });
    }
    entries
}

/// Hängt neue Einträge an, deren Schlüssel noch nicht existieren.
/// Liefert (neuer Inhalt, hinzugefügte Schlüssel, bereits vorhandene Schlüssel).
pub fn merge(existing: &str, additions: &str) -> (String, Vec<String>, Vec<String>) {
    let known: Vec<String> = parse(existing).into_iter().map(|entry| entry.key).collect();
    let mut result = existing.trim_end().to_string();
    let mut added = Vec::new();
    let mut skipped = Vec::new();
    for entry in parse(additions) {
        if known.contains(&entry.key) || added.contains(&entry.key) {
            skipped.push(entry.key);
            continue;
        }
        if !result.is_empty() {
            result.push_str("\n\n");
        }
        result.push_str(entry.raw.trim());
        added.push(entry.key);
    }
    result.push('\n');
    (result, added, skipped)
}

/// Treffer der Zitatsuche beim Tippen.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BibHit {
    pub key: String,
    pub author: String,
    pub year: String,
    pub title: String,
    pub entry_type: String,
}

/// Kleinschreibung, Umlaute und Akzente gefaltet: „Müller“, „Mueller“ und „Muller“ treffen sich.
fn fold(text: &str) -> String {
    let mut out = String::new();
    for c in text.to_lowercase().chars() {
        match c {
            'ä' => out.push('a'),
            'ö' => out.push('o'),
            'ü' => out.push('u'),
            'ß' => out.push_str("ss"),
            'á' | 'à' | 'â' | 'ã' | 'å' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ó' | 'ò' | 'ô' | 'õ' | 'ø' => out.push('o'),
            'ú' | 'ù' | 'û' => out.push('u'),
            'ç' | 'č' | 'ć' => out.push('c'),
            'š' | 'ś' => out.push('s'),
            'ž' | 'ź' | 'ż' => out.push('z'),
            'ñ' | 'ń' => out.push('n'),
            'ł' => out.push('l'),
            '{' | '}' | '\\' | '"' => {}
            c => out.push(c),
        }
    }
    // ausgeschriebene Umlaute („mueller“) wie die Umlaute selbst behandeln
    out.replace("ae", "a").replace("oe", "o").replace("ue", "u")
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

/// Bewertet ein Anfragewort: Schlüssel vor Nachname vor Jahr vor Titelwort vor Teilstring.
fn score_word(word: &str, key: &str, author: &str, year: &str, rest: &str) -> u32 {
    if key.starts_with(word) {
        50
    } else if words(author).any(|name| name.starts_with(word)) {
        40
    } else if year == word {
        30
    } else if words(rest).any(|other| other.starts_with(word)) {
        20
    } else if [key, author, rest].iter().any(|field| field.contains(word)) {
        5
    } else {
        0
    }
}

/// Alle Anfragewörter müssen vorkommen; ohne Anfrage die ersten Einträge in Dateireihenfolge.
pub fn search(entries: &[BibEntry], query: &str, limit: usize) -> Vec<BibHit> {
    let query = fold(query);
    let wanted: Vec<&str> = words(&query).collect();
    let mut hits: Vec<(u32, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            if wanted.is_empty() {
                return Some((0, index));
            }
            let key = fold(&entry.key);
            let author = fold(&entry.author);
            let rest = fold(&format!("{} {}", entry.title, entry.container));
            let mut total = 0;
            for word in &wanted {
                let score = score_word(word, &key, &author, &entry.year, &rest);
                if score == 0 {
                    return None;
                }
                total += score;
            }
            Some((total, index))
        })
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    hits.into_iter()
        .take(limit)
        .filter_map(|(_, index)| entries.get(index))
        .map(|entry| BibHit {
            key: entry.key.clone(),
            author: entry.author.clone(),
            year: entry.year.clone(),
            title: entry.title.clone(),
            entry_type: entry.entry_type.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
% Kommentar
@string{aw = "Addison-Wesley"}
@book{knuth1984,
  author = {Donald E. Knuth and Duane Bibby},
  title = {The {\TeX}book},
  publisher = aw,
  year = 1984
}
@article{m{\"u}ller_2020, title="Schutz in {\"O}sterreich", journal = {E \& I}, date = {2020-05-01}, author = {M{\"u}ller, Anna}}
"#;

    #[test]
    fn parses_entries_with_braces_quotes_and_macros() {
        let entries = parse(SAMPLE);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].key, "knuth1984");
        assert_eq!(entries[0].title, "The TeXbook");
        assert_eq!(entries[0].author, "Donald E. Knuth; Duane Bibby");
        assert_eq!(entries[0].year, "1984");
        assert_eq!(entries[1].title, "Schutz in Österreich");
        assert_eq!(entries[1].year, "2020");
        assert_eq!(entries[1].container, "E & I");
        assert_eq!(entries[1].author, "Müller, Anna");
    }

    #[test]
    fn merge_skips_existing_keys() {
        let (merged, added, skipped) = merge(
            SAMPLE,
            "@misc{knuth1984, title={x}}\n@misc{neu, title={Neu}}",
        );
        assert_eq!(added, vec!["neu"]);
        assert_eq!(skipped, vec!["knuth1984"]);
        assert!(merged.ends_with("@misc{neu, title={Neu}}\n"));
    }

    #[test]
    fn search_ranks_key_author_year_and_title() {
        let entries = parse(
            "@book{knuth1984, title={The TeXbook}, author={Donald E. Knuth}, year={1984}}\n\
             @article{muller2020, title={Messung von Strom}, author={M{\\\"u}ller, Hans}, year={2020}}\n\
             @article{alt, title={Über Müller und Meier}, author={Anna Meier}, year={2020}}",
        );
        let keys = |query: &str| {
            search(&entries, query, 10)
                .into_iter()
                .map(|hit| hit.key)
                .collect::<Vec<_>>()
        };
        assert_eq!(keys("knu"), ["knuth1984"]);
        // Umlaut, ausgeschrieben und ohne Punkte
        for query in ["müller", "Mueller", "muller"] {
            assert_eq!(keys(query), ["muller2020", "alt"], "{query}");
        }
        assert_eq!(keys("meier 2020"), ["alt"]);
        assert_eq!(keys("strom hans"), ["muller2020"]);
        assert_eq!(keys(""), ["knuth1984", "muller2020", "alt"]);
        assert!(keys("nichtda").is_empty());
        assert_eq!(search(&entries, "", 1).len(), 1);
    }
}
