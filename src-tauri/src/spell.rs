//! Rechtschreibprüfung mit Hunspell-Wörterbüchern **vom System** (Entscheidung D-006: nichts wird
//! mitgeliefert), gelesen mit `spellbook`. Geprüft wird Fließtext, den die Oberfläche je Block
//! schickt (Formeln, Zitate, Code sind dort schon ausgeblendet). Ohne System-Wörterbücher (etwa
//! unter Windows ohne LibreOffice) lassen sich `.aff`/`.dic`-Dateien hinzufügen.

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const MAX_AFF: u64 = 5 * 1024 * 1024;
const MAX_DIC: u64 = 50 * 1024 * 1024;
/// Eigene Wörter des Projekts, eines je Zeile – reist mit dem Projektordner.
pub const PROJECT_WORDS: &str = "visutex-woerter.txt";
const USER_WORDS: &str = "woerter.txt";
const DICTIONARY_FOLDER: &str = "woerterbuecher";
/// Platzhalter der Oberfläche für Formeln, Zitate und andere Elemente im Text.
const ATOM: char = '\u{fffc}';

/// Ein unbekanntes Wort; Positionen in UTF-16-Einheiten (wie im Editor).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Miss {
    pub from: usize,
    pub to: usize,
    pub word: String,
}

struct Word<'a> {
    from: usize,
    to: usize,
    text: &'a str,
    /// Punkt direkt dahinter (Abkürzungen)
    dotted: bool,
}

/// Wörter eines Textes: Buchstaben mit Bindestrichen und Apostrophen; Adressen, Zahlenhaltiges und
/// Bruchstücke an Elementen (`￼`) werden übersprungen.
fn words(text: &str) -> Vec<Word<'_>> {
    let mut result = Vec::new();
    let mut utf16 = 0;
    for token in text.split_inclusive(char::is_whitespace) {
        let start = utf16;
        utf16 += token.chars().map(char::len_utf16).sum::<usize>();
        // Internetadressen, E-Mail, Pfade, Befehle
        if token.contains("://") || token.contains('@') || token.contains(['\\', '/', '_']) {
            continue;
        }
        let mut offset = start;
        let mut current: Option<(usize, usize)> = None;
        let mut chars = token.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            let inner = matches!(c, '-' | '\'' | '’')
                && current.is_some()
                && chars.peek().is_some_and(|(_, next)| next.is_alphabetic());
            if c.is_alphanumeric() || inner {
                current.get_or_insert((at, offset));
            } else if let Some((begin, from)) = current.take() {
                result.push(Word {
                    from,
                    to: offset,
                    text: &token[begin..at],
                    dotted: c == '.',
                });
            }
            if c == ATOM {
                current = None;
            }
            offset += c.len_utf16();
        }
        if let Some((begin, from)) = current {
            result.push(Word {
                from,
                to: offset,
                text: &token[begin..],
                dotted: false,
            });
        }
    }
    result
}

/// Wird dieses Wort gar nicht geprüft?
fn skipped(word: &str) -> bool {
    let mut letters = 0;
    let mut upper = 0;
    for c in word.chars() {
        if c.is_numeric() {
            return true;
        }
        if c.is_alphabetic() {
            letters += 1;
            if c.is_uppercase() {
                upper += 1;
            }
        }
    }
    // einzelne Buchstaben und kurze Großbuchstaben-Abkürzungen
    letters < 2 || (upper == letters && letters <= 5)
}

pub struct Checker {
    dictionary: spellbook::Dictionary,
}

impl Checker {
    pub fn new(aff: &str, dic: &str) -> Result<Self, String> {
        let dictionary = spellbook::Dictionary::new(aff, dic)
            .map_err(|error| format!("Das Wörterbuch ist nicht lesbar: {error}"))?;
        Ok(Self { dictionary })
    }

    fn known(&self, word: &str, dotted: bool, extra: &HashSet<String>) -> bool {
        let plain = word.replace('’', "'");
        if extra.contains(&plain) || extra.contains(&plain.to_lowercase()) {
            return true;
        }
        if self.dictionary.check(&plain) || (dotted && self.dictionary.check(&format!("{plain}.")))
        {
            return true;
        }
        // „Rust-Kern“: jeder Teil für sich
        plain.contains('-')
            && plain.split('-').all(|part| {
                skipped(part)
                    || extra.contains(part)
                    || extra.contains(&part.to_lowercase())
                    || self.dictionary.check(part)
            })
    }

    pub fn check(&self, text: &str, extra: &HashSet<String>) -> Vec<Miss> {
        words(text)
            .into_iter()
            .filter(|word| !skipped(word.text) && !self.known(word.text, word.dotted, extra))
            .map(|word| Miss {
                from: word.from,
                to: word.to,
                word: word.text.to_string(),
            })
            .collect()
    }

    pub fn suggest(&self, word: &str) -> Vec<String> {
        let mut suggestions = Vec::new();
        self.dictionary.suggest(word, &mut suggestions);
        suggestions.truncate(6);
        suggestions
    }
}

// ---------------------------------------------------------------- Wörterbücher finden und laden

/// Ordner, in denen Systeme und Programme Hunspell-Wörterbücher ablegen.
fn system_folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = [
        "/usr/share/hunspell",
        "/usr/share/myspell",
        "/usr/share/myspell/dicts",
        "/usr/local/share/hunspell",
        "/Library/Spelling",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    // LibreOffice unter Windows: je Sprache eine Erweiterung `dict-xx`
    for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
        let Some(base) = std::env::var_os(variable) else {
            continue;
        };
        let extensions = Path::new(&base).join("LibreOffice/share/extensions");
        for entry in std::fs::read_dir(extensions)
            .into_iter()
            .flatten()
            .flatten()
        {
            if entry.file_name().to_string_lossy().starts_with("dict-") {
                folders.push(entry.path());
            }
        }
    }
    folders
}

/// Passende `.aff`/`.dic` zur Sprache (`de-DE` → `de_DE`, sonst eine verwandte wie `de_DE_frami`,
/// zuletzt irgendeine derselben Sprache). Eigene Wörterbücher (`user`) gehen vor.
pub fn find_dictionary(user: &Path, bcp47: &str) -> Option<(PathBuf, PathBuf)> {
    let wanted = bcp47.replace('-', "_").to_lowercase();
    let language = wanted.split('_').next().unwrap_or("").to_string();
    let mut folders = vec![user.to_path_buf()];
    folders.extend(system_folders());
    let mut best: Option<(u8, PathBuf)> = None;
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        let mut names: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        names.sort();
        for path in names {
            if path.extension().and_then(|e| e.to_str()) != Some("aff")
                || !path.with_extension("dic").is_file()
            {
                continue;
            }
            let stem = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().replace('-', "_").to_lowercase())
                .unwrap_or_default();
            let rank = if stem == wanted {
                0
            } else if stem.starts_with(&wanted) {
                1
            } else if stem == language || stem.starts_with(&format!("{language}_")) {
                2
            } else {
                continue;
            };
            if best.as_ref().is_none_or(|(other, _)| rank < *other) {
                best = Some((rank, path));
            }
        }
    }
    best.map(|(_, aff)| {
        let dic = aff.with_extension("dic");
        (aff, dic)
    })
}

fn read_dictionary_file(path: &Path, limit: u64) -> Result<String, String> {
    let bytes = crate::pathguard::read_limited(path, limit)?;
    Ok(crate::core::encoding::decode(&bytes).0)
}

fn read_words(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Geladene Wörterbücher je Sprache (Laden dauert, deshalb einmal).
#[derive(Default)]
pub struct Spelling(Mutex<HashMap<String, Arc<Checker>>>);

impl Spelling {
    /// `None`: für die Sprache gibt es kein Wörterbuch.
    pub fn checker(&self, data: &Path, bcp47: &str) -> Result<Option<Arc<Checker>>, String> {
        let mut loaded = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(checker) = loaded.get(bcp47) {
            return Ok(Some(checker.clone()));
        }
        let Some((aff, dic)) = find_dictionary(&data.join(DICTIONARY_FOLDER), bcp47) else {
            return Ok(None);
        };
        let checker = Arc::new(Checker::new(
            &read_dictionary_file(&aff, MAX_AFF)?,
            &read_dictionary_file(&dic, MAX_DIC)?,
        )?);
        loaded.insert(bcp47.to_string(), checker.clone());
        Ok(Some(checker))
    }

    fn forget(&self) {
        if let Ok(mut loaded) = self.0.lock() {
            loaded.clear();
        }
    }
}

/// Eigene Wörter des Nutzers und des Projekts.
pub fn extra_words(data: &Path, project: Option<&Path>) -> HashSet<String> {
    let mut words: HashSet<String> = read_words(&data.join(USER_WORDS)).into_iter().collect();
    if let Some(project) = project {
        words.extend(read_words(&project.join(PROJECT_WORDS)));
    }
    words
}

/// Wort in das Benutzer- oder Projektwörterbuch aufnehmen (sortiert, ohne Doppelte).
pub fn add_word(data: &Path, project: Option<&Path>, word: &str) -> Result<(), String> {
    let word = word.trim();
    if word.is_empty() || word.len() > 200 || word.contains(char::is_whitespace) {
        return Err("Kein einzelnes Wort.".into());
    }
    let path = match project {
        Some(project) => project.join(PROJECT_WORDS),
        None => data.join(USER_WORDS),
    };
    let mut words = read_words(&path);
    if !words.iter().any(|existing| existing == word) {
        words.push(word.to_string());
        words.sort();
        crate::files::write_bytes_atomic(&path, format!("{}\n", words.join("\n")).as_bytes())?;
    }
    Ok(())
}

/// Wörterbuch-Erweiterung (`.oxt` von LibreOffice/OpenOffice, auch als `.zip`) übernehmen: jedes Paar `x.aff` +
/// `x.dic` darin wird geprüft und abgelegt (Trennmuster `hyph_*.dic` ohne `.aff` bleiben unbeachtet).
fn add_dictionary_package(
    data: &Path,
    source: &Path,
    spelling: &Spelling,
) -> Result<String, String> {
    use crate::core::docx::package::Package;
    const MAX_PACKAGE: u64 = 64 * 1024 * 1024;
    let size = std::fs::metadata(source)
        .map_err(|error| format!("„{}“ nicht lesbar: {error}", source.display()))?
        .len();
    if size > MAX_PACKAGE {
        return Err("Die Wörterbuch-Erweiterung ist zu groß.".into());
    }
    let bytes = std::fs::read(source).map_err(|error| error.to_string())?;
    let package = Package::open(&bytes).map_err(|_| {
        "Die Datei ist keine gültige Wörterbuch-Erweiterung (.oxt ist ein ZIP-Archiv).".to_string()
    })?;
    let names = package.names();
    let folder = data.join(DICTIONARY_FOLDER);
    let mut added = Vec::new();
    for aff_name in names.iter().filter(|name| name.ends_with(".aff")) {
        let stem = &aff_name[..aff_name.len() - ".aff".len()];
        let dic_name = format!("{stem}.dic");
        if !names.contains(&dic_name) {
            continue;
        }
        let (Some(aff), Some(dic)) = (package.bytes(aff_name)?, package.bytes(&dic_name)?) else {
            continue;
        };
        if aff.len() as u64 > MAX_AFF || dic.len() as u64 > MAX_DIC {
            continue;
        }
        let (Ok(aff_text), Ok(dic_text)) = (
            String::from_utf8(aff.clone()),
            String::from_utf8(dic.clone()),
        ) else {
            // andere Zeichensätze (SET ISO8859-1 …) liest das Wörterbuch nicht; solche Dateien überspringen
            continue;
        };
        if Checker::new(&aff_text, &dic_text).is_err() {
            continue;
        }
        let name = crate::images::sanitize_stem(stem.rsplit('/').next().unwrap_or(stem));
        crate::files::write_bytes_atomic(&folder.join(format!("{name}.aff")), &aff)?;
        crate::files::write_bytes_atomic(&folder.join(format!("{name}.dic")), &dic)?;
        added.push(name);
        if added.len() >= 12 {
            break;
        }
    }
    if added.is_empty() {
        return Err(
            "In der Erweiterung wurde kein lesbares Wörterbuch (.aff und .dic, UTF-8) gefunden."
                .into(),
        );
    }
    spelling.forget();
    Ok(added.join(", "))
}

/// Vom Nutzer gewähltes Wörterbuch übernehmen (`.aff` oder `.dic`, die zweite Datei daneben; auch `.oxt`).
pub fn add_dictionary(data: &Path, source: &Path, spelling: &Spelling) -> Result<String, String> {
    let extension = source
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if extension == "oxt" || extension == "zip" {
        return add_dictionary_package(data, source, spelling);
    }
    let (aff, dic) = (source.with_extension("aff"), source.with_extension("dic"));
    if !aff.is_file() || !dic.is_file() {
        return Err(
            "Ein Wörterbuch besteht aus zwei Dateien mit gleichem Namen: .aff und .dic.".into(),
        );
    }
    let aff_text = read_dictionary_file(&aff, MAX_AFF)?;
    let dic_text = read_dictionary_file(&dic, MAX_DIC)?;
    // nur lesbare Wörterbücher übernehmen
    Checker::new(&aff_text, &dic_text)?;
    let folder = data.join(DICTIONARY_FOLDER);
    let name = aff
        .file_stem()
        .map(|stem| crate::images::sanitize_stem(&stem.to_string_lossy()))
        .unwrap_or_else(|| "woerterbuch".into());
    for (from, extension) in [(&aff, "aff"), (&dic, "dic")] {
        let bytes = std::fs::read(from).map_err(|error| error.to_string())?;
        crate::files::write_bytes_atomic(&folder.join(format!("{name}.{extension}")), &bytes)?;
    }
    spelling.forget();
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_dictionaries_from_an_oxt_package() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("visutex-oxt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let oxt = root.join("dict.oxt");
        {
            let mut writer = zip::ZipWriter::new(std::fs::File::create(&oxt).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            for (name, body) in [
                ("dictionaries/de_XX.aff", AFF),
                ("dictionaries/de_XX.dic", DIC),
                ("dictionaries/hyph_de_XX.dic", "ISO8859-1\nNEXTLEVEL\n"),
                ("META-INF/manifest.xml", "<x/>"),
            ] {
                writer.start_file(name, options).unwrap();
                writer.write_all(body.as_bytes()).unwrap();
            }
            writer.finish().unwrap();
        }
        let spelling = Spelling::default();
        let names = add_dictionary(&root, &oxt, &spelling).unwrap();
        assert_eq!(names, "de_xx"); // Namen im Archiv werden klein geschrieben (die Suche vergleicht ohnehin klein)
        assert!(root.join(DICTIONARY_FOLDER).join("de_xx.aff").is_file());
        assert!(root.join(DICTIONARY_FOLDER).join("de_xx.dic").is_file());
        // ohne Wörterbuch im Archiv: verständliche Meldung
        let empty = root.join("leer.oxt");
        {
            let mut writer = zip::ZipWriter::new(std::fs::File::create(&empty).unwrap());
            writer
                .start_file("a.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"x").unwrap();
            writer.finish().unwrap();
        }
        assert!(add_dictionary(&root, &empty, &spelling)
            .unwrap_err()
            .contains("kein lesbares Wörterbuch"));
        assert!(add_dictionary(&root, &root.join("kaputt.oxt"), &spelling).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    const AFF: &str = "SET UTF-8\nSFX N Y 1\nSFX N 0 n e\n";
    const DIC: &str = "6\nHaus\nKern\nRust\nStraße/N\nbzw.\ngeht's\n";

    fn checker() -> Checker {
        Checker::new(AFF, DIC).expect("Wörterbuch")
    }

    fn misses(text: &str) -> Vec<(usize, usize, String)> {
        checker()
            .check(text, &HashSet::new())
            .into_iter()
            .map(|miss| (miss.from, miss.to, miss.word))
            .collect()
    }

    #[test]
    fn finds_unknown_words_with_editor_positions() {
        assert_eq!(misses("Haus Huas."), [(5, 9, "Huas".to_string())]);
        // Umlaute und Zeichen außerhalb der BMP zählen wie in JavaScript
        assert_eq!(misses("Straße 😀 Xy"), [(10, 12, "Xy".to_string())]);
        assert!(misses("Rust-Kern, Straßen bzw. geht’s").is_empty());
    }

    #[test]
    fn skips_addresses_numbers_abbreviations_and_atoms() {
        assert!(
            misses("mail@x.de http://abc.de C:\\abc a_b 5kg USB ABC x \u{fffc} Haus\u{fffc}")
                .is_empty()
        );
        assert_eq!(misses("ABCDEFG").len(), 1);
    }

    #[test]
    fn own_words_and_suggestions() {
        let extra: HashSet<String> = ["VisuTeX".to_string()].into();
        assert!(checker().check("VisuTeX", &extra).is_empty());
        assert!(checker().suggest("Huas").contains(&"Haus".to_string()));
    }

    #[test]
    fn dictionaries_and_word_lists_on_disk() {
        let base = std::env::temp_dir().join(format!("visutex-spell-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (data, project, source) = (base.join("app"), base.join("projekt"), base.join("quelle"));
        for folder in [&data, &project, &source] {
            std::fs::create_dir_all(folder).expect("Ordner");
        }
        std::fs::write(source.join("xx_XX.aff"), AFF).expect("aff");
        std::fs::write(source.join("xx_XX.dic"), DIC).expect("dic");
        let spelling = Spelling::default();
        assert!(spelling.checker(&data, "xx-XX").expect("ok").is_none());
        assert_eq!(
            add_dictionary(&data, &source.join("xx_XX.dic"), &spelling).expect("übernommen"),
            "xx_XX"
        );
        assert!(spelling.checker(&data, "xx-XX").expect("ok").is_some());
        // verwandte Sprache genügt
        assert!(find_dictionary(&data.join(DICTIONARY_FOLDER), "xx-YY").is_some());
        add_word(&data, None, "Zett").expect("Benutzer");
        add_word(&data, Some(&project), "Anton").expect("Projekt");
        add_word(&data, Some(&project), "Anton").expect("doppelt");
        assert!(add_word(&data, None, "zwei Wörter").is_err());
        let words = extra_words(&data, Some(&project));
        assert!(words.contains("Zett") && words.contains("Anton"));
        assert_eq!(
            std::fs::read_to_string(project.join(PROJECT_WORDS)).expect("lesen"),
            "Anton\n"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Mit dem deutschen System-Wörterbuch: Zusammensetzungen und Ladezeit.
    #[test]
    #[ignore]
    fn german_system_dictionary() {
        let spelling = Spelling::default();
        let started = std::time::Instant::now();
        let Some(checker) = spelling
            .checker(Path::new("/nicht-vorhanden"), "de-DE")
            .expect("ladbar")
        else {
            eprintln!("kein deutsches Wörterbuch auf diesem System");
            return;
        };
        eprintln!("Laden: {:?}", started.elapsed());
        let good = "Die Straßenbeleuchtung, das Wohnungsamt und die Versuchsreihe funktionieren. \
            Er misst Spannungen an Widerständen; außerdem prüft sie Übertragungsleitungen, z. B. \
            im Verteilnetz. Schutzeinrichtungen lösen selbstverständlich rechtzeitig aus.";
        let started = std::time::Instant::now();
        let found = checker.check(good, &HashSet::new());
        eprintln!("Prüfen: {:?}, Funde: {found:?}", started.elapsed());
        assert!(found.len() <= 2, "{found:?}");
        assert_eq!(
            checker
                .check("Die Vorrausetzung feht.", &HashSet::new())
                .len(),
            2
        );
        let started = std::time::Instant::now();
        eprintln!(
            "Vorschläge: {:?} in {:?}",
            checker.suggest("Vorrausetzung"),
            started.elapsed()
        );
    }

    /// Mit dem englischen System-Wörterbuch.
    #[test]
    #[ignore]
    fn english_system_dictionary() {
        let spelling = Spelling::default();
        let Some(checker) = spelling
            .checker(Path::new("/nicht-vorhanden"), "en-US")
            .expect("ladbar")
        else {
            eprintln!("kein englisches Wörterbuch auf diesem System");
            return;
        };
        let good = "The protection devices didn't trip; we've measured the voltage across \
            each resistor, e.g. in the distribution grid. Results are well-known.";
        let found = checker.check(good, &HashSet::new());
        eprintln!("Funde: {found:?}");
        assert!(found.is_empty(), "{found:?}");
        assert_eq!(
            checker
                .check("The measurment faild.", &HashSet::new())
                .len(),
            2
        );
    }
}
