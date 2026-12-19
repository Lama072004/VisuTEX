//! Dateizugriffe auf Pfade, die aus Dokumenten stammen (`\includegraphics`, `\graphicspath`,
//! `\input`, Literatur …), absichern.
//!
//! Ein fremdes LaTeX-Projekt bestimmt diese Pfade selbst. Ein Netzpfad (`\\rechner\freigabe\…`,
//! `//rechner/…`) löste schon beim bloßen Prüfen „gibt es die Datei?“ unter Windows eine
//! SMB-Verbindung samt Anmeldung (NTLM) aus; Gerätepfade (`\\.\…`, `\\?\…`, `CON`, `NUL` …)
//! könnten blockieren. Solche Pfade werden deshalb **vor jedem Zugriff** rein textlich abgelehnt.
//! Absolute **lokale** Pfade (eigene Dokumente: `C:\Bilder\x.png`, `/home/…`) bleiben erlaubt.
//!
//! Ob eine Datei im Projektordner liegt, wird nur nach `canonicalize` beider Pfade entschieden
//! (nicht textlich: `projekt/../../x` beginnt textlich mit `projekt`). Gelesen wird nur mit
//! Größengrenze, die **vor** dem Lesen geprüft wird.

use std::io::Read;
use std::path::{Path, PathBuf};

/// Netz- oder Gerätepfad (wird nie angefasst)?
pub fn is_network_or_device(path: &str) -> bool {
    let normalized = path.trim().replace('\\', "/");
    // UNC (`\\rechner\…`, `//rechner/…`), Win32-Gerätepfade (`\\.\…`, `\\?\…`), NT-Pfade (`\??\…`)
    if normalized.starts_with("//") || normalized.starts_with("/??/") {
        return true;
    }
    // `file:`-Adressen mit Rechnername (`file://rechner/…`) – LaTeX kennt sie nicht, sicher ist sicher
    if normalized
        .get(..5)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:"))
    {
        return true;
    }
    cfg!(windows) && normalized.split('/').any(is_dos_device_name)
}

/// Reservierte Gerätenamen unter Windows (auch mit Endung: `nul.png`, `COM1.jpg`).
fn is_dos_device_name(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches([' ', ':'])
        .to_uppercase();
    match stem.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" => true,
        _ => {
            let mut chars = stem.chars();
            let prefix: String = chars.by_ref().take(3).collect();
            let digit = chars.next();
            (prefix == "COM" || prefix == "LPT")
                && chars.next().is_none()
                && digit.is_some_and(|digit| matches!(digit, '0'..='9' | '¹' | '²' | '³'))
        }
    }
}

/// Liegt `path` (nach Auflösen von Verknüpfungen und `..`) im Ordner `root`? Liefert dann den
/// bereinigten relativen Pfad. `None`, wenn nicht oder wenn einer der Pfade nicht auflösbar ist.
pub fn relative_inside(root: &Path, path: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let path = path.canonicalize().ok()?;
    path.strip_prefix(&root).ok().map(Path::to_path_buf)
}

/// Liest höchstens `limit` Byte; die Größe wird **vor** dem Lesen geprüft (und beim Lesen
/// begrenzt, falls die Datei inzwischen wächst). Nur gewöhnliche Dateien.
pub fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| format!("„{}“ ist nicht lesbar: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("„{}“ ist keine Datei.", path.display()));
    }
    if metadata.len() > limit {
        return Err(format!("„{}“ ist zu groß.", path.display()));
    }
    let file = std::fs::File::open(path)
        .map_err(|error| format!("„{}“ ist nicht lesbar: {error}", path.display()))?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("„{}“ ist nicht lesbar: {error}", path.display()))?;
    if bytes.len() as u64 > limit {
        return Err(format!("„{}“ ist zu groß.", path.display()));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_and_device_paths_are_recognised() {
        for path in [
            r"\\rechner\freigabe\bild.png",
            "//rechner/freigabe/bild.png",
            r"\\?\C:\bild.png",
            r"\\?\UNC\rechner\freigabe\bild.png",
            r"\\.\PhysicalDrive0",
            r"\??\UNC\rechner\x.png",
            "file://rechner/freigabe/bild.png",
            "  \\\\rechner\\x.png",
        ] {
            assert!(is_network_or_device(path), "{path}");
        }
        for path in [
            "bilder/a.png",
            "../abb/a.png",
            r"C:\Bilder\a.png",
            "/home/nutzer/bilder/a.png",
            "konsole.png",
            "nullwert.png",
            "COM10.png",
        ] {
            assert!(!is_network_or_device(path), "{path}");
        }
        if cfg!(windows) {
            for path in ["NUL", "bilder/con.png", "aux", "COM1.jpg", "lpt9", "CONIN$"] {
                assert!(is_network_or_device(path), "{path}");
            }
        }
    }

    #[test]
    fn inside_check_resolves_dot_dot_and_reads_with_limit() {
        let base = std::env::temp_dir().join(format!("visutex-pathguard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("projekt");
        std::fs::create_dir_all(root.join("bilder")).expect("Ordner");
        std::fs::write(root.join("bilder").join("a.png"), b"12345").expect("schreiben");
        std::fs::write(base.join("aussen.png"), b"x").expect("schreiben");
        assert_eq!(
            relative_inside(&root, &root.join("bilder").join("a.png")),
            Some(Path::new("bilder").join("a.png"))
        );
        // textlich „im Projekt“, tatsächlich außerhalb
        assert_eq!(
            relative_inside(
                &root,
                &root.join("bilder").join("..").join("..").join("aussen.png")
            ),
            None
        );
        assert_eq!(relative_inside(&root, &root.join("fehlt.png")), None);
        let file = root.join("bilder").join("a.png");
        assert_eq!(read_limited(&file, 5).as_deref(), Ok(&b"12345"[..]));
        assert!(read_limited(&file, 4).is_err_and(|error| error.contains("zu groß")));
        assert!(read_limited(&root, 100).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
