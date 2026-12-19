//! `visutex-mcp` – MCP-Dienst als VisuTeX-Add-on (Plan R1/R10, Teil B).
//!
//! Ein Programm, zwei Betriebsarten:
//! - **Dienst** (`visutex-mcp dienst`, von VisuTeX als Add-on gestartet): spricht die Host-API über
//!   stdio ([`dienst`]) und öffnet einen lokalen Endpunkt nur für den eigenen Benutzer
//!   ([`endpunkt`]: Windows Named Pipe, Linux Unix-Socket).
//! - **Brücke** (`visutex-mcp bridge`, vom MCP-Client gestartet): ist der MCP-Server über stdio
//!   ([`mcp`], [`bruecke`]) und reicht Werkzeugaufrufe über den Endpunkt an den Dienst weiter.
//!
//! VisuTeX selbst enthält keinen MCP-Code; alles läuft über die Host-API (Quelltreue, Undo-Schritte,
//! Revisionen und Pfadgrenzen gelten damit automatisch). Das Add-on schreibt nie selbst in
//! Projektdateien – nur in seinen eigenen Daten-Ordner (Schlüssel, Protokoll).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)
)]

pub mod ausfuehren;
pub mod bruecke;
pub mod dienst;
pub mod endpunkt;
pub mod innen;
pub mod mcp;
pub mod protokoll;
pub mod schluessel;
pub mod werkzeuge;

/// Version des Add-ons (gleich der Paketversion).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// ID des Add-ons (Manifest).
pub const ADDON_ID: &str = "visutex-mcp";

/// Feld in ein JSON-Objekt setzen (andere Werte bleiben unverändert – panikfrei statt `v["k"] = …`).
pub fn setzen(ziel: &mut serde_json::Value, key: &str, wert: serde_json::Value) {
    visutex_addon::setzen(ziel, key, wert);
}

/// Unsichtbare Formatzeichen (Unicode-Kategorie Cf): Bidi-Steuerung, Nullbreiten-Zeichen, BOM,
/// Tags – damit ließe sich angezeigter Text umordnen oder verstecken (Review R10 N6).
pub fn ist_formatzeichen(c: char) -> bool {
    matches!(
        u32::from(c),
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

/// Steuer- und unsichtbare Formatzeichen entfernen, Leerraum zusammenfassen und auf `max` Zeichen
/// kürzen (für Texte aus fremder Quelle, z. B. den Client-Namen).
pub fn einzeilig(text: &str, max: usize) -> String {
    let cleaned: String = text
        .chars()
        .filter(|c| !ist_formatzeichen(*c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.chars().count() <= max {
        return joined;
    }
    let mut out: String = joined.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn einzeilig_entfernt_steuerzeichen_und_kuerzt() {
        assert_eq!(einzeilig("  a\nb\u{7}  c ", 20), "a b c");
        assert_eq!(einzeilig("abcdefgh", 5), "abcd…");
        assert_eq!(einzeilig("äöü", 3), "äöü");
    }

    #[test]
    fn einzeilig_entfernt_bidi_und_nullbreite() {
        // mit U+202E würde „exe.txt“ rückwärts angezeigt
        assert_eq!(einzeilig("Client\u{202E}exe.txt", 40), "Clientexe.txt");
        assert_eq!(
            einzeilig("\u{FEFF}A\u{200B}B\u{2066}C\u{2069}\u{061C}D\u{E0041}", 40),
            "ABCD"
        );
        assert_eq!(einzeilig("\u{200F}\u{200E}", 40), "");
    }
}
