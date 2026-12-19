//! Autoren nachverfolgter Änderungen (Word-Import): Name → kurzes Kürzel (`BT`, `BT2` …).
//!
//! Nachschlagen und Vergeben in konstanter Zeit (Name- und Kürzeltabelle, nächster Zähler je
//! Initialen) – eine präparierte Datei mit sehr vielen Autoren gleicher Initialen kostet so nur
//! linear viel Zeit (früher kubisch).

use crate::core::settings::is_review_author_id;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Default)]
pub struct Authors {
    /// (Name, Kürzel) in Reihenfolge des ersten Auftretens
    list: Vec<(String, String)>,
    by_name: HashMap<String, usize>,
    ids: HashSet<String>,
    /// Initialen → nächster zu versuchender Zähler
    next: HashMap<String, usize>,
}

impl Authors {
    /// Kürzel zu einem Namen (legt es beim ersten Auftreten an).
    pub fn id(&mut self, name: &str) -> String {
        let name = name.trim();
        if let Some(&index) = self.by_name.get(name) {
            if let Some((_, id)) = self.list.get(index) {
                return id.clone();
            }
        }
        let mut initials: String = name
            .split(|c: char| c.is_whitespace() || c == '-' || c == '.')
            .filter_map(|part| part.chars().find(|c| c.is_alphanumeric()))
            .flat_map(char::to_uppercase)
            .map(|c| match c {
                'Ä' => 'A',
                'Ö' => 'O',
                'Ü' => 'U',
                other => other,
            })
            .filter(char::is_ascii_alphanumeric)
            .take(8)
            .collect();
        if initials.is_empty() {
            initials = "A".into();
        }
        let id = self.free_id(&initials);
        self.ids.insert(id.clone());
        self.by_name.insert(name.to_string(), self.list.len());
        self.list.push((name.to_string(), id.clone()));
        id
    }

    fn free_id(&mut self, initials: &str) -> String {
        if !self.ids.contains(initials) && is_review_author_id(initials) {
            return initials.to_string();
        }
        let base = if is_review_author_id(&format!("{initials}2")) {
            initials.to_string()
        } else {
            "A".to_string()
        };
        let counter = self.next.entry(base.clone()).or_insert(2);
        loop {
            let candidate = format!("{base}{counter}");
            *counter += 1;
            if !self.ids.contains(&candidate) {
                return candidate;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// (Name, Kürzel) in Reihenfolge des ersten Auftretens.
    pub fn iter(&self) -> impl Iterator<Item = &(String, String)> {
        self.list.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_short_unique_and_stable() {
        let mut authors = Authors::default();
        assert_eq!(authors.id("Bea Treuer"), "BT");
        assert_eq!(authors.id("Bernd Tal"), "BT2");
        assert_eq!(authors.id(" Bea Treuer "), "BT");
        assert_eq!(authors.id(""), "A");
        assert_eq!(authors.id("  "), "A");
        assert_eq!(authors.id("A2"), "A2");
        assert_eq!(authors.id("?"), "A3");
        let names: Vec<&str> = authors.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["Bea Treuer", "Bernd Tal", "", "A2", "?"]);
    }

    #[test]
    fn many_authors_with_same_initials_stay_fast() {
        let mut authors = Authors::default();
        let started = std::time::Instant::now();
        for index in 0..50_000 {
            authors.id(&format!("Bea Treuer{index}"));
        }
        let ids: HashSet<String> = authors.iter().map(|(_, id)| id.clone()).collect();
        assert_eq!(ids.len(), 50_000);
        assert!(ids.iter().all(|id| is_review_author_id(id)));
        assert!(started.elapsed().as_secs() < 10);
    }
}
