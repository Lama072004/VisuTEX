//! Auswahl des TeX-Bundles für Tectonic.
//!
//! 1. **Mitgeliefertes Bundle** (`resources/tex-bundle.zip`, Tauri-Resource):
//!    vollständig offline, keine externe LaTeX-Installation nötig.
//! 2. Optional (Einstellung „Fehlende Pakete online nachladen“): Tectonics
//!    Standard-Bundle als Ergänzung – heruntergeladene Dateien werden lokal
//!    zwischengespeichert und stehen danach ebenfalls offline zur Verfügung.
//!
//! Ist kein mitgeliefertes Bundle vorhanden (Entwicklungs-Build), wird das
//! Standard-Bundle verwendet.

use std::path::{Path, PathBuf};
use tectonic_bundles::{zip::ZipBundle, Bundle};
use tectonic_errors::Result as TexResult;
use tectonic_io_base::{digest::DigestData, InputHandle, IoProvider, OpenResult};
use tectonic_status_base::StatusBackend;

pub const BUNDLE_FILE_NAME: &str = "tex-bundle.zip";

/// Wo das Bundle liegt und ob online nachgeladen werden darf.
#[derive(Clone, Debug)]
pub struct BundleConfig {
    pub embedded_zip: Option<PathBuf>,
    pub allow_online: bool,
    /// Cache-Ordner der App (für Formatdateien des mitgelieferten Bundles).
    pub cache_dir: PathBuf,
    /// Vom Nutzer gewählter Speicherort für online nachgeladene Pakete
    /// (`None` = Tectonic-Standardordner bzw. `cache_dir/tex-pakete`).
    pub online_cache: Option<PathBuf>,
}

impl BundleConfig {
    /// Ordner, in dem nachgeladene TeX-Pakete dauerhaft gespeichert werden.
    pub fn package_cache_dir(&self) -> PathBuf {
        self.online_cache
            .clone()
            .unwrap_or_else(|| self.cache_dir.join("tex-pakete"))
    }
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleInfo {
    /// embedded | embedded+online | online
    pub kind: String,
    pub embedded_path: Option<String>,
    pub file_count: Option<usize>,
}

/// Erst das mitgelieferte Bundle, dann (falls erlaubt) das Online-Bundle.
pub struct CompositeBundle {
    primary: Box<dyn Bundle>,
    fallback: Option<Box<dyn Bundle>>,
}

impl IoProvider for CompositeBundle {
    fn input_open_name(
        &mut self,
        name: &str,
        status: &mut dyn StatusBackend,
    ) -> OpenResult<InputHandle> {
        match self.primary.input_open_name(name, status) {
            OpenResult::NotAvailable => match &mut self.fallback {
                Some(fallback) => fallback.input_open_name(name, status),
                None => OpenResult::NotAvailable,
            },
            other => other,
        }
    }
}

impl Bundle for CompositeBundle {
    fn get_digest(&mut self) -> TexResult<DigestData> {
        self.primary.get_digest()
    }

    fn all_files(&self) -> Vec<String> {
        let mut files = self.primary.all_files();
        if let Some(fallback) = &self.fallback {
            files.extend(fallback.all_files());
        }
        files
    }
}

/// Merkt sich die TFM-Schriften eines Laufs (R3-4) und liefert daraus eine gekürzte `pdftex.map`.
///
/// xdvipdfmx liest bei jedem Lauf die ganze `pdftex.map` (4,4 MB, ≈ 38 000 Zeilen, ≈ 0,65 s);
/// ein XeTeX-Dokument braucht nur die Zeilen seiner wenigen TFM-/Type-1-Schriften. TeX öffnet
/// jede TFM-Datei über das Bundle – daraus ergibt sich, welche Zeilen nötig sind. Schriften, die
/// schon im Format stecken, kommen aus `extra`.
#[derive(Clone, Default)]
pub struct FontTracker {
    /// Von TeX im Lauf geöffnete TFM-Namen (ohne Endung), gemeinsam mit dem Aufrufer.
    pub seen: std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    /// Zusätzlich benötigte Schriften (aus dem Format).
    pub extra: std::collections::BTreeSet<String>,
    /// Gekürzte statt voller Zuordnung ausliefern.
    pub reduce_map: bool,
}

/// Namen der Schriften, auf die eine virtuelle Schrift (`.vf`) verweist (`fnt_def`-Befehle vor den
/// Zeichenpaketen). xdvipdfmx liest die Zuordnung, bevor es virtuelle Schriften auflöst – die
/// Grundschriften (z. B. `ptmr8r` hinter `ptmr7t`) müssen deshalb vorab in der gekürzten Zuordnung stehen.
pub fn vf_font_names(data: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    // pre: 247, i (Kennung 202), k, Kommentar[k], cs[4], ds[4]
    if data.len() < 3 || data[0] != 247 || data[1] != 202 {
        return names;
    }
    let mut index = 3 + data[2] as usize + 8;
    while index < data.len() {
        let opcode = data[index];
        if !(243..=246).contains(&opcode) {
            break; // erstes Zeichenpaket oder post
        }
        // fnt_def1..4: k[1..4], c[4], s[4], d[4], a[1], l[1], n[a+l]
        let header = index + 1 + (opcode - 242) as usize + 12;
        if header + 2 > data.len() {
            break;
        }
        let (area, length) = (data[header] as usize, data[header + 1] as usize);
        let start = header + 2 + area;
        let Some(name) = data.get(start..start + length) else {
            break;
        };
        if let Ok(name) = std::str::from_utf8(name) {
            if !name.is_empty() {
                names.push(name.to_string());
            }
        }
        index = start + length;
    }
    names
}

/// Zeilen der Zuordnung, deren Schriftname (erste Spalte) in `wanted` steht – wörtlich übernommen.
pub fn reduce_map(full: &str, wanted: &std::collections::BTreeSet<String>) -> String {
    let mut out = String::new();
    for line in full.lines() {
        let first = line.split_whitespace().next().unwrap_or("");
        if !first.starts_with('%') && wanted.contains(first) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Bundle-Hülle, die zusätzliche Dateien vor dem eigentlichen Bundle ausliefert (R3-1: Hilfsdateien
/// `.aux`, `.toc`, `.bbl` … des vorigen Laufs aus dem Speicher; R3-3: ein vorkompiliertes Format;
/// R3-4: gekürzte `pdftex.map`). Es wird nichts in den Projektordner geschrieben.
pub struct OverlayBundle {
    inner: Box<dyn Bundle>,
    files: std::collections::HashMap<String, std::sync::Arc<Vec<u8>>>,
    format: Option<(String, PathBuf)>,
    fonts: Option<FontTracker>,
}

impl OverlayBundle {
    pub fn new(
        inner: Box<dyn Bundle>,
        files: std::collections::HashMap<String, std::sync::Arc<Vec<u8>>>,
    ) -> Self {
        Self {
            inner,
            files,
            format: None,
            fonts: None,
        }
    }

    /// Format `name` (der Name, den die Engine anfragt) aus `path` laden.
    pub fn with_format(mut self, name: &str, path: PathBuf) -> Self {
        self.format = Some((name.to_string(), path));
        self
    }

    pub fn with_fonts(mut self, fonts: FontTracker) -> Self {
        self.fonts = Some(fonts);
        self
    }

    fn reduced_map(&mut self, status: &mut dyn StatusBackend) -> Option<OpenResult<InputHandle>> {
        let fonts = self.fonts.as_ref().filter(|fonts| fonts.reduce_map)?;
        let mut wanted = fonts.extra.clone();
        wanted.extend(
            fonts
                .seen
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .iter()
                .cloned(),
        );
        // Grundschriften virtueller Schriften ergänzen (rekursiv, begrenzt)
        let mut queue: Vec<String> = wanted.iter().cloned().collect();
        let mut checked = 0usize;
        while let Some(name) = queue.pop() {
            checked += 1;
            if checked > 2000 {
                return None; // ungewöhnlich viele Schriften → volle Zuordnung
            }
            if let OpenResult::Ok(mut handle) =
                self.inner.input_open_name(&format!("{name}.vf"), status)
            {
                let mut data = Vec::new();
                if std::io::Read::read_to_end(&mut handle, &mut data).is_ok() {
                    for base in vf_font_names(&data) {
                        if wanted.insert(base.clone()) {
                            queue.push(base);
                        }
                    }
                }
            }
        }
        let mut handle = match self.inner.input_open_name("pdftex.map", status) {
            OpenResult::Ok(handle) => handle,
            _ => return None,
        };
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut handle, &mut raw).ok()?;
        let mut reduced = reduce_map(&String::from_utf8_lossy(&raw), &wanted);
        if reduced.is_empty() {
            // Keine TFM-Schrift (nur OpenType) bzw. keine braucht einen Eintrag. Fehlt doch einer
            // (Schrift aus dem Projektordner), scheitert xdvipdfmx → `compile.rs` setzt mit voller Zuordnung neu.
            reduced.push_str("% VisuTeX: gekuerzte Zuordnung ohne Eintraege\n");
        }
        Some(OpenResult::Ok(InputHandle::new_read_only(
            "pdftex.map",
            std::io::Cursor::new(reduced.into_bytes()),
            tectonic_io_base::InputOrigin::Other,
        )))
    }
}

impl IoProvider for OverlayBundle {
    fn input_open_name(
        &mut self,
        name: &str,
        status: &mut dyn StatusBackend,
    ) -> OpenResult<InputHandle> {
        if let Some(data) = self.files.get(name) {
            return OpenResult::Ok(InputHandle::new_read_only(
                name,
                std::io::Cursor::new(data.as_ref().clone()),
                tectonic_io_base::InputOrigin::Other,
            ));
        }
        if name == "pdftex.map" {
            if let Some(reduced) = self.reduced_map(status) {
                return reduced;
            }
        }
        let result = self.inner.input_open_name(name, status);
        if let (Some(fonts), OpenResult::Ok(_)) = (&self.fonts, &result) {
            if let Some(stem) = name
                .strip_suffix(".tfm")
                .or_else(|| name.strip_suffix(".TFM"))
            {
                fonts
                    .seen
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(stem.to_string());
            }
        }
        result
    }

    fn input_open_format(
        &mut self,
        name: &str,
        status: &mut dyn StatusBackend,
    ) -> OpenResult<InputHandle> {
        if let Some((known, path)) = &self.format {
            if known == name {
                return match std::fs::File::open(path) {
                    Ok(file) => OpenResult::Ok(InputHandle::new_read_only(
                        name,
                        std::io::BufReader::new(file),
                        tectonic_io_base::InputOrigin::Other,
                    )),
                    Err(error) => OpenResult::Err(tectonic_errors::anyhow::anyhow!(
                        "Formatdatei „{}“ nicht lesbar: {error}",
                        path.display()
                    )),
                };
            }
        }
        self.inner.input_open_format(name, status)
    }
}

impl Bundle for OverlayBundle {
    fn get_digest(&mut self) -> TexResult<DigestData> {
        self.inner.get_digest()
    }

    fn all_files(&self) -> Vec<String> {
        self.inner.all_files()
    }
}

/// Online-Bundle (Tectonic-Standard). Heruntergeladene Dateien landen dauerhaft in
/// `package_dir` – damit sind sie danach auch offline verfügbar.
/// Tectonic lädt den Dateiindex in `data/<hash>.index-tmp-pid<n>` und benennt ihn
/// danach um – unter Windows mit gemischten Pfadtrennern (`…\data/…`), was dort
/// mit „Datei kann nicht auf ein anderes Laufwerk verschoben werden“ scheitern kann.
/// Vollständig geladene Zwischendateien werden hier selbst umbenannt.
fn promote_index_files(package_dir: &Path) {
    let data = package_dir.join("data");
    let Ok(entries) = std::fs::read_dir(&data) else {
        return;
    };
    let mut temporary: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().contains(".index-tmp-pid"))
        })
        .collect();
    // Neueste zuerst
    temporary.sort_by_key(|path| {
        std::cmp::Reverse(
            std::fs::metadata(path)
                .and_then(|metadata| metadata.modified())
                .ok(),
        )
    });
    for path in temporary {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(base) = name.split(".index-tmp-pid").next() else {
            continue;
        };
        let target = data.join(format!("{base}.index"));
        if target.exists() {
            let _ = std::fs::remove_file(&path);
        } else {
            let _ = std::fs::rename(&path, &target);
        }
    }
}

fn detect_default(location: &str, package_dir: &Path) -> Result<Box<dyn Bundle>, String> {
    let mut bundle = tectonic_bundles::detect_bundle(
        location.to_string(),
        false,
        Some(package_dir.to_path_buf()),
    )
    .map_err(|error| {
        format!("Das TeX-Paketbundle konnte nicht geladen werden (keine Internetverbindung?): {error:#}")
    })?
    .ok_or("Unbekannte Bundle-Adresse in der Tectonic-Konfiguration.")?;
    // Index sofort laden (sonst passiert das erst mitten im Kompilieren).
    let probe = bundle.input_open_name(
        "tectonic-format-latex.tex",
        &mut tectonic_status_base::NoopStatusBackend {},
    );
    match probe {
        OpenResult::Err(error) => Err(format!("{error:#}")),
        _ => Ok(bundle),
    }
}

fn default_bundle(package_dir: &Path) -> Result<(Box<dyn Bundle>, PathBuf), String> {
    let config = tectonic::config::PersistentConfig::open(false).map_err(|error| {
        format!("Tectonic-Konfiguration konnte nicht geladen werden: {error:#}")
    })?;
    std::fs::create_dir_all(package_dir).map_err(|error| {
        format!(
            "Speicherort für TeX-Pakete „{}“ ist nicht verfügbar: {error}",
            package_dir.display()
        )
    })?;
    let location = config.default_bundle_loc().to_string();
    promote_index_files(package_dir);
    let bundle = match detect_default(&location, package_dir) {
        Ok(bundle) => bundle,
        Err(_) => {
            // Zwischendatei des Index selbst umbenennen und erneut versuchen
            promote_index_files(package_dir);
            detect_default(&location, package_dir)?
        }
    };
    let formats = package_dir.join("formate");
    std::fs::create_dir_all(&formats)
        .map_err(|error| format!("Formatcache konnte nicht angelegt werden: {error}"))?;
    Ok((bundle, formats))
}

fn zip_bundle(path: &Path) -> Result<Box<dyn Bundle>, String> {
    ZipBundle::open(path)
        .map(|bundle| Box::new(bundle) as Box<dyn Bundle>)
        .map_err(|error| {
            format!(
                "Das mitgelieferte TeX-Bundle „{}“ ist beschädigt: {error:#}",
                path.display()
            )
        })
}

/// Ordner der Formatdateien (ohne das Bundle zu öffnen).
pub fn format_cache_dir(config: &BundleConfig) -> PathBuf {
    match config.embedded_zip.as_deref().filter(|path| path.is_file()) {
        Some(_) => config.cache_dir.join("tex-formats"),
        None => config.package_cache_dir().join("formate"),
    }
}

/// Öffnet das Bundle gemäß Konfiguration; liefert zusätzlich den Formatcache-Ordner.
pub fn open_bundle(config: &BundleConfig) -> Result<(Box<dyn Bundle>, PathBuf), String> {
    match config.embedded_zip.as_deref().filter(|path| path.is_file()) {
        Some(path) => {
            let primary = zip_bundle(path)?;
            let fallback = if config.allow_online {
                default_bundle(&config.package_cache_dir())
                    .ok()
                    .map(|(bundle, _)| bundle)
            } else {
                None
            };
            let cache = config.cache_dir.join("tex-formats");
            std::fs::create_dir_all(&cache)
                .map_err(|error| format!("Formatcache konnte nicht angelegt werden: {error}"))?;
            Ok((Box::new(CompositeBundle { primary, fallback }), cache))
        }
        None if config.allow_online => default_bundle(&config.package_cache_dir()),
        None => Err("Kein TeX-Bundle gefunden und das Nachladen aus dem Internet ist aus. Datei → Info → Systemprüfung zeigt die Lösung (Bundle-Datei wählen oder Nachladen mit Speicherort erlauben).".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduce_map_keeps_wanted_lines_verbatim() {
        let full = "% Kommentar\ncmr10 CMR10 <cmr10.pfb\ncmmi10 CMMI10 <cmmi10.pfb\nptmr8r Times-Roman \"TeXBase1Encoding ReEncodeFont\" <8r.enc\n";
        let wanted: std::collections::BTreeSet<String> = ["cmmi10", "ptmr8r", "fehlt"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            reduce_map(full, &wanted),
            "cmmi10 CMMI10 <cmmi10.pfb\nptmr8r Times-Roman \"TeXBase1Encoding ReEncodeFont\" <8r.enc\n"
        );
    }

    #[test]
    fn vf_font_names_reads_font_definitions() {
        // pre, Kennung 202, Kommentar „ab“, cs, ds; fnt_def1 (k=0) „ptmr8r“; fnt_def2 (k=1) Bereich „x“ + „cmr10“
        let mut data = vec![247u8, 202, 2, b'a', b'b'];
        data.extend([0u8; 8]);
        data.extend([243u8, 0]);
        data.extend([0u8; 12]);
        data.extend([0u8, 6]);
        data.extend(b"ptmr8r");
        data.extend([244u8, 0, 1]);
        data.extend([0u8; 12]);
        data.extend([1u8, 5]);
        data.extend(b"xcmr10");
        data.extend([0u8, 1, 2, 3]); // erstes Zeichenpaket (short_char)
        assert_eq!(vf_font_names(&data), vec!["ptmr8r", "cmr10"]);
        // abgeschnitten oder keine VF-Datei → leer bzw. bis zur Bruchstelle
        assert!(vf_font_names(b"kein vf").is_empty());
        assert_eq!(vf_font_names(&data[..36]), vec!["ptmr8r"]);
        assert!(vf_font_names(&data[..30]).is_empty());
    }
}

pub fn bundle_info(config: &BundleConfig) -> BundleInfo {
    match config.embedded_zip.as_deref().filter(|path| path.is_file()) {
        Some(path) => BundleInfo {
            kind: if config.allow_online {
                "embedded+online".into()
            } else {
                "embedded".into()
            },
            embedded_path: Some(path.display().to_string()),
            file_count: zip_bundle(path).ok().map(|bundle| bundle.all_files().len()),
        },
        None => BundleInfo {
            kind: "online".into(),
            embedded_path: None,
            file_count: None,
        },
    }
}
