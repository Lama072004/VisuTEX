# Lokale Korrektur an `tectonic_xetex_layout` 0.3.4

Unveränderte Kopie des crates.io-Pakets (Lizenz MIT, Teil von [Tectonic](https://github.com/tectonic-typesetting/tectonic/))
bis auf eine Stelle in `src/manager/fc.rs` (`read_names`).

**Problem:** Beim Suchen einer Schrift nach Namen liest XeTeX die Namenstabellen aller installierten Schriften. Ein
fehlerhafter Eintrag (UTF-16-Text, als MacRoman gekennzeichnet) führte zu `unwrap()` auf einem Fehler – in einer
C-Rückruffunktion, also Programmabbruch. Betroffen ist z. B. `devicons-regular.ttf` aus dem Arch-Paket
`awesome-terminal-fonts`.

**Korrektur:** nicht lesbare Einträge überspringen.

**Entfernen,** sobald eine neuere Version den Fehler behebt: Ordner löschen und `[patch.crates-io]` in
`src-tauri/Cargo.toml` streichen.
