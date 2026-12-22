# Architektur

VisuTeX ist eine Desktop-App aus zwei Teilen:

| Teil | Technik | Aufgabe |
|---|---|---|
| **Backend** (`src-tauri/`) | Rust, Tauri 2, Tectonic (TeX-Engine) | LaTeX-Export/-Import, Kompilieren, PDF-Rendering, Dateien, Zotero, Add-ons, Folien- und Skizzen-Export |
| **Oberfläche** (`src/`) | React 19, TypeScript, Tiptap 3 (ProseMirror), Monaco | Editor-Ansichten, Dialoge, Folien- und Skizzen-Editor |

Grundsatz: **Logik in Rust**, im Frontend nur, was der WebView braucht (Bearbeiten, DOM-Messung, Anzeige).
Die Oberfläche ruft Rust ausschließlich über typisierte Befehle in `src/api.ts` auf.

```
┌──────────────────────── Oberfläche (WebView) ─────────────────────────┐
│ Ribbon · Datei-Bereich · Dialoge                                      │
│ Dokument-Editor (Tiptap) ⇄ Code-Ansicht (Monaco) · PDF-Vorschau      │
│ Folien-Editor (src/slides) · Skizzen-Werkzeug (src/sketch)            │
└──────────────── src/api.ts (invoke) ──────────────────────────────────┘
┌──────────────────────── Rust (src-tauri) ─────────────────────────────┐
│ lib.rs: dünne Tauri-Befehle                                           │
│ core/: reine, getestete Logik (Export, Import, Präambel, Folien …)    │
│ compile.rs + prepare.rs + texbundle.rs → Tectonic → PDF → pdf.rs      │
└───────────────────────────────────────────────────────────────────────┘
```

## Datenfluss Dokument

1. **Visuell bearbeiten**: Tiptap hält das Dokument als JSON (Knoten wie `heading`, `mathBlock`, `figure`, `rawLatexBlock` …; Schema in `src/editor/schema.ts`).
2. **Export** (`core/export.rs`): JSON → vollständiges, portables LaTeX (Präambel aus `core/preamble.rs`, kompiliert mit pdfLaTeX, XeLaTeX, LuaLaTeX).
3. **Import** (`core/import.rs`): beliebiges LaTeX → JSON. Unbekanntes bleibt als Roh-LaTeX-Block erhalten.
   **Word** (`core/docx/`): `.docx` ⇄ JSON direkt (ohne LaTeX dazwischen, ohne Pandoc). Lesen mit `roxmltree` (keine
   DTD/Entitäten), ZIP mit Grenzen (Einträge – vorab aus dem Verzeichnisende –, Größe, Packrate, `..`-Pfade nie
   aufgelöst), XML-Tiefe vor dem Parsen begrenzt (roxmltree liest rekursiv), verknüpfte Bilder nie geladen,
   Arbeitsbudget und Blockzahl je Import, Felder begrenzt tief. SVG-Bilder
   liest `core/svg.rs` überall (Einfügen, Folien, Word) nur mit `data:`-Bildverweisen – nie Dateien oder Netzpfade.
   Beim Export kommen nur Bilder aus dem Projektordner (bis 64 MB) in die Word-Datei.
   Schreiben mit eigenem XML-Writer; was Word nicht kennt (TikZ, eigene Umgebungen), setzt Tectonic in einem Lauf als
   Bild (`preview::render_blocks_png`). VisuTeX-Eigenes (Zitate, Literatur-/Abkürzungsverzeichnis) steht in
   `ADDIN VISUTEX_*`-Feldern und kommt beim erneuten Öffnen als Knoten zurück.
4. **Quelltreue**: Importierte Blöcke merken sich ihren Originalcode (`sourceLatex`) und einen Fingerabdruck (`sourceKey`). Unveränderte Blöcke werden **zeichengenau** wieder ausgegeben → verlustfreier Round-Trip Code ⇄ Visuell.
5. **Kompilieren** (`compile.rs`): Tectonic (XeTeX) mit dem mitgelieferten TeX-Bundle, auch bei Fehlern wird ein PDF erzeugt; `prepare.rs` passt Fremddokumente zeilengenau an (biber→BibTeX, pdfx, fehlende/defekte Bilder → Platzhalter).
6. **Vorschau** (`pdf.rs`, `preview.rs`): PDF-Seiten werden in Rust mit hayro verarbeitet. Alle Vorschauen sind
   **Vektorgrafiken (SVG, `hayro-svg`)** – Block-Vorschauen (LaTeX, Titelseite, TikZ, PDF-Grafiken, Folienbilder) auf den
   Inhalt zugeschnitten, die PDF-Vorschau seitenweise (nur sichtbare Seiten, Rückfall PNG). Glyphen werden je Seite einmal
   definiert und per `<use>` wiederverwendet (Textseite ≈ 350 KB). Rasterbilder entstehen nur noch intern zum Messen des
   Inhaltsrahmens (Pixel direkt aus der Pixmap, ohne PNG-Umweg) und für eingefügte Fotos/Screenshots der Nutzer.
7. **PDF ↔ Dokument** (`core/synctex.rs`): Tectonic schreibt beim Kompilieren eine SyncTeX-Datei (gz, im Speicher);
   `pdf.rs` hält sie zum PDF. Der Export liefert zu jedem Block seine Zeilen im LaTeX (`blockLines`), so führt ein
   Doppelklick ins PDF über die Zeile zum Block (`src/editor/syncLines.ts`, Aufblinken `syncFlash.ts`) und umgekehrt
   die Cursorzeile zur Stelle im PDF (`synctex_to_source` / `synctex_to_pdf`).
8. **Cursor-Sync visuell ↔ Code** (`core/cursor.rs`, `src/editor/cursorSync.ts`): Beim Umschalten bleibt die Schreibmarke
   an derselben Stelle. Rust rechnet über `blockLines` (oberster Block) und einen Texthinweis (bis 40 Zeichen vor/nach der
   Marke, Rückfall Blockanteil → Blockanfang); die Oberfläche liest/setzt nur Positionen in ProseMirror und Monaco.
   Nichts wird ins Dokument oder in den Code geschrieben (Quelltreue, `dirty`, Undo unberührt).
9. **TeX-Fehlermeldungen** (`core/texlog.rs`, `src/latex/texErrors.ts`): Rust ordnet jede Meldung einer stabilen Art
   (`kind`, `args`, Datei, Spalte) zu; die Alltagstexte stehen als i18n-Tabelle im Frontend. Der Sprung zur Stelle nutzt
   K2 (`cursor_to_block`). Ohne Art zeigt die Oberfläche den Originaltext.
10. **Vorschau-Hinweis** (`core/analysis.rs` `preview_limits`, `src/latex/previewNotice.ts`, `PreviewNotice.tsx`): zählt,
    wo die Seitenansicht vom PDF abweichen kann (Fußnoten, Gleitumgebungen, Roh-Blöcke, Includes, lange Tabellen).
11. **Wiederverwendung beim Kompilieren** (`compile.rs` `AUX_CACHE`, `texbundle::OverlayBundle`): Hilfsdateien (`aux`,
    `toc`, `bbl` …) des letzten Laufs werden im Speicher eingespeist; nur bei Änderung folgt ein weiterer Lauf.
12. **Live-PDF und Setz-Dienst** (`tex_worker.rs`, `compile.rs`, `texformat.rs`, `src/workspace/useCompile.ts`): Das
    Dokument wird in einem **Kindprozess** gesetzt, derselben EXE mit dem Unterbefehl `--tex-dienst` (Protokoll v1: eine
    JSON-Zeile Auftrag, JSON-Zeilen als Antwort; ein Prozess je Lauf, im Leerlauf läuft nichts). Gründe: Abbruch eines
    laufenden Laufs = Prozess beenden (Tectonic selbst ist nicht abbrechbar), ein Engine-Absturz trifft die App nicht, und
    der Engine-Zustand ist je Lauf frisch (im App-Prozess blieb prozessweiter Zustand der C-Engine zwischen Läufen stehen).
    Startet der Dienst nicht, setzt die App im eigenen Prozess (Rückfall). Die Oberfläche löst nach 600 ms Pause
    `live_compile` aus; F5 (`compile_document`) bricht einen Live-Lauf ab. Zur Beschleunigung dienen die Hilfsdateien des
    letzten Laufs (`AUX_CACHE`, Punkt 11), eine **gekürzte `pdftex.map`** (nur die in der XDV benutzten Schriften, sonst
    volle Map) und **Seitenfingerabdrücke** (`pdf::page_fingerprints`), mit denen `PdfPreview` nur geänderte Seiten neu lädt.
    Das **Präambel-Format** (`texformat.rs`, vorkompilierte Präambel mit Gleichheitsprüfung) ist **standardmäßig aus**:
    Im Test setzte es das VisuTeX-Beispieldokument mit 130 statt 129 Seiten (Ursache nicht gefunden), und die
    Gleichheitsprüfung gilt nur für den geprüften Dokumentstand. Ein als „exakt“ angezeigtes PDF darf nie von einem
    ungeprüften Format stammen. Der Code bleibt (die Sperre greift), Versuche nur per Umgebungsvariable
    (`ENTWICKLUNG.md`). Plan und Messwerte: `.claude/plaene/R3_live_wysiwyg.md`.

## Fenster und Prozesse

Ein Prozess, mehrere Fenster (`src-tauri/src/fenster.rs`, `launch.rs`): Das Single-Instance-Plugin reicht Dateien eines
zweiten Starts an die laufende App weiter; `fenster::route` verteilt sie (leeres Fenster, sonst neues Fenster `dok-<n>`,
schon offene Datei → Fokus). Jedes Fenster hat eigenen Zustand (PDF-Speicher, Fortschritt, Folien-Arbeitsordner,
Wiederherstellung über `src/windowSession.ts`). Die Oberfläche ist je Fenster dieselbe `App`; Kommunikation zwischen
Fenstern nur über Rust-Befehle und `localStorage`-Ereignisse. Update/Einrichtung/Deinstallation fragen erst alle
Fenster ab (`flush-recovery`).

## Überprüfen, Literatur, Diagramme, Versionen

- **Abgabe-Check** (`core/review.rs`): prüft Dokument-JSON, `.bib`, Bilddateien und das Protokoll des letzten
  Kompilierens (Overfull hbox/vbox) → Funde mit Schweregrad, Code und Block (`ReviewPanel.tsx`).
- **Literatur per DOI/ISBN** (`references.rs`, `core/identifiers.rs`): DOI über doi.org (Content Negotiation
  `application/x-bibtex`), ISBN über OpenLibrary → BibTeX mit lesbarem Schlüssel; nur auf Knopfdruck (Internet).
- **Diagramme** (`core/chart.rs`, `ChartDialog.tsx`): Tabelle + Diagrammart → `pgfplots`-Code (Kreis: reines TikZ) als
  TikZ-Block; das Modell steht wie bei Skizzen als erste Kommentarzeile (`% VisuTeX-Diagramm: {…}`). Der Export
  ergänzt `pgfplots` + `\pgfplotsset{compat=1.18}` automatisch.
- **Rechtschreibung** (`spell.rs`, `src/editor/spellingExtension.ts`, `SpellCheck.tsx`): `spellbook` mit den
  Hunspell-Wörterbüchern des Systems (nichts mitgeliefert); die Oberfläche schickt geänderte Absätze, Rust liefert
  Fundstellen in UTF-16-Positionen, angezeigt als Dekorationen.
- **Export HTML/Markdown/EPUB** (`core/web_export/`): direkt aus dem Dokument-JSON; Formeln liefert die Oberfläche
  als MathML (KaTeX, `src/workspace/exportWeb.ts`).
- **Literaturansicht** (`core/bib_check.rs`, `LiteratureDialog.tsx`): Duplikate, Pflichtfelder, Verwendung.
- **Verknüpfte Daten** (`core/daten/`, `daten.rs`, `src/data/`): Werte stehen eingefroren in der `.tex`, die
  Verknüpfung als Marker-Kommentar (`daten` um Tabellen, `datenwerte` um Absätze) bzw. in `Chart.source`. `csv`/`xlsx`
  lesen (ZIP/XML über die geprüften Leser des Word-Imports), `daten.rs` hält Datendateien im Projektordner
  (`Daten/`), prüft Pfade und vergleicht Fingerabdrücke (Zwischenspeicher nach Größe und Änderungszeit). Das Frontend
  ersetzt beim Aktualisieren alle betroffenen Knoten in einer Transaktion (`src/data/links.ts`).
- **Projektdatei** (`container.rs`): `.visutex` als ZIP (siehe Dateiformate). Schreiben in eine temporäre Datei,
  `sync_all`, dann ersetzen; komprimierte Formate werden nur gespeichert. Beim Öffnen Entpacken (Zip-Slip- und
  Größenprüfung) in `<lokaler Datenordner>/projekte/<Prüfsumme des Pfads>/` (`dateien/` = Projektordner,
  `versionen/`). Kopien zum Weitergeben ohne Verlauf bzw. ohne VisuTeX-Daten (`project_copy`, `export_latex_zip`).
- **Versionsverlauf** (`history.rs`): bei jedem Speichern LaTeX (`<id>.txt` – nicht `.tex`, damit Overleaf keine alte
  Version als Hauptdokument nimmt) plus Projektdateien inhaltsadressiert (`dateien/<sha256>`, dedupliziert), Index
  `index.json` (bei Beschädigung aus den Dateien neu aufgebaut). Aufbewahrung: benannte immer, automatische der letzten
  24 h, davor die letzte je Tag. Ablage (`VersionStore` in `lib.rs`): Projektdatei → Arbeitsordner, beim Speichern in
  die Datei gepackt; `.tex` → App-Datenordner, `.visutex-versionen/` neben dem Dokument oder eigener Ordner. **Vergleich** (`core/diff.rs`): Myers-Diff auf Zeilen, geänderte Zeilenpaare zusätzlich
  wortweise, Abschnitte mit Kontext (`CompareDialog.tsx`, `HistoryPanel.tsx`).

## Datenfluss Präsentation

`src/slides/model.ts` (Folien, Elemente in mm) → `core/slides.rs` → LaTeX-Beamer (`textpos` + TikZ, absolut positioniert) → Kompilieren wie oben.
Text in Textfeldern ist Tiptap-JSON und wird mit demselben Exporter übersetzt wie im Dokument.

## Datenfluss Skizze

`src/sketch/SketchPad.tsx` (Rastermodell) → `core/sketch.rs` → TikZ/CircuiTikZ-Code. Das Modell steht als Kommentar in der
ersten Codezeile, damit eine eingefügte Skizze wieder bearbeitet werden kann. Symbole (SVG) und Anschlüsse aller Bauteile kommen
aus `resources/sketch-symbols.json` (erzeugt aus `core/sketch_catalog.rs`, siehe [Entwicklung](ENTWICKLUNG.md#werkzeuge),
in die EXE eingebettet).

## Add-ons

Deklarativ (`addon.json`, ohne `run` kein Code), verteilt als Datei **`.vtxaddon`** (ZIP). Add-ons **mit Code** (`run` in der
`addon.json`) laufen als eigener Prozess; ihre Laufzeit steht im Abschnitt [Add-on-Laufzeit](#add-on-laufzeit-add-ons-mit-code). `core/addon.rs` prüft das Manifest und
SVG-Symbole; `addons.rs` prüft Pakete ohne Installation (`inspect` → Sicherheitsabfrage `AddonInstallDialog.tsx`),
installiert (Datei/ZIP/Ordner), schaltet ein/aus, exportiert, meldet fehlerhafte Ordner und liefert Präambelzeilen,
Suchpfade und Symbole (als data:-URL) an Kompilieren, Export und Oberfläche (`AddonManager.tsx`, Reiter *Add-ons*,
*Einfügen → Meine Add-ons*). Doppelklick: Die Dateitypen `.vtxaddon`, `.visutex`, `.vtxslides` registrieren
Setup.exe/MSI/deb/rpm (`tauri.conf.json` → `fileAssociations`, `packaging/linux/visutex-mime.xml`) bzw. die
App-eigene Einrichtung (`setup.rs`); `launch.rs` merkt sich die beim Start übergebenen Dateien, die Oberfläche fragt
sie einmalig ab (`startup_files`). Im Repository liegt unter `addons/` Code, der **nicht** in die App gelinkt wird: `addons/sdk-rust/visutex-addon` (Mini-SDK für Rust-Add-ons) und `addons/visutex-mcp` (MCP-Dienst: Betriebsarten `dienst` und `bridge`, `werkzeuge.rs`, `endpunkt/`), jeweils ein **eigenes Cargo-Paket** (eigenes `target/`, nicht im Cargo-Projekt von `src-tauri`); gebaut und zum `.vtxaddon` gepackt wird mit `node scripts/build-addon-mcp.mjs` (CI-Job `addon-mcp`). Anleitung für Entwickler: [ADDONS.md](ADDONS.md) (Wegweiser, deklarative Add-ons), [ADDONS-ENTWICKLUNG.md](ADDONS-ENTWICKLUNG.md) und
[ADDONS-PROTOKOLL.md](ADDONS-PROTOKOLL.md) (Add-ons mit Code), Beispiele in `docs/addon-beispiel/`.

### Add-on-Laufzeit (Add-ons mit Code)

Ein Add-on mit `run` ist ein **eigener Prozess** (ohne Shell gestartet, mit fester Umgebungs-Auswahl), der mit VisuTeX
**JSON-RPC 2.0, eine Nachricht je Zeile (NDJSON)** über stdin/stdout spricht. Es gibt **keinen Sandkasten**: Der Prozess
läuft mit den Rechten des Nutzers, deshalb ist jedes Code-Add-on nach der Installation **aus** (`codeEnabled` in
`addons-state.json`) und wird erst über den Schalter *Code aktiv* gestartet. Rust entscheidet, das Fenster führt aus:

```
Add-on-Prozess ──stdout/stdin──▶ addon_runtime/process.rs   Prozess, Zeilen, Prozessbaum beenden, Protokolldatei
                                       │
                                addon_runtime/supervisor.rs  Zustände, initialize/shutdown, Neustart-/Hänge-/Rate-Regel,
                                       │                      Ereignis-Warteschlange, validate_incoming (core/addon_protocol.rs)
                                addon_runtime/host.rs        Host-API: compile, project, ui, settings, commands
                                       │
          ┌────────────────────────────┼─────────────────────────────┐
  project.rs / settings.rs     bridge.rs (document.*, selection.*)    ui.* / Ereignisse
  Dateien im Projektordner,    Momentaufnahme ◀─▶ Fenster              Tauri-Ereignisse „addon-ui“,
  Einstellungen (Rust)         (Ereignis „addon-request“ →             „addon-commands“, „addon-status“
                               Befehl addon_respond)                          │
                                       │                                      ▼
                          src/addons/hostBridge.ts, useAddonHost.ts   Fenster: lesen/anwenden (ein Undo-Schritt),
                                                                       Dialoge, Statuszeile, Befehle im Menüband
```

| Ort | Aufgabe |
|---|---|
| `src-tauri/src/core/addon.rs` | Manifest inkl. Code-Felder (`run`, `requires`, `commands`, `events`, `settings`, `apiVersion`), Plattformauswahl, Ersetzungen `${…}`, `API_VERSION` |
| `src-tauri/src/core/addon_protocol.rs` | rein: Zeilenrahmen `LineFramer`, Nachrichten, `ErrorCode` (für v1 eingefroren), **`METHODS`** (Methodentabelle mit Parameterprüfern, `doc`/`example`), `validate_incoming` |
| `src-tauri/src/core/addon_api.rs` | rein: Blockliste (Format 1), Fragment-Import `latex_to_blocks`, Zuordnung `editLatex` ↔ Block, Suchen (`find_in_code`/`find_in_blocks`), Pfadprüfung `project_path` |
| `src-tauri/src/addon_runtime/process.rs` | Prozess starten (Job-Objekt unter Windows, Prozessgruppe unter Unix), Umgebung, Lesen/Schreiben mit begrenzten Warteschlangen, Beenden des ganzen Baums |
| `src-tauri/src/addon_runtime/supervisor.rs`, `dispatch.rs` | Zustandsautomat je Add-on, Fristen (10 s/3 s/2 s), Neustart-Regel, Ereignisse (`documentChanged`/`selectionChanged` zusammengefasst), `HostDispatch` |
| `src-tauri/src/addon_runtime/bridge.rs` | Rundweg Rust ↔ Fenster für `document.*`/`selection.*`: Frist 15 s, Revision, Antwort nur vom adressierten Fenster, `WindowClosed` |
| `src-tauri/src/addon_runtime/host.rs`, `project.rs`, `settings.rs` | restliche Host-API: Kompilieren, Projektdateien, Dialoge/Statuszeile, Einstellungen, Fenster-Ereignisse |
| `src-tauri/src/addon_runtime/log.rs`, `app.rs` | Protokoll je Add-on (rollierend, Geheimnisse geschwärzt, Mitschnitt im Entwicklermodus), Anbindung an Tauri (ein Supervisor je App, Autostart, Beenden mit der App, Befehle `addons_runtime_status`, `addons_restart`, …) |
| `src/addons/` | `hostBridge.ts`/`useAddonHost.ts` (Fenster-Seite der Host-API), `AddonDialog.tsx`, `AddonStatusItems.tsx`, `addonCommands.ts`/`useAddonCommands.tsx` (Befehle in Menüband, Befehlspalette, Kürzel), `AddonRuntimePanel.tsx` (Status, Protokoll, Einstellungen, Entwicklermodus in der Verwaltung), `addonEvents.ts` (Entprellung) |
| `src-tauri/src/bin/test_addon.rs` | Test-Add-on (Feature `test-addon`) für `tests/addon_runtime.rs`, `tests/addon_supervisor.rs` |
| `docs/addon-beispiel/sdk/` | SDK-Dateien (Python, Node) und Probe-Host `probehost.py` zum Testen ohne VisuTeX; Rust-SDK unter `addons/sdk-rust/` |

Leitplanken: Das Modul ist **panikfrei** (Clippy verbietet `unwrap`/`expect`/Indizierung; im Release bricht eine Panik die
App ab); nirgends blockiert eine Sperre über Datei- oder Prozess-E/A; alle Puffer sind begrenzt. Jede ändernde
Methode ist **ein Undo-Schritt**; neue und ersetzte Blöcke entstehen über den Fragment-Import (Quelltreue). `project.*`
erreicht nur den Projektordner (kanonisch geprüft), nie das geöffnete Hauptdokument oder eingebundene Teildateien.
Details der Schnittstelle: [ADDONS-PROTOKOLL.md](ADDONS-PROTOKOLL.md).

## Dateiformate

| Endung | Inhalt |
|---|---|
| `.visutex` | Projektdatei wie `.docx`: ZIP mit `<Name>.tex` (portables LaTeX), Bildern/Literatur/Teildateien, `LIESMICH.txt` und `visutex/` (`projekt.json` = Projekt Format v2: Einstellungen, Dokument-JSON, eigene Präambel, letzte Ansicht; `versionen/` = Verlauf). Ältere JSON-`.visutex` werden weiter gelesen (`container.rs`) |
| `.tex` | Beliebiges LaTeX; beim Speichern bleibt die Datei LaTeX (eingebundene Teildateien werden zurückgeschrieben; eine allein geöffnete Teildatei ohne Präambel bleibt eine Teildatei – nur der Inhalt, `core/partial_file.rs`) |
| `.vtxslides` | Präsentation (JSON): Folien, Elemente, Design, Raster; Bilder eingebettet |
| `.vtxaddon` | Add-on (ZIP mit `addon.json`, TeX-Dateien, SVG-Symbolen, Vorlagen) – siehe [ADDONS.md](ADDONS.md) |
| `.bib` | Literatur (BibTeX), im Projektordner |

## Ordnerstruktur

```
.
├── src/                          Oberfläche
│   ├── main.tsx, App.tsx         Einstieg, Koordination (Zustand, Aktionen, Tastenkürzel)
│   ├── api.ts                    typisierte Rust-Befehle (+ devMock.ts für den Browser)
│   ├── components/               Ribbon, Datei-Bereich (Backstage), Dialoge, PDF-Vorschau,
│   │                             Code-Ansicht, Lineal, Suche, Systemprüfung, Add-ons. Menüband: RibbonParts.tsx
│   │                             (Bausteine für Dokument, Formel, Folien), ribbonFit.ts (Einklappen),
│   │                             commandHints.ts + HoverTip.tsx (Kurzbeschreibungen)
│   ├── addons/                   Add-ons mit Code, Fenster-Seite: Host-API (hostBridge.ts), Dialoge, Statuszeile,
│   │                             Befehle in Menüband/Befehlspalette, Prozessanzeige der Verwaltung
│   ├── editor/                   Tiptap: Schema (Node-testbar), Erweiterungen, NodeViews,
│   │                             Seitenumbruch/Paginierung, Suche, Tabellenbeschriftung
│   ├── latex/                    Einstellungen, Dokumentsprachen (document-languages.json),
│   │                             Mini-Renderer (KaTeX), siunitx-Anzeige, texErrors.ts, previewNotice.ts
│   ├── windowSession.ts          Sitzung/Wiederherstellung je Fenster
│   ├── slides/                   Folien-Editor: Modell, Darstellung, Editor, Textfelder
│   ├── sketch/                   Skizzen-Werkzeug (TikZ/CircuiTikZ)
│   ├── shortcuts/                Tastenkürzel: Befehle, Belegung, Reiter „Tastenkürzel“; quickAccess.ts (Schnellzugriff)
│   ├── math/                     Formel-Editor: MathLive-Feld (MathEditor.tsx), Registerkarte „Formel“
│   │                             (MathRibbon.tsx), Symbole/Strukturen (mathCatalog.ts), Verbindung (mathBridge.ts)
│   ├── i18n/                     Oberflächensprachen: index.ts + locales/<code>.json
│   ├── state/                    Laufzeitkontext für NodeViews
│   └── monaco/                   LaTeX-Unterstützung für den Code-Editor
├── src-tauri/                    Rust
│   ├── src/lib.rs                Tauri-Befehle (dünn, async/spawn_blocking)
│   ├── src/core/                 reine Logik, ohne Tauri:
│   │   ├── export.rs / import.rs     Dokument ⇄ LaTeX
│   │   ├── docx/                     Dokument ⇄ Word (.docx): package (ZIP-Grenzen), read/write, omml/math_write (Formeln)
│   │   ├── preamble.rs, settings.rs  Präambel, Einstellungen (validiert)
│   │   ├── changes_setup.rs          Paket `changes`: Befehlsnamen (`\added`/`\chadded`), Rückfallzeilen, Autoren
│   │   ├── partial_file.rs           Teildateien ohne Präambel (nur den Inhalt speichern)
│   │   ├── languages.rs              Dokumentsprachen (liest document-languages.json)
│   │   ├── slides.rs                 Präsentation → Beamer
│   │   ├── sketch.rs, sketch_catalog.rs  Skizze → TikZ, Bauteilkatalog
│   │   ├── chart.rs                  Diagramme aus Daten → pgfplots
│   │   ├── daten/                    CSV/Excel lesen, Verknüpfungs-Marker
│   │   ├── review.rs, synctex.rs, diff.rs, identifiers.rs  Abgabe-Check, PDF ↔ Dokument, Vergleich, DOI/ISBN
│   │   ├── cursor.rs, texlog.rs      Cursor-Sync visuell ↔ Code, TeX-Log → Fehlerarten
│   │   ├── bibtex.rs, analysis.rs, project.rs, includes.rs, macros.rs, markers.rs, escape.rs, addon.rs
│   │   ├── support.rs                eigene TeX-Dateien (deutscher IEEE-Stil) für Kompilieren und Export
│   │   ├── svg.rs                    SVG sicher lesen (Bildverweise nur als data:-URL, Schriften einmal geladen)
│   │   ├── addon_protocol.rs, addon_api.rs  Protokoll/Methodentabelle und Blockliste/Fragment-Import für Code-Add-ons
│   ├── src/compile.rs, prepare.rs, texbundle.rs, pdf.rs, preview.rs   Kompilieren und Vorschau
│   ├── src/tex_worker.rs, texformat.rs   Setz-Dienst (Kindprozess `--tex-dienst`), Präambel-Format (standardmäßig aus)
│   ├── src/pdf_worker.rs                 fremde PDFs (PDF-Notizen) im Kindprozess `--pdf-notizen` (Zeit-, Speicher-,
│   │                                      Antwortgrenzen; im Release kein Rückfall in den App-Prozess)
│   ├── src/files.rs, images.rs, fonts.rs, system.rs, zotero.rs, addons.rs, templates.rs
│   ├── src/references.rs, history.rs, container.rs  Literatur per DOI/ISBN, Versionsverlauf, Projektdatei (ZIP)
│   ├── src/addon_runtime/        Laufzeit der Add-ons mit Code: Prozess, Aufsicht, Fenster-Brücke, Host-API, Protokolldatei
│   ├── src/embedded.rs           eingebettetes TeX-Bundle/Add-ons beim Start entpacken
│   ├── src/linux_grafik.rs       Linux: WebKitGTK-Grafik (NVIDIA, AppImage) vor GTK einstellen
│   ├── vendor/                   lokal korrigierte Bibliotheken (je `VISUTEX-PATCH.md`)
│   ├── src/share.rs              Teilen der gespeicherten Datei (Windows-Teilen-Fenster, Linux: xdg-email)
│   ├── src/launch.rs             per Doppelklick übergebene Dateien (.vtxaddon, .visutex, .vtxslides, .tex), Single-Instance
│   ├── src/fenster.rs            Fenster: verteilen, öffnen, nebeneinander anordnen
│   ├── src/setup.rs, updates.rs  Einrichtung (Installationsort, Verknüpfungen, Autostart, Dateitypen, Deinstallation),
│   │                             Update-Suche und -Installation über GitHub-Releases
│   ├── src/bin/                  Entwicklerwerkzeuge (TeX-Bundle, Skizzen-Symbole)
│   ├── resources/                tex-bundle.zip, sketch-symbols.json, mitgelieferte Add-ons (in die EXE eingebettet),
│   │                             tex/visutex-ieee-de.bst (deutscher IEEE-Stil, per include_str! eingebettet)
│   └── tests/                    Round-Trip, Fremddokumente, Kompilier-Pipeline
├── tests/                        Node-Tests + Fixtures (Volltest-Dokument, Fremddokumente, Folien)
├── scripts/                      setup.mjs (Einrichtung), i18n-*.mjs (Übersetzungen), check-latex-engines.sh, portable.mjs (Testversion)
├── docs/                         diese Dokumentation (ADDONS*.md: Add-ons; addon-beispiel/: Beispiele und SDK)
├── packaging/                    Arch-Linux-PKGBUILD, linux/visutex-mime.xml (eigene Dateitypen für deb/rpm)
└── .github/workflows/build.yml   CI: Windows + Linux, Tests, Installation auf mehreren Distributionen
```

## Mitgeliefert (keine externe LaTeX-Installation nötig)

- **TeX-Engine**: Tectonic, statisch eingebunden (C-Bibliotheken über vcpkg).
- **TeX-Bundle** `resources/tex-bundle.zip`: alle benötigten Pakete, Klassen, Schriften und Silbentrennmuster
  (auch für alle Dokumentsprachen, Beamer, CircuiTikZ); optional lädt die App fehlende Pakete online nach.
- **Schriften** für die Anzeige: Latin Modern (Roman, Sans).
- **WebView2** (Windows) installiert der Installer bei Bedarf.

## Sprachen

- **Oberfläche**: Deutsch ist die Quellsprache (die Texte im Code sind die Schlüssel), Übersetzungen in
  `src/i18n/locales/<code>.json` (en, fr, es, it, pt, nl, pl). Fehlt ein Text, gilt Englisch, dann Deutsch.
- **Dokument**: 24 Sprachen mit babel-Option, Anführungszeichen, Dezimalzeichen, siunitx-Locale und Beschriftungen in
  `src/latex/document-languages.json` – dieselbe Datei für Rust und Oberfläche.
