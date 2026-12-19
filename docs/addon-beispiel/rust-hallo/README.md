# Beispiel: Rust-Hallo (Rust)

Ein Add-on mit Code als **fertig übersetztes Programm**: Der Befehl *Heutiges Datum einfügen* setzt das Datum an die
Schreibmarke (`document.insertText`) und zeigt einen Hinweis. Es zeigt das Mini-SDK `addons/sdk-rust/visutex-addon`
(Pfad-Abhängigkeit, nur `serde_json` dazu), sauberes `shutdown` und den Start je Plattform in `addon.json`.

Das Add-on startet erst beim ersten Befehl (`"start": "onCommand"`).

## Bauen
Voraussetzung: Rust (Cargo). Alle Abhängigkeiten kommen aus dem Cargo-Cache bzw. dem Repository.
```
cd docs/addon-beispiel/rust-hallo
cargo build --release
```
Das Paket hat ein eigenes `[workspace]` und gehört nicht zum Workspace von `src-tauri`.

## Ohne VisuTeX ausprobieren
```
python ../sdk/probehost.py . --run target/debug/rust-hallo.exe --command datum     (Windows, nach `cargo build`)
python ../sdk/probehost.py . --run target/debug/rust-hallo --command datum         (Linux)
```
(`--run` ersetzt den Startbefehl aus dem Manifest durch das frisch gebaute Programm.)

## Paketieren
`addon.json` verweist je Plattform auf eine Datei unter `bin/` – **ohne Absolutpfade** und ohne `${os}` im Befehl
(nur `${exe}` ist dort erlaubt):

| Plattform | Datei im Paket |
|---|---|
| `windows-x64` | `bin/rust-hallo-windows-x64.exe` |
| `linux-x64` | `bin/rust-hallo-linux-x64` (Ausführungsrecht nötig; VisuTeX setzt es beim Installieren für Startdateien) |
| `linux-arm64` | `bin/rust-hallo-linux-arm64` |

Pro Plattform auf der jeweiligen Zielplattform bauen (`cargo build --release`), das Programm unter dem Namen aus der
Tabelle nach `bin/` kopieren und `addon.json` samt `bin/` als ZIP mit der Endung `.vtxaddon` packen (Dateien im Stamm) und in VisuTeX über *Datei → Add-ons → Aus Datei installieren …* einspielen; danach in der Verwaltung den Code einschalten. Nur die Plattformen
eintragen, für die du ein Programm mitlieferst; für alle anderen zeigt VisuTeX „Nicht für diese Plattform verfügbar“.
Wer nur für eine Plattform baut, kann stattdessen einen Eintrag `"default": { "command": "bin/rust-hallo${exe}" }` nutzen.

Windows: `.bat`/`.cmd` sind als Startbefehl nicht erlaubt – ein Programm (`.exe`) ist der richtige Weg.
