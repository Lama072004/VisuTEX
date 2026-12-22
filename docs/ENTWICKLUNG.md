# Entwicklung

## Fensterprüfung (Linux)

```bash
node scripts/test/run-all.mjs --fenster                 # alles: Tests, App bauen, Fensterprüfung
npm run build && (cd src-tauri && cargo build --features tauri/custom-protocol)   # nur die App bauen
node scripts/test/e2e-parallel.mjs                      # nur die Fensterprüfung, vier Fenster gleichzeitig
node scripts/test/e2e-linux.mjs                         # dasselbe nacheinander in einem Fenster
node scripts/test/e2e-linux.mjs --nur "Tabelle|Glossar"  # nur passende Schritte (Teil des Namens, mit | getrennt)
```

**Wichtig:** Nach jedem `cargo test` ist `target/debug/visutex` ohne eingebettete Oberfläche gebaut und zeigt nur
`about:blank` – darum vor der Fensterprüfung immer neu bauen (der Lauf meldet das). Startet die App mit leerem
Profil über `WebKitWebDriver` (Arch: `webkitgtk-6.0`).

Aufbau (`scripts/test/`):

| Datei | Inhalt |
|---|---|
| `e2e-linux.mjs` | Treiber: startet App und WebDriver, führt die Schritte aus, Zeitgrenze je Schritt, Bericht |
| `e2e-bedienung.mjs` | **Echte Bedienung** über WebDriver-Aktionen: `ui.click` (Maus), `ui.type`/`ui.key` (Tastatur), `ui.fill` (Formularfelder), `ui.ok`, `ui.compile` (Setzen wie mit F5, liefert Fehler und PDF-Text), `ui.reset` |
| `e2e-schritte.mjs` | Grundschritte (Rust-Befehle in der echten Oberfläche: Export, Serienbrief, Folien, Daten …) |
| `e2e-parallel.mjs` | teilt die Schritte auf mehrere Fenster auf (`E2E_TEIL=2/4`: eigenes Profil, eigener Port); Auffälliges läuft danach noch einmal allein, nur was auch allein scheitert, zählt als Fehler |
| `e2e-mcp.mjs` | Add-on „MCP-Dienst“ an der echten App: installieren, einschalten, alle 16 Werkzeuge über die stdio-Brücke, Freigaben, Grenzen, Trennen (nur mit `E2E_MCP`, siehe unten) |
| `e2e-szenarien.mjs` | **Nutzerszenarien**: jedes bedient die Oberfläche wie eine Person und prüft Dokument, LaTeX und PDF-Text |

Szenarien (Stand 2026-12-18, 61 Szenarien + 14 Grundschritte): Schreiben/Rückgängig, Format, Überschriften, Listen, Ausrichtung, Tabelle
(einfügen/bearbeiten), Fußnote/Querverweis, Abkürzung/Glossar, Titelseite/Verzeichnis, Diagramm, Seitenlayout,
Suchen/Ersetzen, Code-Ansicht (Rundlauf), Änderungen nachverfolgen, Ansicht, Schriftgröße, Formeln (`$…$`), Kommentar,
Fremddokument öffnen/speichern (Quelltreue), Folien-Editor, Vorspann/Kopfzeile, Farben, Zeichnung/Bild, Versionen,
Datei-Menü, PDF-Vorschau, Sonderzeichen, Umlaute, Textbearbeitung, Zwischenablage, Klasse/Sprache, Oberflächensprache,
alle Dokumentvorlagen, Literatur (BibTeX → Zitat → Verzeichnis), Einheit/Box/Abstand/Code/Hyperlink, Doppelklick-Bearbeiten,
Gliederung, Befehlspalette, Änderungen annehmen/ablehnen, Querformat, eigene Präambel, Kopfzeile, Rundlauf mit allen Knotenarten,
Leistung (großes Dokument), Barrierefreiheit (Namen, Dialoge, Kontrast, Fokus), Aussehen des Menübands.
Hilfen beim Entwickeln: `E2E_ABLAUF=1` (jede Bedienung mit Zeit), `E2E_LIMIT=<s>` (Zeitgrenze je Schritt),
`E2E_STACK=1`, `E2E_BREITE=<px>` (Fensterbreite, Standard 1700). **Nicht testbar** (native Dialoge): Datei-/Ordnerauswahl,
Drag & Drop, Zwischenablage mit Bildern – dafür gibt es Backend-Tests.

**MCP-Dienst prüfen** (Paket bauen, dann in der echten App benutzen):

```bash
node scripts/build-addon-mcp.mjs --aus artifacts/visutex-mcp.vtxaddon
E2E_MCP=artifacts/visutex-mcp.vtxaddon node scripts/test/e2e-linux.mjs --nur "MCP:"
```

Während der Prüfung in anderen Programmen keinen Text markieren: Linux hat nur eine gemeinsame Maus-Markierung, und
WebKitGTK hebt die Markierung im Testfenster auf, sobald ein anderes Programm markiert (Szenarien mit Strg+A scheitern).
Die Fensterprüfung schaltet die Update-Suche im Testprofil aus; sonst legt sich „Update verfügbar“ über das Fenster und
fängt Klicks ab, sobald es ein neueres Release gibt.

## Voraussetzungen

| Werkzeug | Zweck |
|---|---|
| Node.js ≥ 20 (empfohlen 22/24) | Oberfläche, Tests, Skripte |
| Rust (stable, über rustup) | Backend |
| `cargo-vcpkg` | baut die statischen C-Bibliotheken der TeX-Engine (ICU, HarfBuzz, FreeType, Fontconfig, Graphite2) |
| Windows: Visual Studio Build Tools (C++), WebView2 | Kompilieren, Laufzeit |
| Linux: `libwebkit2gtk-4.1-dev libsoup-3.0-dev librsvg2-dev patchelf` + autotools, gperf, bison | Tauri und vcpkg |

**Am einfachsten:** `npm run setup` prüft alles, bietet Fehlendes zur Installation an und fragt nach dem Speicherort.
`npm run doctor` prüft nur. Rechnerspezifisches landet in `src-tauri/.cargo/config.toml` (nicht versioniert).

Einmalig (dauert beim ersten Mal 20–40 Minuten):

```bash
npm install
cargo install cargo-vcpkg
cd src-tauri && cargo vcpkg build
```

## Starten

```bash
npm run tauri dev        # aus der Projektwurzel: Oberfläche mit Hot-Reload + Rust-Backend
```

Linux ohne vcpkg (nur Entwicklung, z. B. Arch): mit den Systembibliotheken (ICU, HarfBuzz, Graphite2, FreeType,
Fontconfig) und WebKitGTK 4.1 genügt `TECTONIC_DEP_BACKEND=pkg-config npm run tauri dev`.

Linux-Eigenheiten: `src-tauri/build.rs` hält eingebundene Bibliotheken aus den exportierten Symbolen heraus (sonst
Absturz beim Fensteraufbau, wenn das System ein anderes HarfBuzz hat). `src-tauri/src/linux_grafik.rs` setzt bei
NVIDIA und im AppImage Grafik-Variablen für WebKitGTK (Modi: `docs/BEDIENUNG.md`, „Linux: Grafikprobleme“).
Große, gescrollte Flächen bekommen nur kleine Schatten (`--shadow-page` in `src/App.css`): WebKitGTK berechnet weiche
Schatten bei jedem Bild neu – mit 14 px Unschärfe hinter 19 Seiten fiel das Scrollen auf 7 Bilder je Sekunde.

Nur die Oberfläche im Browser (`npm run dev`, http://localhost:1420) läuft mit Platzhaltern aus `src/devMock.ts` –
Kompilieren, Dateien und Zotero gibt es nur in der Desktop-App.

## Leistung messen

```bash
npx vite build --outDir /tmp/visutex-dist
node scripts/leistung.mjs --dist /tmp/visutex-dist --kopien 10 --drossel 6            # Start, Tippen, Scrollen
TAURI_ENV_DEBUG=1 npx vite build --outDir /tmp/visutex-dist                            # lesbare Namen für:
node scripts/leistung.mjs --dist /tmp/visutex-dist --kopien 10 --drossel 6 --profil    # wo geht die Zeit hin?
node scripts/leistung.mjs --dist /tmp/visutex-dist --kopien 3 --drossel 1 --probe scripts/umbruch-probe.js
```

Braucht Chrome/Chromium (`CHROME=…`). `?kopien=N` im Browser-Modus hängt das Testdokument N-mal aneinander. Nach
Änderungen an `src/editor/pagination.ts` die Ausgabe der Umbruch-Probe vorher und nachher vergleichen. Auf große,
gescrollte Flächen gehören keine weichen Schatten; DOM-Abfragen, die ein Layout erzwingen, gehören nicht in Code, der bei
jedem Tastendruck läuft.

## Testen

| Befehl | Was |
|---|---|
| `npm run typecheck` | TypeScript-Prüfung |
| `npm test` | Node-Tests: Editor-Schema, Suche, Tastenkürzel, Folienmodell, Markierung, PDF ↔ Block-Zuordnung |
| `npm run i18n` | Übersetzungen: fehlende/ungenutzte Texte je Sprache |
| `cd src-tauri && cargo fmt --check` | Formatierung |
| `cargo test --lib` | Unit-Tests des Rust-Kerns (u. a. Abgabe-Check, SyncTeX, Diagramme, Vergleich, Versionsverlauf, DOI/ISBN-Erkennung) |
| `cargo test --lib references -- --ignored` | echte Abfrage per DOI und ISBN (braucht Internet) |
| `cargo test --test core_roundtrip` | Volltest-Dokument: Export → Import → Export |
| `cargo test --test foreign_documents` | Fremddokumente (`tests/fixtures/fremd`, optional private `Vorlagen_Test_TEX/`): Round-Trip, Export = Original |
| `cargo test --test pdf_worker` | echter Kindprozess für fremde PDFs (`visutex --pdf-notizen`): Erfolg, Absturz, Zeitlimit, Überlauf, fremde Ausgabe, Version, Speichergrenze (nur Debug-Build) |
| `cargo test --test docx_roundtrip` | Word-Dokumente: Fixtures `tests/fixtures/docx/<fall>/` (entpackte XML, Bilder als `.base64`) gegen `erwartet.json`, feindliche Pakete, Export → Rückimport. Erwartung neu schreiben: `VISUTEX_DOCX_AKTUALISIEREN=1` (Diff prüfen!) |
| `cargo test --test compile_pipeline -- --ignored` | echtes Kompilieren mit dem TeX-Bundle: Volltest-Dokument, TikZ, Fehlermeldungen, Folien, **alle 24 Dokumentsprachen**, SyncTeX (Block ⇄ PDF), alle Diagrammarten (Bilder in `target/visutex-charts-pdf/`) |
| `cargo test --test compile_pipeline -- --ignored --test-threads=1` | wie oben, aber **einzeln nacheinander** (empfohlen für die Live-PDF-Tests: Setz-Dienst, Hilfsdateien, gekürzte Map, Formatsperre; parallele Läufe verfälschen Zeiten und teilen sich den Formatordner) |
| `cargo test --test foreign_documents -- --ignored` | alle Fremddokumente kompilieren |
| `scripts/check-latex-engines.sh` | erzeugtes LaTeX mit pdfLaTeX, XeLaTeX, LuaLaTeX (braucht TeX Live) |

Läuft die App gerade, sperrt sie `target/debug/visutex.exe` – vor `cargo test` beenden.

**Umgebungsvariablen (Live-PDF, nur Entwicklung/Versuche):**

| Variable | Wirkung |
|---|---|
| `VISUTEX_PRAEAMBEL_FORMAT=1` | schaltet das vorkompilierte Präambel-Format ein (in der App standardmäßig **aus**, siehe `ARCHITEKTUR.md` Punkt 12) |
| `R3_FORMAT_STRICT=1` | der Test `precompiled_preamble_format_is_pixel_identical` verlangt „geprüft“ (pixelgleich); ohne die Variable genügt „gesperrt, PDF unverändert“ |

## VS Code

1. Ordner öffnen, die empfohlenen Erweiterungen installieren (Hinweis unten rechts; `.vscode/extensions.json`:
   rust-analyzer, Tauri, CodeLLDB, C/C++).
2. **Starten:** `Strg+Umschalt+B` → „VisuTeX starten (Entwicklung)“ (`npm run tauri dev`).
3. **Tests:** *Terminal → Aufgabe ausführen …* → „Tests: alle (schnell)“, „Tests: Frontend“, „Tests: Rust-Kern“
   oder „Tests: Kompilieren mit TeX-Bundle“.
4. **Debuggen (Rust):** *Ausführen und Debuggen* → „VisuTeX debuggen (Windows)“ bzw. „(Linux, LLDB)“ → `F5`.
   Vorher baut VS Code das Backend und startet den Vite-Server. Haltepunkte in `src-tauri/src/**` funktionieren.
5. **Debuggen (Oberfläche):** in der laufenden App `Strg+Umschalt+I` öffnet die WebView-Entwicklertools
   (nur im Debug-Build).
6. Weitere Aufgaben: „Übersetzungen prüfen“, „Installer bauen (Release)“.

## Automatisierte Oberflächentests (echtes Fenster)

Die Debug-Build stellt im Fenster `window.__visutex` bereit (Editor, Zustand, Aktionen). Mit
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223` gestartet, lässt sich das Fenster über das
Chrome-DevTools-Protokoll steuern (Skripte ausführen, Screenshots) – so werden Knöpfe, Skizze und Folien Ende-zu-Ende geprüft.

**Screenshots für README/Doku neu erzeugen** (`docs/screenshots/*.png`, 1600 × 1000, helles Design):

```bash
npm run dev                                                    # Vite (Port 1420)
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223 src-tauri/target/debug/visutex.exe
node scripts/screenshots.mjs                                   # alle; oder z. B. diagramm,versionen
```

Das Skript legt ein Beispieldokument (RC-Tiefpass mit Tabelle, Formeln, Skizze, Diagramm, Literatur) in einem neutralen
Ordner an (`C:/Users/Public/Documents/VisuTeX-Beispiel` bzw. Temp), fährt alle Ansichten ab und stellt danach Design,
„Zuletzt verwendet“ und Wiederherstellungsdaten wieder her; Beispielordner und Arbeitsdaten werden gelöscht. „Literatur
per DOI“ braucht Internet. `einrichtung.png` erscheint nur in der nicht installierten Release-EXE (Pfad mit dem
Benutzernamen vor der Aufnahme neutralisieren).

## Werkzeuge

| Befehl (in `src-tauri`) | Zweck |
|---|---|
| `cargo run --features dev-tools --bin build-tex-bundle` | erzeugt `resources/tex-bundle.zip` neu: kompiliert Abdeckungsdokumente (alle Funktionen, Vorlagen, Sprachen, Skizzen-Symbole, Folien) mit dem Tectonic-Standard-Bundle und packt jede gelesene Datei ein. Braucht Internet bzw. den Tectonic-Cache. |
| `cargo run --features dev-tools --bin build-sketch-symbols` | erzeugt `resources/sketch-symbols.json`: kompiliert jeden Eintrag aus `core/sketch_catalog.rs` mit dem Bundle, sortiert Unbekanntes aus, schneidet die Symbole zu, speichert sie als SVG und liest die Anschlüsse aus. **Nach jedem Bundle-Neubau ausführen.** |

Übersetzungen:

```bash
npm run i18n                                            # Bericht
node scripts/i18n-keys.mjs export texte.txt             # alle Texte nummeriert (Nr|"Text")
node scripts/i18n-keys.mjs import fr fr.txt texte.txt   # Nr|"Übersetzung" → src/i18n/locales/fr.json
```

Neue Oberflächensprache: `src/i18n/locales/<code>.json` anlegen und in `UI_LANGUAGES` (`src/i18n/index.ts`) eintragen.
Neue Dokumentsprache: Eintrag in `src/latex/document-languages.json`, danach Bundle neu bauen (babel-Dateien).

## EXE und Installer erstellen

Voraussetzung: die Einrichtung oben (`npm run setup` zeigt alles grün). Alle Befehle aus der Projektwurzel; der erste
Release-Build dauert wegen der Optimierung (LTO) 15–30 Minuten, danach deutlich weniger.

| Befehl | Ergebnis | Zum Testen |
|---|---|---|
| `npm run exe` | `src-tauri/target/release/visutex.exe` (Release, ohne Installer) | direkt starten |
| `npm run portable` | `src-tauri/target/release/VisuTeX-portable/` – EXE + `licenses/` | EXE (oder Ordner) kopieren und auf einem anderen Rechner starten |
| `npm run installer` | `src-tauri/target/release/bundle/nsis/VisuTeX_<Version>_x64-setup.exe` | wie ein Nutzer installieren |
| `npm run installer:alle` | Windows: NSIS + MSI · Linux: `.deb`, `.rpm`, `.AppImage` | |

- **Die EXE enthält alles**, was sie braucht: TeX-Bundle, Skizzen-Symbole und mitgelieferte Add-ons sind eingebettet
  (`main.rs` + `src/embedded.rs`; das Bundle bindet der Assembler per `.incbin` ein, die Add-on-Liste erzeugt `build.rs`). Beim ersten Start werden TeX-Bundle und Add-ons einmalig in
  den Cache-Ordner der App entpackt (je Programmversion; alte Versionen werden aufgeräumt). Die EXE darf also allein kopiert
  werden, z. B. auf den Desktop. Ein Ordner `resources` daneben ist nicht mehr nötig (nur noch Rückfall in der Entwicklung).
- Die portable Version braucht WebView2 – unter Windows 10/11 ist es vorinstalliert. Der Installer bringt den
  WebView2-Offline-Installer mit; dafür lädt `tauri build` beim ersten Mal das Installationsprogramm von WebView2 und die
  NSIS-/WiX-Werkzeuge herunter (nur beim Bauen, nicht zur Laufzeit).
- Version anpassen: `version` in `package.json`, `src-tauri/Cargo.toml` und `src-tauri/tauri.conf.json` gleich halten.
- Prüfen, dass alles statisch gelinkt ist (keine fehlenden DLLs auf fremden Rechnern):
  `dumpbin /dependents src-tauri\target\release\visutex.exe` darf keine ICU-/Fontconfig-/FreeType-/VC-Runtime-DLLs zeigen.

**Release auf GitHub (Windows und Linux):** Linux-Pakete entstehen in der CI (`.github/workflows/build.yml`), nicht
lokal. Ablauf:

1. Änderungen committen und pushen.
2. Tag mit Versionsnummer anlegen und hochladen, z. B. `v0.2.0-alpha.1` (GitHub Desktop: *History* → Rechtsklick auf den
   Commit → *Create Tag…* → *Push origin*; oder `git tag v0.2.0-alpha.1` und `git push origin v0.2.0-alpha.1`).
3. Die CI baut Windows (Setup, MSI, portable ZIP, einzelne EXE für die Update-Funktion) und Linux (`.deb`, `.rpm`, `.AppImage`), führt alle Tests aus,
   installiert die Linux-Pakete testweise auf mehreren Distributionen und legt danach einen **Release-Entwurf** mit allen
   Dateien an (Tags mit alpha/beta/rc als Vorabversion). Der erste Lauf dauert wegen vcpkg rund eine Stunde.
4. Unter *Releases* den Entwurf öffnen, Text einfügen, *Publish release*.

Lokal: `npm run portable:zip` erzeugt `VisuTeX_<Version>_x64-portable.zip` neben der EXE.

**Einrichtung und Updates** (`src-tauri/src/setup.rs`, `updates.rs`, Oberfläche `src/components/SetupScreen.tsx`):

- Die CI setzt bei Tags `VISUTEX_VERSION` (Tag ohne `v`, z. B. `0.2.1-alpha.1`); diese Version zeigt die App an und
  vergleicht sie mit den GitHub-Releases (`api.github.com/repos/Lama072004/VisuTEX/releases`, Entwürfe zählen nicht –
  erst *Publish release* macht ein Update sichtbar). Ohne Tag gilt die Version aus `Cargo.toml`.
- Das Update lädt je nach Installationsart (`setup::install_kind`): einzelne EXE bzw. eigene Einrichtung →
  `VisuTeX_<Version>_windows_x64.exe` (`portable.mjs --exe`), sonst die portable ZIP; Setup.exe-Installation →
  neue `…-setup.exe`, läuft nach dem Beenden still (`/S /UPDATE`; nicht `/P` – dabei
  erscheint die Sprachauswahl und das Update bliebe stehen) und startet VisuTeX neu; AppImage → AppImage;
  MSI → neues `….msi`, nach dem Beenden `msiexec /i … /passive /norestart /l*v update-msi.log` über
  `Start-Process -Verb RunAs` (UAC-Abfrage; Tauris MSI erlaubt Upgrades gleicher Version und merkt sich den Ordner in
  `HKCU\Software\<Hersteller>\VisuTeX\InstallDir`), danach Neustart ohne Adminrechte; deb/rpm → nur Hinweis mit
  Release-Seite. Nach einem Update zieht der Start die Version unter „Apps“ nach. Nur Adressen von `github.com` werden angenommen; die
  SHA-256-Prüfsumme, die GitHub je Release-Datei angibt (`digest`), wird nach dem Download geprüft.
- Einrichtungszustand: `<App-Daten>/einrichtung.json` (`%APPDATA%\com.mathias-lampert.visutex`). Löschen → der
  Einrichtungsbildschirm erscheint wieder. In Debug-Builds nur mit `VISUTEX_SETUP=1` (die Update-Suche beim Start ist im
  Vite-Entwicklungsmodus aus; *Datei → Info → Nach Updates suchen* geht immer).
- Windows: Verknüpfungen per `WScript.Shell`, Autostart `HKCU\…\Run\VisuTeX`, Eintrag in „Apps“
  `HKCU\…\Uninstall\VisuTeX` (`"<exe>" --uninstall`). Linux: `.desktop`-Dateien (Anwendungen, Desktop, `~/.config/autostart`).
- **Testmodus** (nur Debug-Builds), um Einrichtung, Update und Deinstallation echt durchzuspielen, ohne das System zu
  verändern:
  - `VISUTEX_SETUP_SANDBOX=<Ordner>`: Installationsvorschlag, Verknüpfungen (echte `.lnk`), Autostart
    (`autostart.txt`), „Apps“-Eintrag (`apps-eintrag.txt`) und `einrichtung.json` landen in diesem Ordner.
  - `VISUTEX_UPDATE_FEED=http://127.0.0.1:<Port>/releases.json`: lokale Releases-Liste im GitHub-Format statt GitHub;
    Downloads dürfen dann von `127.0.0.1` kommen (z. B. `python -m http.server`). Zum Testen eine Kopie der EXE mit
    angehängten Bytes als „neue Version“ anbieten und `size`/`digest` (`sha256:…`) eintragen.
  - **Update-Probelauf mit Release-Build** (ohne Veröffentlichung): `cargo build --release --features update-testfeed`
    baut eine „Testversion (lokaler Update-Feed)“ (steht dauerhaft in *Datei → Info*; die CI baut das Feature nie und
    bricht ab, wenn es in `build.yml` auftaucht). Ablauf: (1) Build A (alte Version) installieren, (2) Build B mit höherer
    `VISUTEX_VERSION` bauen, (3) `node scripts/update-testfeed.mjs --dir <Ordner mit B-Dateien> --version <B>`
    (Feed + Dateien mit SHA-256; `--selbsttest` prüft das Skript), (4) A mit `VISUTEX_UPDATE_FEED=http://127.0.0.1:8765/releases.json`
    starten → Info → Nach Updates suchen → Jetzt aktualisieren (MSI: UAC, Neustart mit `--neustart`). Je Weg
    prüfen: MSI A→B, Setup.exe A→B, einzelne EXE A→B. Echte Prüfung mit GitHub-Release bleibt R0.1/R0.3 nach Freigabe.
  - Download-Härtung: nur `https://github.com/<Repository>/releases/download/…` und die GitHub-Speicher-Hosts
    (`objects/release-assets.githubusercontent.com`); jede Weiterleitung wird erneut geprüft; ein unbekanntes
    Prüfsummenverfahren gilt als nicht bestanden; `update_install` bekommt nur den Dateinamen und holt URL/Größe/Prüfsumme
    aus der letzten Update-Prüfung. deb/rpm werden nur geladen (Download-Ordner, nie überschreiben) und der
    Softwareverwaltung übergeben (`xdg-open`) bzw. als Befehl zum Kopieren angezeigt – VisuTeX installiert sie nicht selbst.
  - Ohne Testmodus legt Installieren echte Verknüpfungen und Registry-Einträge an (entfernen über
    *Datei → Info → Deinstallieren …*).

**Was testen?** Neues Dokument aus einer Vorlage, Bild/Bilder nebeneinander einfügen, lange Tabelle, Formeln, Skizze,
Kompilieren (F5) und PDF-Vorschau, Code-Ansicht hin und zurück, eigene `.tex`-Datei öffnen, Präsentation (Datei → Neu →
Präsentation) inkl. Export als PDF/Beamer, Speichern/Öffnen, Sprache der Oberfläche, Datei → Info → Systemprüfung.

`dumpbin /dependents target\release\visutex.exe` darf unter Windows keine ICU-/Fontconfig-/FreeType-/VC-Runtime-DLLs zeigen
(alles statisch gelinkt). Die CI (`.github/workflows/build.yml`) baut Windows und Linux, führt alle Tests aus und installiert
die Linux-Pakete testweise auf Ubuntu, Debian, Mint, Fedora, Arch und openSUSE.

## Konventionen

- Oberflächentexte, Fehlermeldungen und Doku auf Deutsch; Übersetzungen über `src/i18n/locales`.
- Rust: `cargo fmt`, keine `unwrap()` auf Nutzereingaben, Tauri-Befehle `async` bzw. `spawn_blocking`.
- Jede Änderung an Export/Import mit Tests; neue Knotentypen in `tests/fixtures/full-document.json` aufnehmen.
- Keine `window.prompt/confirm/alert` – eigene Dialoge (`src/components/Dialogs.tsx`).
