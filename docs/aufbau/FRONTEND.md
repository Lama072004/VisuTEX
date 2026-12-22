# Frontend-Aufbau (React / TypeScript / Tiptap 3)

Entwickler-Doku zur Oberfläche in `src/`. Sie vertieft [../ARCHITEKTUR.md](../ARCHITEKTUR.md) (Gesamtbild, Datenfluss,
Ordnerstruktur) und wiederholt es nicht. Grundlage für die Detailplanung neuer Funktionen. Alle Zeilenangaben beziehen sich
auf den Stand dieser Doku und können sich verschieben; Funktions- und Dateinamen sind der stabile Anker.

Größenordnung (Zeilen): `App.tsx` 2991, `nodeViews.tsx` 1324, `Ribbon.tsx` 1315, `SlideEditor.tsx` 1779,
`SketchPad.tsx` 1537, `schema.ts` 904, `pagination.ts` 545, `api.ts` 434, `App.css` 4630.

Technik (`package.json`): React 19, Tiptap 3.31 (`@tiptap/core`, `react`, `starter-kit`, `extension-table`, `extension-image`,
`text-style`, `text-align`, `subscript`, `superscript`, `pm`), Monaco 0.57 (lokal), KaTeX 0.16, MathLive 0.111,
`lucide-react` (Symbole), Vite 8, TypeScript 6 (`strict`, `noUnusedLocals`, `noUnusedParameters`). Kein State-Manager, kein Router,
kein UI-Kit: Zustand liegt in React-`useState`/`useRef` und in einem kleinen eigenen Store (`src/state/runtime.ts`).

---

## 1. `src/App.tsx` – Koordination

> **Stand 2026-11-15 (Aufteilung):** `Workspace` ist in Module unter `src/workspace/` zerlegt (App.tsx ≈ 1340 Zeilen).
> `App.tsx` hält den quer genutzten Zustand (`docState`, `settings`, `mode`, `code`, `dirty`, `view`, `docCode`/`codeBase`,
> `stateRef`), `useEditor`, die `lazy()`-Chunks, `window.__visutex` und das JSX-Gerüst. Ausgelagert: `appPrefs.ts`,
> `windowContext.ts` (F41-Konstanten), `documentState.ts` (Typen `DocState`, `CodeBase`, `StateSnapshot`, Helfer),
> `insertForms.ts`, `ribbonActions.ts` (`RibbonActions`), `shortcutRunner.ts` (Befehle + globaler Tasten-Listener),
> Hooks `useSystemSetup`, `useWindowSync`, `useSlidesSession`/`useSlidesActions`, `useDocumentFiles` (1.3),
> `useModeSwitch`/`usePendingReveal` (1.4), `useCompile` (1.5), `useVersionHistory`, `useLatexMirror`, `useRecovery` (1.6),
> Komponenten `TitleBar`, `OutlinePane`, `StatusBar`/`NoticeList`. Hooks stehen an der Stelle des früheren Blocks
> (gleiche Effekt-Reihenfolge). Die Zeilenangaben unten beschreiben den Stand **vor** der Aufteilung; Funktionsnamen gelten weiter.

`App` (Zeile 166) ist nur der Rahmen `DialogProvider > Workspace`. Alles Wesentliche steht in **einer** Funktionskomponente
`Workspace` (Zeile 174 bis 2989): rund 45 `useState`, 30 `useRef`, 31 `useEffect`. Es gibt keine Aufteilung in Hooks oder
Kontexte; Teilbereiche werden über `useCallback` und die Ref-Spiegel `stateRef`/`saveRef`/`compileRef` getrennt.

### 1.1 Zuständigkeiten nach Zeilenbereich

| Zeilen | Zuständigkeit |
|---|---|
| 1-82 | Importe; `lazy()`-Chunks für `CodeView`, `SlideEditor`, `SketchPad`, `ChartDialog`, `CompareDialog` (72-77, „erst beim Öffnen laden“) |
| 83-162 | App-Einstellungen `AppPrefs` mit Vorgaben (85-101), Lader `loadPrefs`/`loadRecent`/`loadRecovery` (103-137), `stripPreviews` (141), Typen `DocState`, `Notice` (152-154), Einfügevorlagen `TIKZ_TEMPLATES`, `LATEX_TABLE_TEMPLATE` (156-162) |
| 175-298 | Zustand: Sprache (176-189), Theme (190-191), `docState` (193), `settings` (194), `customPreamble` (195), `mode` (196), `code` (197), `dirty` (198), `view` (199-207), Folien-Sitzung mit lokaler Sicherung (211-230), Dialog-/Panel-Zustände (231-274) |
| 276-289 | Abgleich-Refs: `docCode`, `codeBase`, `lastCompiled`, `lastCompiledLatex`, `lastCompileInfo`, `stateRef` (Spiegel für Callbacks) |
| 291-298 | `notify` (Hinweiszeilen, 6 s bzw. 12 s bei Fehlern), `markDirty` |
| 300-326 | `useEditor({ extensions: appExtensions(), … })`, Einfügen/Ziehen von Bilddateien, `onUpdate` setzt `dirty` (außer bei Meta `RUNTIME_META`) |
| 328-426 | Format übertragen (328), `setRuntime(...)` für NodeViews (332-334), Präambel-Makros (337-352), Präambel für Block-Vorschau (355-365), Rechtschreibsprache (368-372), Seitengeometrie und Paginierung (374-401), Analyse in Rust, entprellt 500 ms (403-426) |
| 428-580 | Theme/Akzentfarbe/localStorage (430-454), Formatierungszeichen (456-458), Add-ons (460-468), TeX-Optionen und Systemprüfung (469-502), Einrichtung und Update-Suche (504-542), Paketordner/Bundle/Online (544-573), Fenstertitel (576-580) |
| 582-605 | `setSettings`/`updateSettings`, zuletzt geöffnete Dateien |
| 607-662 | Folien-Sitzung: `showSlides`, `confirmDiscardSlides`, `replaceSlides`, `newPresentation`, `openPresentation` |
| 664-786 | Dokument öffnen: `applyOpened` (664), `confirmDiscard` (704), `newDocument` (717), `openDocument` (734), per Doppelklick übergebene Dateien (773-786) |
| 788-946 | LaTeX bilden und speichern: `currentLatex` (789), `syncFromCode` (805), `saveAs` (840), `saveTo` (857), `saveDocument` (906), `exportTex` (915), `exportZip` (932) |
| 948-1104 | Kompilieren: `offerPackageDownload` (951), `compile` (973), `autoCompile` (1025), `revealBlock` (1049), `jumpFromPdf` (1068), Abgabe-Check `runReview` (1090) |
| 1106-1339 | Versionen/Vergleich: `versionStore` (1109), `loadHistory` (1117), `recordVersion` (1135), `saveVersion` (1159), `compareVersion`, `compareWithFile`, `restoreVersion` (1214), `renameVersion`, `deleteVersion`; `showInPdf` (1301), `exportPdf` (1323) |
| 1341-1373 | `savePdf`, automatisches Kompilieren (2,5 s nach Änderung, nur bei offener PDF-Vorschau) |
| 1375-1409 | Ansicht wechseln: `setMode` (1377), `onCodeChange` (1403) |
| 1411-1528 | Wiederherstellung (1413-1456), `restoreRecovery` (1458), externe Dateiänderung beim Fokus (1470-1495), Schließen mit Rückfrage (1497-1514), Erststart (1517-1528) |
| 1530-1883 | Einfügen/Bearbeiten: Bilder (1534-1575), `setNodeAttrs` (1578), Dialoge `footnoteForm` … `verticalSpaceForm` (1586-1756), `insertEnvironment` (1757), Literaturdatei (1827-1862), `insertCitationValue`, `insertChart` (1863-1883) |
| 1885-1972 | `editNode`: Bearbeitungsanfragen aus NodeViews (siehe 1.5) |
| 1974-2348 | Objekt `actions: RibbonActions` (rund 55 Aktionen für das Menüband) |
| 2350-2368 | Nur Entwicklung: `window.__visutex` für E2E-Tests (WebView2-Remote-Debugging) |
| 2370-2476 | Tastenkürzel: `runShortcut` (2373), globaler `keydown`-Listener in der Capture-Phase (2446-2476) |
| 2478-2528 | Seitenlayout (CSS-Variablen aus `settings`), Zoom per Strg+Mausrad, aktuelle Seite |
| 2530-2989 | JSX: Titelleiste, `Ribbon`, `workspace` mit Gliederung, `HistoryPanel`, `ReviewPanel`, `editor-pane` (Suche, `SketchPad`, `CompareDialog`, `ChartDialog`, Dokumentfläche mit `Ruler`/`PageCanvas`/`EditorContent`, `CodeView`), `PdfPreview`, Statuszeile, Hinweise, Dialoge, `SlideEditor`, `Backstage` |

### 1.2 Zustand: Wahrheit und Spiegel

- **Dokument-Wahrheit** ist der Tiptap-Zustand (`editor.getJSON()`), dazu `settings`, `customPreamble`. `code` ist nur in der
  Code-Ansicht maßgeblich.
- `stateRef` (288-289) wird bei **jedem Render** überschrieben und liefert Callbacks den aktuellen Stand, ohne sie neu zu
  erzeugen. Das ist das durchgehende Muster (`saveRef`, `compileRef`, `autoCompileRef`, `recordVersionRef`, `loadHistoryRef`,
  `runShortcutRef`, `slidesRef`).
- `docCode` (278): exakter Originalquelltext, solange der Editor unverändert ist. `onUpdate` setzt ihn auf `null` (323),
  ebenso `setSettings` (587). Ist er gesetzt, **hat er Vorrang** vor dem Export (`currentLatex`, 795-799) – das ist der
  Mechanismus für „Fremddokument wird zeichengenau zurückgeschrieben“.
- `codeBase` (280): Stand beim Wechsel in die Code-Ansicht (`code`, `generatedPreamble`, `assets`); Vergleichsbasis, um zu
  erkennen, ob der Code geändert wurde (`syncFromCode` 817, `onCodeChange` 1406).
- `contentVersion` (274): wird nach `setContent(..., { emitUpdate: false })` erhöht, damit abhängige Effekte (Analyse)
  neu laufen.

### 1.3 Öffnen und Speichern

- **Öffnen**: `openDocument` → Dateidialog (`@tauri-apps/plugin-dialog`) → je Endung: `.vtxaddon` in die Installationsschlange
  `addonQueue`, `.vtxslides` an `openPresentation`, sonst `confirmDiscard` + `api.loadProject(path)` → `applyOpened`.
  `applyOpened` (664) setzt Einstellungen, Präambel, Dokument (`setContent` ohne Update-Ereignis), `docCode = project.code`,
  `docState` (inkl. `stamp` für externe Änderungen) und startet je nach `lastMode` in Code oder Visuell.
- **Speichern**: `saveTo(path, kind, sourceRoot, versionName)` (857). Zuerst `syncFromCode()` (Code-Änderung ins Dokument).
  - `kind === "tex"`: `currentLatex()` → `api.exportTex(path, latex, assets, sourceRoot)`; danach legt die Oberfläche selbst
    eine Version an (`recordVersion` → `api.historySnapshot`).
  - `kind === "visutex"`: `Project`-Objekt (`format: "visutex-project"`, `version: 2`, Einstellungen, `editor.getJSON()`,
    Präambel, `lastMode`, `code`) → `api.saveProject(...)`; die Version legt hier Rust beim Speichern an.
  - Danach `docState` neu, `dirty=false`, `rememberRecent`, Wiederherstellungsdaten löschen.
- Dateien ohne Pfad oder `temporary` gehen über `saveAs` (840). Exportiert wird über `exportTex` (915, `.tex`) und
  `exportZip` (932, LaTeX-Projekt ohne VisuTeX-Daten); beide rufen zuerst `syncFromCode`.

### 1.4 Visuell ↔ Code und Positionsabgleich

1. **Visuell → Code** (`setMode("code")`, 1381-1394): `api.exportDocument(doc, settings, customPreamble)`; Text = `docCode ??
   exported.latex`; `codeBase` setzen; Suche schließen; Format-Übertragen beenden.
2. **Code → Visuell** (`setMode("visual")` → `syncFromCode`, 805-838): nur wenn sich der Code gegenüber `codeBase.code`
   geändert hat, `api.codeToDocument({ code, settings, generatedPreamble, customPreamble, projectRoot })`. Ergebnis
   (`document`, `settings`, `customPreamble`, `rawBlockCount`, `missingResources`) ersetzt den Editorinhalt; `docCode = code`.
   Fehler zeigt ein Dialog, die Ansicht bleibt dann in Code.
3. **Block ↔ Zeile (SyncTeX)**: `exportDocument` liefert `blockLines` (je oberstem Block `[erste, letzte Zeile]`, `[0,0]` für Blöcke
   ohne Code). `compile` merkt sie mit der `pdfId` in `lastCompiled` (982). Nur wenn der exakte `docCode` mit dem Export
   übereinstimmt, gelten sie auch für ein Fremddokument (796-797).
   - PDF → Dokument: Doppelklick in `PdfPreview` → `jumpFromPdf` (1068) → `api.synctexToSource` → Zeile → im Visuellen
     `blockForLine` (`src/editor/syncLines.ts`) + `revealBlock` (1049: Auswahl, `scrollIntoView`, `flashBlock`), in der
     Code-Ansicht Wechsel nach Code und `revealLine`.
   - Dokument → PDF: `showInPdf` (1301): Zeile = Cursorzeile der Code-Ansicht (`codeCursorLine`) bzw. `lineForBlock` des
     obersten Blocks an der Auswahl → `api.synctexToPdf` → `pdfReveal` (PdfPreview scrollt und markiert).
   - Compiler-Meldung → Code: Klick in der PDF-Vorschau wechselt nach Code und setzt `revealLine` (2751-2754).
4. **Cursor-Sync (K2)**: Beim Umschalten (beide Richtungen) bleibt die Schreibmarke an derselben Stelle.
   `src/editor/cursorSync.ts` (`hintAt(doc, pos)` → Block + Texthinweis, `posFor(doc, BlockCursor)` → Dokumentposition,
   Atome wie Formeln/Bilder zählen nicht als Text; Regeln entsprechen `core/cursor.rs`). Die App ruft `api.cursorToCode` /
   `api.cursorToBlock` (Rust rechnet), setzt in Monaco `revealLine`/Position bzw. in ProseMirror nur eine **Auswahl-
   Transaktion** (kein `onUpdate`, kein `dirty`, kein Undo-Eintrag). Anker ist die Schreibmarke, wenn sichtbar, sonst der
   erste sichtbare Block/die erste sichtbare Zeile; keine Markierungsbereiche. Die Blockzeilen für Fremdcode liefert
   `exportDocument` mit `exactCode` (`blockLines`, `blockLinesLocated`). Test `tests/cursor-sync.test.mjs`.
5. **Fehlerkarten (K4)**: `PdfPreview` zeigt jede Meldung als Karte; Text und Aktion kommen aus `src/latex/texErrors.ts`
   (3.). Sprung (`canJump`: nur Hauptdokument mit Zeile): Code-Ansicht → `reveal { line, column, token }`; visuell →
   `cursorToBlock(kompilierter Code, blockLines, line, column)` → `posFor` → Auswahl + `flashBlock`; Präambel/ohne Block →
   Wechsel in die Code-Ansicht.

### 1.5 Kompilieren

`compile` (973): `currentLatex()` → `api.compileDocument(latex, root, assets, allowOnline)`; Fortschrittstext über das Tauri-Ereignis
`compile-progress` (`api.onCompileProgress`). Ergebnis geht in `compileStatus` (`idle | compiling | done | failed`, siehe
`CompileStatus` in `PdfPreview.tsx`), Meldungen in `codeMessages` (Monaco-Marker), Kennzahlen in `lastCompileInfo` (für den
Abgabe-Check). Bei Fehlern wird die PDF-Vorschau geöffnet; fehlende TeX-Dateien lösen `offerPackageDownload` aus (Nachladen,
Speicherort wählen). `autoCompile` (1025) läuft höchstens einmal gleichzeitig plus ein Nachlauf und überspringt unverändertes
LaTeX (`lastCompiledLatex`).

### 1.5a Live-PDF (R3-7/R3-8, `src/workspace/useCompile.ts`)

Das Kompilieren liegt seit der Aufteilung von `App.tsx` im Hook `useCompile`; die Zeilenangaben in 1.5 sind veraltet.
- `LIVE_DEBOUNCE_MS = 600`: Ist `prefs.autoCompile` an und die PDF-Vorschau offen, plant das Editor-Ereignis `update` (in
  der Code-Ansicht die Änderung von `code`) einen Lauf `autoCompile`. Unverändertes LaTeX (`lastCompiledLatex`) wird
  übersprungen. Live-Läufe (`api.liveCompile`) ersetzen einander, `compileDocument` (F5) bricht sie ab; nur der jüngste
  Lauf schreibt Status und Ergebnis, `failure.cancelled` wird ignoriert.
- Statuszeile (`src/workspace/StatusBar.tsx`): „PDF wird gesetzt …“ bzw. „✓ PDF aktuell (exakt)“ (Merker `compiledPdf.revision`).
- `PdfPreview.tsx`: Seitenschlüssel = Index, `fingerprint` aus `result.pageFingerprints`; ein Bild wird nur bei geändertem
  Fingerabdruck neu geladen und erst nach dem Laden ersetzt; beim Setzen bleibt das letzte PDF stehen (Scrollposition).
- Schalter in der Backstage: „PDF-Vorschau automatisch aktualisieren (bei geöffneter Vorschau)“.

### 1.6 Wiederherstellung

**Je Fenster seit F41** (`src/windowSession.ts`, reine Funktionen auf einem `KeyValueStore`, Test
`tests/window-session.test.mjs`): `sessionId` (je Fenster in `sessionStorage`), Schlüssel `visutex-recovery:<sitzung>` und
`visutex-slides-recovery:<sitzung>` (`recoveryKey`/`sessionOfKey`), Lebenszeichen `visutex-alive:<sitzung>` alle 20 s
(`writeHeartbeat`; verwaist erst nach 60 s, `heartbeatFresh`/`pruneHeartbeats`), `waitingRecoveries`/`listRecoveries` (welche
Sicherungen warten), `adoptRecovery` (Umbenennen: erst schreiben, dann löschen), `removeOwnRecovery`, `samePath`,
`isMainWindow`. Das erste Fenster bietet verwaiste Sicherungen nacheinander an (Wiederherstellen · Später · Verwerfen), nie
automatisch; der alte Schlüssel ohne Sitzung wird übernommen. Schließen/Speichern löscht nur die eigene Sicherung.
Einrichtung/Update-Suche/Systemprüfung laufen nur im ersten Fenster; `storage`-Ereignisse gleichen `visutex-prefs` und
`visutex-recent` ab. `api.openDocuments` (Öffnen/Neu: „here“ oder anderes Fenster), `api.windowReport`, `api.flushAllWindows`
(`flush-recovery` → `recovery-flushed`, Frist 3 s; `prepareQuit` in App vor Update/Einrichtung/Deinstallation mit Rückfrage
über geänderte Fenster). Alte Zeilenangaben unten beschreiben den Zustand vor F41.

- Dokument: `visutex-recovery` (1413-1456): 3 s nach der letzten Änderung, bei Dauertippen spätestens alle 20 s;
  `Recovery` = Name, Zeit, Wurzel, Pfad, Art, kompletter `Project`. Schreibfehler (Speicher voll) werden still verworfen.
  `restoreRecovery` (1458) öffnet über `applyOpened` und setzt `dirty`. Angeboten wird sie im Datei-Bereich (`recovery`-Prop).
- Folien: `visutex-slides-recovery` (220-230), 1,5 s verzögert, nur solange `slidesSession.dirty`.
- Externe Änderung: beim Fensterfokus `api.fileStamp(path)` gegen `docState.stamp` (1470-1495) → Dialog „Externe Version laden?“.
- Schließen: `onCloseRequested` (1497-1514) fragt bei `dirty` nach.

### 1.7 Bearbeitungsanfragen aus NodeViews

NodeViews rufen `getRuntime().editNode({ type, pos })` (siehe 6.3). Die App setzt dort in `useEffect` (1970-1972) `editNode`
und `chooseImage`. `editNode` (1885) verzweigt über `request.type` (`citation`, `footnote`, `acronym`, `crossReference`,
`rawLatexInline`, `pageBreak` (nur Abschnittsumbruch), `quantity`, `verticalSpace`, `sketch`, `chart`, `environmentBlock`) auf
Dialoge (`dialogs.form`, `CitationDialog`, `SketchPad`, `ChartDialog`) und schreibt Ergebnisse mit `setNodeAttrs` (1578)
zurück. `image`, `table`, `link` stehen im Typ `EditRequest`, werden aber in `editNode` nicht behandelt (Bild: `editImage`
im Menüband).

### 1.8 Datenfluss zu Rust (`src/api.ts`)

`api` ist ein Objekt mit rund 75 typisierten Funktionen; jede ruft `call<T>(command, args)` (263). In Tauri ist das
`invoke`, im reinen Browser (`npm run dev`) lädt `call` dynamisch `src/devMock.ts` (90 Zeilen, nur wenige Befehle). Fehler
kommen als String oder Objekt mit `message`; `errorText` (256) vereinheitlicht. Datei-URLs für `<img>` über
`fileUrl`/`projectFileUrl` (`convertFileSrc`, Tauri-Asset-Protokoll). Gruppen:

| Gruppe | Befehle (Auswahl) |
|---|---|
| Dokument ⇄ LaTeX | `exportDocument`, `codeToDocument`, `analyzeDocument`, `checkResources`, `reviewDocument` |
| Kompilieren/PDF | `compileDocument`, `renderPdfPageSvg`/`renderPdfPage`, `savePdf`, `synctexToSource`/`synctexToPdf`, Ereignis `compile-progress` |
| Vorschau | `renderLatexPreviews`, `renderTikz`, `resolveImage`, `preambleMacros` |
| Projekt/Dateien | `newProject`, `loadProject`, `saveProject`, `exportTex`, `exportLatexZip`, `projectCopy`, `fileStamp`, `allowProjectDir`, `importImage(Data)` |
| Verlauf | `historyList/Location/Snapshot/Read/RestoreFiles/Rename/Delete`, `compareTexts` |
| Literatur | `readBib`, `addBibEntries`, `lookupReference`, `zoteroStatus/Search/Import` |
| Skizze/Diagramm | `sketchToLatex`, `sketchFromCode`, `sketchCatalog`, `chartToLatex`, `chartFromCode`, `chartParseTable` |
| Folien | `slidesToLatex`, `slidesLoad`, `slidesSave`, `slidesReadImage`, `slidesCompile` |
| Add-ons/Vorlagen | `addonsList/Install/Remove/SetEnabled/Save/Export/Inspect/Problems/OpenFolder/IconPreview`, `templatesList`, `startupFiles` |
| System | `appInfo`, `setTexOptions`, `systemCheck`, `setup*`, `updateCheck/Install`, `shareFile` |

Registriert werden die Rust-Seiten in `src-tauri/src/lib.rs` (`generate_handler!`, Zeile 1850).

---

## 2. Editor (`src/editor/`)

### 2.1 Schema (`schema.ts`)

`schema.ts` ist **frei von React/JSX** und wird von der App und den Node-Tests gemeinsam benutzt (`getSchema(baseExtensions())`,
`tests/schema.test.mjs`). Hilfsfunktionen für Attribute: `dataAttribute(name, fallback)` (26: als `data-*` im DOM, Boolean/Zahl
werden zurückgewandelt) und `jsonAttribute(fallback, keepOnSplit)` (47: nur im JSON, nicht im DOM). `baseExtensions(overrides)`
(861) liefert die Liste; `overrides` ersetzt Knoten gleichen Namens durch Varianten mit NodeView (so bleibt das Schema gleich).

**Knoten aus StarterKit/Erweiterungen:** `doc`, `paragraph`, `text`, `heading` (Stufen 1-6), `blockquote`, `bulletList`,
`orderedList`, `listItem`, `codeBlock`, `horizontalRule`, `hardBreak`; `table`, `tableRow`, `tableHeader`, `tableCell`; `image`.

**Eigene Block-Knoten**

| Knoten | Art | Attribute (außer Quelltreue) |
|---|---|---|
| `mathBlock` | Atom | `latex`, `numbered`, `label`, `environment` (equation, align, gather, multline, eqnarray) |
| `tikzBlock` | Atom | `code`, `environment` (tikzpicture, circuitikz), `options`, `caption`, `label`, `placement`, Float-Attribute, `preview`, `previewCode` (nur JSON/Laufzeit) |
| `image` (erweitert) | Atom | `latexPath`, `caption`, `label`, `widthPercent`, `graphicsOptions`, `placement`, `missingResource`, Float-Attribute |
| `subfigures` | Atom | `items` (`SubfigureItem[]`), `caption`, `label`, `placement`, Float-Attribute |
| `table` (erweitert) | Container | `caption`, `label`, `placement`, Float-Attribute, `tableStyle` (grid/booktabs/plain), `columnSpec`, `tableEnvironment`, `tableWidth`, `rowRules`, `fontSize`, `arrayStretch`, `breakAcrossPages`; Zellen: `align` |
| `frontmatterBlock` | Container (`block+`) | `kind` (confidentiality, dedication, summary, abstract, preface, appendix, declaration), `title`, `inToc` |
| `titlePage` | Atom | `title`, `subtitle`, `thesisType`, `degreeIntro`, `degree`, `institution`, `program`, `authorLabel`, `author`, `placeDate`, `supervisorLabel`, `supervisor`, `logoPath`, `logoSrc` |
| `directoryBlock` | Atom | `kind` (contents, figures, tables, acronyms, bibliography), `inToc`, `tocTitle`, `tocLevel`, `command`, `options` |
| `rawLatexBlock` | Atom | `rawLatex`, `missingResources` |
| `pageBreak` | Atom | `breakType` (page, section), `columns`, `orientation` |
| `verticalSpace` | Atom | `command` (vspace, vspace*, medskip, bigskip, smallskip, vfill), `size` |
| `environmentBlock` | Container (`block+`) | `name`, `args` |
| `maketitle`, `appendixMarker` | Atom | keine |
| `includeBlock` | Container (`block+`, isolating) | `file`, `command` (input/include/subfile), `preamble`, `postamble` |

**Eigene Inline-Knoten (alle Atome):** `inlineMath` (`latex`), `rawLatexInline` (`latex`), `citation` (`keys`, `label`,
`prenote`, `postnote`, `command` cite/citep/citet), `footnote` (`text`), `acronym` (`key`, `short`, `long`, `command`
ac/acs/acl/acf/acp), `crossReference` (`label`, `kind` ref/pageref/eqref/autoref), `quantity` (`command`, `value`, `value2`,
`unit`, `options`).

**Marks:** `bold`, `italic`, `strike`, `underline`, `code`, `link` (aus StarterKit; `link`: `openOnClick: false`, Protokolle http/https/mailto), `textStyle`
(erweitert um `userSetColor`; trägt `color`, `backgroundColor`, `fontFamily`, `fontSize`), `superscript`, `subscript`.

**Globale Zusatzattribute** (Extensions mit `addGlobalAttributes`):
- `SourceFidelity` (80): `sourceLatex`, `sourceKey`, `sourceTight` auf allen Typen in `sourceBlockTypes`; zusätzlich
  `inToc`/`tocTitle` (Überschrift), `listOptions`/`listEnvironment` (Listen), `itemLabel` (Listenpunkt), `environment`/
  `listingOptions` (Codeblock).
- `ParagraphFormat` (178): `lineHeight`, `indent`, `border`, `paragraphShading` (Absatz, Überschrift); `numbered`, `label` (Überschrift).
- `TextAlign` für `heading`/`paragraph`.

**`sourceBlockTypes`** (52-73): `paragraph`, `heading`, `blockquote`, `bulletList`, `orderedList`, `codeBlock`, `horizontalRule`,
`image`, `subfigures`, `table`, `mathBlock`, `tikzBlock`, `rawLatexBlock`, `directoryBlock`, `pageBreak`, `verticalSpace`,
`environmentBlock`, `maketitle`, `appendixMarker`, `includeBlock`. Der Kommentar nennt die Rust-Gegenstelle (`Exporter::block`).
**Nicht** darin: `frontmatterBlock`, `titlePage` (und alle Inline-Knoten). Ein neuer Blockknoten muss hier eingetragen werden,
sonst gibt der Export unveränderte Importe nicht zeichengenau zurück.

**Quelltreue im Frontend:** Die Oberfläche **erzeugt** `sourceLatex`/`sourceKey` nie, sie transportiert sie nur (Import setzt sie, Export
wertet sie aus). `jsonAttribute(null, false)` stellt sicher, dass sie beim Teilen eines Blocks (Enter) nicht auf den neuen Block
kopiert werden (`keepOnSplit: false`). Ändert der Nutzer einen Block, ändert sich dessen Ausgabe – Rust erkennt das am
Fingerabdruck. `tests/schema.test.mjs` prüft, dass diese Attribute den JSON-Round-Trip überleben.

### 2.2 Erweiterungen (`extensions.ts`)

`appExtensions()` (119) = `baseExtensions` mit 21 Overrides (`X.extend({ addNodeView: () => ReactNodeViewRenderer(XView) })`) plus
reine Editor-Plugins:

| Erweiterung | Datei | Wirkung |
|---|---|---|
| `SearchReplace` | `search.ts` | Treffer als Dekorationen, `setSearch`-Befehl, Ersetzen rückwärts per Transaktion; `findMatches` ist ohne DOM testbar (Atome zählen als `￼`) |
| `TableCaptions` | `tableCaptions.ts` | Tabellenbeschriftung als Widget-Dekoration ober-/unterhalb, nummeriert per CSS-Zähler, Inhalt über `latexToHtml` |
| `Pagination` | `pagination.ts` | Seitenumbrüche (2.3) |
| `FormattingMarks` | `formattingMarks.ts` | ¶, ·, ° und ↵ als Dekorationen (Breite 0), Befehl `setFormattingMarks`; ändert Dokument/Undo nicht |
| `CommentLayout` | `commentLayout.ts` | Randkommentare nicht übereinanderlegen (`transform: translateY`), Zoom herausgerechnet |
| `LayoutParagraphs` | `layoutParagraphs.ts` | Absätze nur aus unsichtbaren Layout-Befehlen (`layoutCommands.ts`) belegen keine Höhe |
| `ObjectEditKeys` | `extensions.ts` | bei NodeSelection: Enter/F2 öffnet die Bearbeitung (Element mit `data-edit-focus`), Zeichentasten tippen ins Codefeld |
| `SelectionHighlight` | `selectionHighlight.ts` | `vtx-in-selection` für vollständig markierte Blöcke ohne eigenen Text; Tabellen/Container als Ganzes |
| `SyncFlash` | `syncFlash.ts` | kurzes Aufleuchten eines Blocks (`flashBlock`), Dekoration statt DOM-Änderung |
| `ExtraKeys` | `extensions.ts` | `Mod-Alt-1/2/3/0`, `Mod-Enter` (Seitenumbruch) |

Nur `Pagination` hat Speicher (`editor.storage.pagination`: `pages`, `geometry`, `listeners`, `remeasure`) und den Befehl
`setPageGeometry`; Typen sind per `declare module "@tiptap/core"` ergänzt. Das Muster „reine Anzeige = Dekoration, Meta
`addToHistory: false`“ gilt für alle Plugins, damit Undo und Export unberührt bleiben.

### 2.3 Paginierung (`pagination.ts`)

Es wird **kein LaTeX gesetzt**, sondern die Browser-Darstellung gemessen und mit festen Seitenmaßen verglichen.
Das Ergebnis ist eine Näherung an den späteren PDF-Umbruch.

1. **Geometrie** (`PageGeometry`, in `App.tsx` 376-386): `pageHeight`, `marginTop`, `marginBottom` in CSS-Pixeln (mm × 96/25,4),
   `gap` = 28 px, `chapterNewPage` (nur Klasse `scrreprt`). Aktiv nur bei `view.paged && mode === "visual" && settings.columns === 1`.
2. **Einheiten** (`collectUnits`, 107): oberste Blöcke; Container (`bulletList`, `orderedList`, `listItem`, `blockquote`,
   `frontmatterBlock`, Tabellen mit `breakAcrossPages`) werden bis zu den Kindern zerlegt, `opens`/`closes` merken, welcher
   Container mit der Einheit beginnt/endet (Umbruch kommt dann vor den Container).
3. **Messung** (`computeBreaks`, 145): Abstandshalter werden zuerst entfernt, dann `getBoundingClientRect` je Einheit
   (Tabellenbeschriftung zählt mit, Zoom wird über `scale` herausgerechnet). Pro Einheit:
   - Erzwungener Seitenbeginn (`startsPage`): nach `pageBreak`, ganzseitiger Roh-LaTeX-Vorschau (`.is-fullpage`),
     `titlePage`, `directoryBlock`, Vorspann-Teil, bei `chapterNewPage` vor Überschrift 1.
   - Passt die Einheit nicht mehr auf die Seite: Umbruch **vor** der Einheit (`insertBreak`, Abstandshalter der Resthöhe);
     vorher wird eine direkt davor stehende Überschrift mitgenommen („Überschrift nicht allein am Seitenende“).
   - `paragraph` und `codeBlock` werden **zeilengenau geteilt** (`findLineBreak`, Binärsuche mit `coordsAtPos`), der
     Abstandshalter ist dann ein Inline-Widget (`display: block`).
   - Unteilbarer Block höher als die Satzfläche: Dekoration `vtx-oversize` mit Hinweistext, die Folgeseiten werden gezählt.
   - Kapitelname je Seite (`PageInfo.chapter`) und Flags `chapterStart`, `titlePage` für die Kopfzeilen-Vorschau.
4. **Darstellung**: Abstandshalter sind `Decoration.widget` (`side: -1`), bei Tabellenzeilen eine `<tr>`. Die weißen Blätter zeichnet
   `PageCanvas.tsx` hinter dem Editor aus `pages`.
5. **Leistung**: Messläufe sind entprellt (120 ms). `canSkip` überspringt den Lauf, wenn sich nur Text in Blöcken mit
   gleichbleibender Höhe geändert hat (außer Kapitelüberschriften und geteilte Absätze). Bildladen (`load`), Resize,
   `document.fonts.ready` und `setPageGeometry` lösen Neumessung aus. `placeCaretAfterGap` korrigiert den Cursor hinter
   Inline-Abstandshaltern.
6. **Grenzen** (siehe 8): kein Fußnotenplatz, keine Gleitobjekt-Platzierung, nur einspaltig.

### 2.4 Block-Vorschau (`latexPreview.ts`)

Für Roh-LaTeX (`RawLatexBlockView`) ruft die NodeView `requestPreview(latex)`. Anfragen werden 250 ms gesammelt und in **einem**
`api.renderLatexPreviews(preamble, blocks, projectRoot, allowOnline)` kompiliert (Rust: `preview.rs`); höchstens ein Lauf
gleichzeitig (`busy`). Ergebnis `BlockPreview = { image, error, fullPage? }` (`image` = SVG-Data-URL). Cache: `Map` mit
Schlüssel `hash(preamble + projectRoot) | latex`, Obergrenze 24 MiB (`MAX_CACHE_BYTES`), zuletzt benutzte bleiben.
`invalidatePreviews` leert ihn (App: bei Änderung von `customPreamble`/`docState.root`, 355-357).
Die Präambel liefert `setPreviewPreambleProvider` (App 359-365): die eigene Präambel oder `exported.preamble` eines Exports.
`TikzBlockView` nutzt diesen Weg nicht, sondern `api.renderTikz` und speichert die Vorschau im Attribut `preview`
(Schreiben mit Meta `RUNTIME_META` und `addToHistory: false`, damit kein „Bearbeitung“ entsteht; `previewCode` erkennt Veralten).

### 2.5 Kommentare

Es gibt **keine** Kommentar-Mark. Ein LaTeX-Kommentar (`% …`) ist ein `rawLatexBlock`, dessen Zeilen alle mit `%` beginnen
(`isCommentOnly`, `comments.ts`). `RawLatexBlockView` zeigt ihn dann als `LatexCommentBalloon` (Randsprechblase) statt als
Vorschau; reine Layout-Befehle als `LatexLayoutMarker`. `comments.ts` (rein, in `tests/comments.test.mjs` getestet) gewinnt den
lesbaren Text (`commentText`, ohne `%` und ohne Trennlinien wie `% =====`) und schreibt Änderungen zurück
(`replaceCommentText`; Trennlinien am Rand bleiben). Einfügen: `actions.insertComment` (App 2123) legt nach dem aktuellen
obersten Block einen `rawLatexBlock` mit `newComment(...)` an.

### 2.6 Suche, Format übertragen, Zeilenabgleich

- **Suche**: `SearchPanel.tsx` (Eingaben, Optionen Groß-/Kleinschreibung und ganzes Wort) ruft `editor.commands.setSearch`; Treffer/aktueller
  Treffer stehen im Plugin-Zustand (`searchKey`). In der Code-Ansicht öffnet `openSearch` nur einen Hinweis (Monaco hat Strg+F/H).
- **Format übertragen** (`formatPainter.ts`): Klasse `FormatPainter(editor)`; liest Marks und die Absatzattribute `textAlign`,
  `lineHeight`, `indent`, `border`, `paragraphShading`; wendet sie auf die nächste Markierung an (erst nach Mausloslassen bzw. fertiger
  Tastaturmarkierung); `sticky` bei Doppelklick. `onChange` meldet den Aktivzustand an das Menüband.
- **Zeilenabgleich** (`syncLines.ts`): `blockForLine` (letzter Block, der an oder vor der Zeile beginnt; Zeilen in der Präambel →
  erster Block) und `lineForBlock` (Blöcke ohne Code nehmen die Zeile des Vorgängers, sonst des Nachfolgers). Test: `tests/sync-lines.test.mjs`.

### 2.7 NodeViews (`nodeViews.tsx`)

React-Komponenten über `ReactNodeViewRenderer`. Gemeinsame Bausteine: `EditPanel` (Bearbeitungsfeld, hält Maus/Tasten/Zwischenablage
von ProseMirror fern), `isSoleSelection` (Bearbeitungsfelder nur bei genau diesem Block als NodeSelection, damit Entf den Block löscht),
`reselect` (Esc), `useAutoHeight` (Textarea wächst), `useEditOnClick` (Inline-Chips → `getRuntime().editNode`),
`useResolvedImage` (Bildauflösung über `api.resolveImage`, Cache `imageCache`). Formeln rendert `renderKatex` (KaTeX) mit den
eigenen Präambel-Makros; das Bearbeiten übernimmt `math/MathEditor.tsx` (MathLive oder LaTeX-Code, umschaltbar).
`DirectoryView` berechnet Verzeichnisse selbst aus dem Dokument (`useDocumentEntries`: Gliederung, Abbildungen, Tabellen,
Akronyme) – die Zähler müssen zur LaTeX-Nummerierung passen.

---

## 3. `src/latex/` – was im Frontend gerechnet wird

Grundsatz: **Anzeige, kein Export.** Der LaTeX-Code selbst entsteht ausschließlich in Rust (`core/export.rs`); die Dateien hier
machen Dinge sichtbar, ohne Tectonic aufzurufen, und sind „Näherungen“.

| Datei | Zweck | Verhältnis zu Rust |
|---|---|---|
| `miniRender.ts` (`latexToHtml`, `latexToPlain`, `renderMath`, `katexMacros`) | kleiner LaTeX→HTML-Renderer: Beschriftungen mit Formeln, `\quad`, `\enquote`, eigene Makros (`MacroDef`), Box-Titel; Mathematik über KaTeX (`throwOnError: false`, `trust: false`) | Makrodefinitionen kommen aus Rust (`api.preambleMacros`); der Renderer kennt nur eine Teilmenge von LaTeX, alles andere erscheint als Code/Chip |
| `siunitx.ts` (`formatQuantity`, `formatNumber`, `formatUnit`, `siunitxForKatex`, `COMMON_UNITS`, `isSiunitxNumber`) | Darstellung von `\SI`, `\qty`, `\si`, `\unit`, `\num`, `\ang`, Bereichen als Unicode und KaTeX; Einheiten-/Präfixtabellen | rein darstellend; Dezimalzeichen/Bereichswort aus `document-languages.json` |
| `settings.ts` (`DocumentSettings`, `defaultDocumentSettings`, `normalizeSettings`, `getPageDimensions`, `isSafeRelativePath`, `classHasChapters`) | Dokumenteinstellungen als gemeinsame Quelle für Vorschau (CSS), Export und Projektdatei | Rust validiert dieselben Einstellungen erneut (`core/settings.rs`); `normalizeSettings` fängt alte/manipulierte Stände vor dem Senden ab |
| `languages.ts` (`documentLanguage`, `DOCUMENT_LANGUAGES`) + `document-languages.json` | 24 Dokumentsprachen: babel, Anführungszeichen, Dezimalzeichen, siunitx-Locale, Bereichswort, Beschriftungen, BCP 47 | **dieselbe JSON-Datei** wird von `core/languages.rs` gelesen |
| `texErrors.ts` (`TEX_ERRORS`, `explain`, `fill`, `groupKey`, `groupMessages`, `canJump`) | K4: Alltagstexte und Aktion (`jump` · `packages` · `recompile`) je Fehlerart aus Rust (`kind`, `args`); die deutschen Texte sind i18n-Schlüssel; unbekannte Meldungen erscheinen im Original; gleiche Meldungen zusammengefasst | Arten und Argumente liefert `core/texlog.rs`; Test `tests/tex-errors.test.mjs` |
| `previewNotice.ts` (`PREVIEW_LIMIT_TEXTS`, `limitLines`) | K1: Texte zu den Vorschau-Grenzen (`footnotes`, `floats`, `raw-blocks`, `includes`, `long-tables`) | Zähler aus `core/analysis.rs` `preview_limits`; Test `tests/preview-notice.test.mjs` |
| `bibliographyStyle.ts` | `ieeeStyleForLanguage`, `withLanguageBibliography`: Sprachwechsel schaltet nur zwischen den IEEE-Varianten um | Test: `tests/bibliography.test.mjs` |

Aufgerufen werden `latex/*` von den NodeViews, `tableCaptions.ts`, `PageCanvas`, `DocumentSettingsDialog`, dem Menüband
(Dokumentklasse, Sprache, Zitierstil) und dem Folien-/Skizzen-Code (`renderMath`).
Weitere Helfer außerhalb von `latex/`: `src/math/` (Formel-Editor: `MathEditor.tsx`, `MathRibbon.tsx`, `mathCatalog.ts`,
`mathBridge.ts` – Verbindung zwischen Registerkarte *Formel* und dem aktiven Formelfeld) und `src/monaco/` (`setup.ts`
registriert Sprache `latex`, Monarch-Syntax, Vervollständigung; `completionData` bekommt Labels und Zitierschlüssel aus der
Analyse, App 414-415).

---

## 4. Komponenten (`src/components/`)

| Komponente | Zweck | Wichtigste Props / Befehle |
|---|---|---|
| `PreviewNotice.tsx` (+ `latex/previewNotice.ts`) | K1: Statuszeile „Seite X von ≈ N“, „≈ Vorschau“ bzw. „✓ entspricht PDF (Seitenzahl)“ mit Gründen (`limitLines` aus `analysis.previewLimits`, Schrift fehlt, mehrspaltig), Knopf „Exakt setzen (F5)“; Eingabe `editRevision` aus App | `limits`, `fontMissing`, `multiColumn`, `pdfPages`, `previewPages`, `onCompile` |
| `LatexMirrorPane.tsx` | F41: Reiter „LaTeX“ der Seitenleiste (`visutex-side-pane`), Monaco nur lesend, kein Fokusraub, Zeile der Schreibmarke markiert (Position über `cursorToCode`, 150 ms), „Im Code bearbeiten“ → `setMode("code")`; Export 500 ms nach der letzten Änderung, nur bei sichtbarem Spiegel; `lazy` | `value`, `theme`, `cursor`, `busy`, `onEditInCode` |
| `Ribbon.tsx` | Menüband: Tabs Start, Einfügen, Layout, Referenzen, Überprüfen, Ansicht, Add-ons; kontextuell Tabelle, Bild, Formel. Bausteine (`Button`, `Dropdown`, `RibbonTabs`, `RibbonGroups` …) in `RibbonParts.tsx`, gemeinsam mit `MathRibbon.tsx` und `SlideEditor.tsx`; schmale Fenster: `ribbonFit.ts` klappt Gruppen ein, Rest unter „Weitere“ | `editor`, `mode`, `actions: RibbonActions` (Typ in Zeile 95-150), `settings`, `view`/`onViewChange` (`ViewState`), `addons`, `availableFonts`, `formatPainterActive`; Aktivzustände über `useEditorState` |
| `HoverTip.tsx` (+ `commandHints.ts`) | Kurzbeschreibung beim Überfahren/Fokus: ein Element für alle `[data-tip="kennung"]`; Text aus `COMMAND_HINTS` oder `data-tip-text`, Kürzel aus `shortcuts.ts`; gesperrte Schaltflächen über ihre Lage (`AREAS`) | `shortcuts`, `language`, `codeView` |
| `Backstage.tsx` | Datei-Bereich: `BackstageView` = home, open, export, properties, addons, shortcuts, options, info; arbeitet für Dokument **und** Folien (`mode`, `slides`) | `prefs`/`onPrefsChange` (`AppPrefs`), `recent`, `recovery`, `onNew`, `onOpen`, `onSave(As)`, `onExportTex/Zip/Pdf`, `onRestore`, Systemprüfung/Einrichtung |
| `Dialogs.tsx` | eigenes Dialogsystem (6.4): `DialogProvider`, `useDialogs`, `Modal` | `dialogs.form(spec)`, `confirm`, `alert` |
| `DocumentSettingsDialog.tsx` | Dokumenteinstellungen, Abschnitte page, text, headerFooter, bibliography, metadata, preamble | `settings`, `customPreamble`, `availableFonts`, `initialSection`, `onApply(settings, preamble)`, `onChooseBibliography` |
| `PdfPreview.tsx` | PDF-Seiten als SVG (Rückfall PNG) nur bei Sichtbarkeit (`IntersectionObserver`, `rootMargin` 600 px), Meldungsliste, Doppelklick → SyncTeX | `status: CompileStatus`, `onCompile`, `onSavePdf`, `onMessageClick`, `onPageDoubleClick`, `onShowInPdf`, `reveal` |
| `CodeView.tsx` | Monaco-Editor (lokal, `lazy`); Marker aus `TexMessage[]`; Strg+Enter/F5 kompilieren, Strg+S speichern | `value`, `onChange`, `theme`, `messages`, `revealLine`, `onCompile`, `onSave`, `onCursorLine` |
| `PageCanvas.tsx` | weiße Seiten, Kopf-/Fußzeilen-Vorschau hinter dem Editor (`memo`) | `pages`, `pageHeight`, `gap`, Ränder, `settings` |
| `Ruler.tsx` | Lineal, Ränder per Ziehen (ganze mm, Alt = 0,1 mm), Übernahme beim Loslassen | `pageWidthMm`, `marginLeftMm/RightMm`, `bindingOffsetMm`, `zoom`, `onChange` |
| `SearchPanel.tsx` | Suchen/Ersetzen (visuell) | `editor`, `replace`, `onClose` |
| `CitationDialog.tsx` | Zitat: Reiter library, doi, zotero, bibtex | `projectRoot`, `bibFile`, `initial`, `initialTab`, `onEnsureBibFile`, `onDone` |
| `ChartDialog.tsx` | Diagramm aus Tabelle (Einfügen aus Excel, CSV), Vorschau; Code aus Rust (`chartToLatex`) | `initial: ChartInitial`, `decimalComma`, `allowOnline`, `onDone(ChartResult)` |
| `CompareDialog.tsx` | Vergleich zweier Fassungen (Daten aus `core::diff`) | `oldLabel`, `newLabel`, `diff`, `onRestore`, `onClose` |
| `HistoryPanel.tsx` | Versionsverlauf nach Tagen gruppiert | `versions`, `busy`, `location`, `onCompare`, `onRestore`, `onRename`, `onDelete`, `onSaveVersion`, `onCompareFile` |
| `ReviewPanel.tsx` | Abgabe-Check; Tabelle `FINDINGS` (Code → Bereich, Text); Klick springt zum Block | `findings`, `busy`, `onRefresh`, `onJump(block)` |
| `AddonManager.tsx` | Add-ons verwalten und selbst erstellen (deklarativ); bei Code-Add-ons Schalter *Code aktiv*, Status, Protokoll, Einstellungen, Entwicklermodus (`src/addons/AddonRuntimePanel.tsx`) | `onChanged` |
| `AddonInstallDialog.tsx` | Sicherheitsabfrage vor Installation (`api.addonsInspect`) | `path`, `onInstalled`, `onClose` |
| `AddonIcon.tsx` | Add-on-Symbol: Text oder SVG (einfarbig folgt Textfarbe) | `icon`, `icons`, `fallback` |
| `QuickAccess.tsx` | Schnellzugriff in der Titelleiste (`QuickAccessBar`, Panel in den Optionen) | `items`, `shortcuts`, `language`, `isDisabled`, `onRun`, `onChange` |
| `ShareDialog.tsx` | Teilen der **gespeicherten** Datei, `TitleContextMenu` | `target: ShareTarget`, `locale`, `onSave`, `onShared` |
| `SetupScreen.tsx` | Einrichtung/Deinstallation (`SetupScreen`), Update-Dialog (`UpdateDialog`) | `status`, `checkUpdates`, `info`, `onSkip` |
| `SystemCheckDialog.tsx` | Systemprüfung mit Lösungsangeboten | `check`, `busy`, `onRecheck`, `onChooseBundle`, `onChoosePackageDir`, `onEnableOnline` |
| `useCtrlWheel.ts` | Hook: Strg+Mausrad/Touchpad-Zoom in Schritten (Dokument, Skizze) | `ref`, `onStep(direction)` |

### Add-ons mit Code im Fenster – `src/addons/`

| Datei | Aufgabe |
|---|---|
| `hostBridge.ts` | Fenster-Seite der Host-API: sieben Primitive (`snapshot`, `applyBlocks`, `insertContent`, `editCode`, `replaceRanges`, `select`, `save`) und `projectInfo` (die Primitive `compile`, `compileMessages`, `uiNotify`, `uiDialog` hängt `useAddonHost.ts` über `extra` ein); Warteschlange je Fenster, Revision, `closeHistory` vor und nach jeder Änderung (ein Undo-Schritt), Meta `visutexAddon`, Hinweiszeile, Aufleuchten |
| `useAddonHost.ts` | Hook in `App.tsx`: empfängt `addon-request`/`addon-cancel`, meldet Bereitschaft, sendet Ereignisse (`documentChanged` entprellt 500 ms, `selectionChanged` 250 ms über `addonEvents.ts`) |
| `AddonDialog.tsx`, `addonUi.ts` | Dialoge der Add-ons (nur Text, Name und Symbol des Add-ons immer sichtbar), Format von `compile.messages` |
| `AddonStatusItems.tsx` | Einträge und Fortschrittszeilen der Add-ons in der Statuszeile |
| `addonCommands.ts`, `useAddonCommands.tsx` | Befehle (Manifest + dynamisch) in Reiter *Add-ons*, Befehlspalette, Tastenkürzel (`addon:<id>:<cmd>`); Fortschrittszeile, Abbrechen, „antwortet nicht“ |
| `AddonRuntimePanel.tsx`, `addonRuntimeView.ts` | Status, Neu starten, Protokoll, Einstellungsformular, Entwicklermodus in der Verwaltung |

Rust-Gegenstück: `src-tauri/src/addon_runtime/` (siehe [`TAURI_SCHICHT.md`](TAURI_SCHICHT.md) 2.9a), Schnittstelle:
[`../ADDONS-PROTOKOLL.md`](../ADDONS-PROTOKOLL.md).

Muster: Komponenten sind **zustandsarm**. Sie bekommen Daten und Rückrufe von `App`; Rust-Aufrufe machen sie nur, wenn die
Aufgabe in sich abgeschlossen ist (Add-ons, Zitate, Diagramm, Systemprüfung). Neue Dialoge sollten ebenso aus `App` geöffnet werden
(Zustand `xyz: {...} | null`, Bedingung im JSX, `onDone`-Callback), selten benutzte schwere per `lazy`.

---

## 5. Folien-Editor und Skizzen-Werkzeug

### 5.1 Folien (`src/slides/`)

- **Modell** (`model.ts`, ohne DOM, in `tests/slides.test.mjs` getestet; Spiegel von `core/slides.rs`): `SlideDeck`
  (`format: "visutex-slides"`, `version: 1`, `title`, `subtitle`, `author`, `date`, `language`, `aspect` 16:9 oder 4:3, `theme`,
  `grid`, `slides[]`), `Slide` (`background`, `notes`, `hidden`, `elements[]`), `SlideElement` (`kind`: text, shape, image,
  formula; Maße x/y/w/h in **mm**; `rotation`, `shape`, `fill`, `stroke`, `content` als Tiptap-JSON, `fontSize` in pt,
  `src`, `latex`, `role` title/subtitle/body). Folienfläche 160 × 90 mm bzw. 128 × 96 mm (`slideSize`). Geometrie-Helfer: `snapToGrid`,
  `snapMove` (mit Hilfslinien), `resizeBox`, `alignElements`, `distributeElements`, `reorderElements`, `cloneElements`, Layouts
  `LAYOUTS` (title, titleContent, twoContent, titleOnly, section, blank). `normalizeDeck` bereinigt geladene Dateien.
  `SlidesSession = { deck, path, dirty }`; `SlideFileActions` ist die Schnittstelle, über die der Datei-Bereich den Editor
  steuert (`actionsRef`).
- **Editor** (`SlideEditor.tsx`, Standardexport, per `lazy` geladen): Registerkarten start, insert, design, arrange, present.
  Zustand wird **nicht** im Editor gehalten, sondern über `session`/`onSessionChange` nach `App` zurückgemeldet (`commit`).
  Rückgängig: eigener Verlauf `history` (`past`/`future`, bis 200 Stände, unveränderliche Deck-Objekte). Textbearbeitung: **ein**
  gemeinsamer Tiptap-Editor (`textEditor`), der beim Doppelklick auf ein Element mit dessen `content` geladen wird; Erweiterungen aus
  `textExtensions.ts` (`slideTextExtensions`: dieselben Knoten-/Markennamen wie im Dokument, damit der Rust-Exporter den Text wie im Dokument
  übersetzt; ohne Überschriften, Codeblöcke, Zitat, Link). Textfelder wachsen mit dem Inhalt. Dateibefehle:
  `api.slidesSave/Load`, `slidesToLatex` (Beamer-Export), `slidesCompile` + `savePdf`, Bilder über `api.slidesReadImage`.
  Tasten: `runCommand` (1105) verarbeitet dieselben Befehls-IDs wie die App (`file.*`, `edit.undo/redo`, `slides.*`); Pfeiltasten
  verschieben die Auswahl.
- **Darstellung** (`SlideView.tsx`, `memo`): eine Komponente für Arbeitsfläche, Miniaturen und Vorführmodus (Maße in mm × `scale`,
  Schriftgrößen in pt × `PT`). Formeln über KaTeX.
- **Vorführmodus** (`Presenter` in `SlideEditor.tsx`, 308): Vollbild (`requestFullscreen`), Skalierung auf das Fenster, nur nicht
  versteckte Folien. Tasten: Pfeile, Bild auf/ab, Leertaste, Enter, n/p, Home/End, Esc; Klick = weiter, Rechtsklick = zurück.
  Keine Notizenansicht oder Referentenansicht (im Modell steht `notes`, im Vorführmodus wird es nicht angezeigt).
- Wiederherstellung und Sitzung liegen in `App` (211-230), nicht im Editor.

### 5.2 Skizzen-Werkzeug (`src/sketch/SketchPad.tsx`)

Verschiebbares Unterfenster (`position` im Zustand), Raster 64 × 40 Zellen (`CELL = 22` px, Zoom 0,5-2,5). Modell `Sketch = { version, elements }` mit
`SketchElement` (Arten: line, arrow, path, rect, circle, ellipse, arc, text, dot, terminal, ground, component, symbol; Anschlussverweise
`(Q1.G)` werden in `resolveRefs` aufgelöst). Werkzeuge: Auswahl, Linie, Pfeil, Pfad, Polygon, Kurve, Freihand, Rechteck, Kreis,
Ellipse, Bogen, Text, Punkt, Anschluss und `symbol:<id>` aus der Palette. Die Palette kommt aus `api.sketchCatalog()` (einmal
pro Sitzung zwischengespeichert in `catalogCache`; Symbole/Anschlüsse aus `resources/sketch-symbols.json`), Suche über de/en-Namen.
Der Code entsteht **in Rust**: Änderungen an `elements` lösen nach 150 ms `api.sketchToLatex({ version: 2, elements })` aus;
`renderPreview` ruft `api.renderTikz`. Einfügen: `onInsert(code, environment)` → App legt einen `tikzBlock` an bzw. ersetzt den
bearbeiteten (App 2655-2672); beim Bearbeiten liest `api.sketchFromCode(attrs.code)` das Modell aus der Kommentarzeile
`% VisuTeX-Skizze: …`. Verlauf (bis 80 Stände) und Zeiger-/Tastenzustand liegen in Refs (Handler laufen außerhalb von React);
Tasten wirken nur bei Fokus im Skizzenfenster (`onKey`, ab Zeile 795). Eine Zwischenablage für Elemente (`sketchClipboard`) ist
modulweit.

---

## 6. Tastenkürzel, i18n, Laufzeit-Zustand, localStorage

### 6.1 Tastenkürzel und Schnellzugriff (`src/shortcuts/`)

- `shortcuts.ts` (ohne DOM, getestet in `tests/shortcuts.test.mjs`): `SHORTCUT_COMMANDS` (ID, Bezeichnung, Kategorie, `scope`
  `global` | `editor`, `defaults`), `comboFromEvent` (Normalform `Ctrl+Alt+Shift+Taste`; „Ctrl“ = Strg bzw. ⌘; AltGr-Zeichen bleiben
  Texteingabe), `comboProblem` (reservierte/modifikatorlose Kombinationen), `resolveBindings(overrides)` → `Map<Kombination, ID>`,
  `conflictFor`, `assignShortcut`, `EDITOR_NATIVE_COMBOS` (Standardkürzel des Editors, die abgefangen werden, wenn sie umbelegt sind).
- Ausführung: in `App.tsx` ein `keydown`-Listener in der **Capture-Phase** (2446-2476); ignoriert, solange ein `[role="dialog"]`
  offen ist, und trennt Kontexte: `global` überall, `editor` nur im Hauptdokument/Menüband ohne `input, textarea, select,
  .monaco-editor, math-field`. `runShortcut(id)` (2373) ist ein großes `switch`: Datei/Ansicht immer, `slides.*` bewusst `false`
  (der Folien-Editor hat sein eigenes `runCommand`), Editorbefehle nur im Modus `visual`. Rückgabe `false` = nicht anwendbar,
  dann wird das Ereignis nicht verbraucht.
- Belegung: `AppPrefs.shortcuts` (nur Abweichungen), Oberfläche `ShortcutsPanel.tsx` im Datei-Bereich.
- `quickAccess.ts`: Liste von Befehls-IDs für die Titelleiste (`DEFAULT_QUICK_ACCESS` = Speichern, Rückgängig, Wiederholen; Höchstzahl
  16; `normalizeQuickAccess`, `toggleQuickAccess`, `moveQuickAccess`), gespeichert in `AppPrefs.quickAccess`; Symbole in `QuickAccess.tsx`
  (`commandIcon`).

### 6.2 i18n (`src/i18n/`)

- **Deutsch ist Quelle**: Der deutsche Text im Code ist der Schlüssel (`t("Speichern")`). `translate(language, text)`: `de` →
  Text selbst; sonst `dictionaries[lang][text]` → `en.json` → Text. `en.json` ist immer eingebunden, die übrigen Sprachen (`fr`, `es`,
  `it`, `pt`, `nl`, `pl`) lädt `loadLanguage` bei Bedarf per `import.meta.glob`. Kürzel werden auf macOS angepasst (Strg+ → ⌘,
  Umschalt+ → ⇧).
- In `App`: `t` = `useCallback` über `uiLanguage` (186-189); die Sprache wird erst umgeschaltet, wenn das Wörterbuch geladen ist
  (176-188). Außerhalb von `App` (NodeViews, Komponenten, Folien, Skizze): `useT()`, `useLanguage()`, `useLocale()` über `useRuntime`.
  Nicht-React-Code ruft `translate(getRuntime().language, …)` (so in `pagination.ts`).
- **`npm run i18n`** (`scripts/i18n-check.mjs`): sammelt Texte per Regex aus `t("…")`, `t(cond ? "A" : "B")`, `translate(…, "…")` und aus Tabellen
  in `TABLE_FILES` (Schlüssel `label:`, `category:` u. a. mit großem Anfangsbuchstaben: `shortcuts.ts`, `slides/model.ts`,
  `SlideEditor.tsx`, `SketchPad.tsx`, `Ribbon.tsx`, `schema.ts`, `ReviewPanel.tsx`) und berichtet je Sprache fehlende und ungenutzte Einträge.
  Es **ergänzt nichts** selbst. Vorlagen mit `${…}` werden nicht erfasst; zusammengesetzte Sätze (`` `${t("…")} ${x}` ``) müssen in
  Teilen übersetzt werden. `--json` listet fehlende Texte, `--strict` setzt Exit-Code 1. Übersetzer-Werkzeug: `scripts/i18n-keys.mjs export|import`.
  Neue UI-Sprache: Datei in `locales/` plus Eintrag in `UI_LANGUAGES` (`index.ts`).
- Dokumentsprache ist etwas anderes (Abschnitt 3, `document-languages.json`).

### 6.3 Laufzeit-Zustand (`src/state/runtime.ts`)

Kleiner Store mit `useSyncExternalStore`. `Runtime`: `projectRoot`, `language`, `allowOnline`, `settings`, `customPreamble`, `macros`,
`editNode`, `notify`, `chooseImage`. `setRuntime(patch)` ersetzt nur bei geänderten Werten (Referenzvergleich) und benachrichtigt
Abonnenten; `getRuntime()` für Nicht-React-Code (Plugins, `latexPreview`); `useRuntime(selector)` für Komponenten;
`renderContext()` baut den `RenderContext` für `latexToHtml`. Befüllt wird er ausschließlich aus `App.tsx` (332-334, 346, 1971).
Er existiert, weil NodeViews außerhalb des React-Baums der App gerendert werden (`ReactNodeViewRenderer`).
Weitere Modulzustände: `imageCache` (`nodeViews.tsx`), Vorschau-Cache (`latexPreview.ts`), `catalogCache`/`sketchClipboard`
(`SketchPad.tsx`), `completionData` (`monaco/completionData.ts`).

### 6.4 Eigenes Dialogsystem (`components/Dialogs.tsx`)

Vorgabe: keine `window.prompt/confirm/alert`. `DialogProvider` (244) hält **einen** offenen Dialog (`Pending`: form | confirm | alert) und
löst ein Promise auf. API (`useDialogs()`):
- `form({ title, description?, fields, submitLabel?, validate?, wide? }) → Promise<Record<string, FieldValue> | null>` (`null` = abgebrochen).
  Felder: `text` (`pattern`, `patternMessage`, `required`, `multiline`, `mono`, `list`), `number` (`min`, `max`, `step`, `unit`),
  `select`, `checkbox`, `info`.
- `confirm({ title, message, confirmLabel?, cancelLabel?, thirdLabel?, danger? }) → true | false | "third"`.
- `alert(title, message)`.
`Modal` (64) ist das wiederverwendete Grundgerüst für Dialoge mit eigenem Inhalt. Der globale Shortcut-Listener ist während
offener Dialoge ausgesetzt (`[role="dialog"]`); neue Dialoge müssen diese Rolle tragen.

### 6.5 localStorage-Schlüssel

| Schlüssel | Inhalt | Stelle |
|---|---|---|
| `visutex-prefs` | `AppPrefs` als JSON (Sprache, Theme, Akzent, Autospeichern, Online, Auto-Kompilieren, Pfade, Kürzel, Update-Optionen, Schnellzugriff, Verlaufsablage) | App 105, 445 |
| `visutex-recent` | bis 12 zuletzt geöffnete Dateien | 121, 602 |
| `visutex-recovery` | Wiederherstellungsstand des Dokuments (`Recovery`) | 132, 1437 |
| `visutex-slides-recovery` | Wiederherstellung der Präsentation | 214, 223 |
| `visutex-zoom`, `visutex-paged`, `visutex-show-pdf`, `visutex-show-outline`, `visutex-show-ruler`, `visutex-show-marks` | Ansicht | 200-205, 448-453 |
| `visutex-language`, `visutex-accent-color` | nur noch **gelesen** (alte Versionen, 106-110), werden nie geschrieben oder gelöscht | 105-110 |

Ausschließlich `App.tsx` greift auf `localStorage` zu (Suche in `src/`); Prefs, Recent und Recovery werden mit `try/catch` und Rückfall gelesen; die Ansichtswerte (`App.tsx:199-207`) und Schreibzugriffe (außer Wiederherstellung) ohne.

---

## 7. Tests und Checklisten

### 7.1 Tests (`tests/*.test.mjs`, `npm test`)

`node --test` führt die TypeScript-Quellen direkt aus (Typ-Entfernung in Node, Importe mit Endung `.ts`). Deshalb müssen getestete
Module **ohne JSX, Vite-Spezialitäten (`import.meta.glob`, `?worker`) und ohne Browser-DOM** auskommen (`schema.ts`, `search.ts`,
`comments.ts`, `layoutCommands.ts`, `syncLines.ts`, `shortcuts.ts`, `quickAccess.ts`, `slides/model.ts`, `math/mathCatalog.ts`,
`latex/bibliographyStyle.ts`).

| Test | Prüft |
|---|---|
| `schema.test.mjs` | Volltest-Dokument `tests/fixtures/full-document.json` ist im Schema gültig und enthält alle erwarteten Knotentypen; Quelltreue-Attribute und Stilangaben bleiben erhalten; JSON-Round-Trip verliert nichts; Suche über Markengrenzen; Formatierungszeichen |
| `selection-highlight.test.mjs` | vollständig markierte Blöcke ohne Text werden hervorgehoben (auch Strg+A im Volltest-Dokument) |
| `comments.test.mjs` | Kommentartext, Bearbeiten, Erkennung von Kommentarblöcken |
| `layout-commands.test.mjs` | Erkennung reiner Layout-Befehle |
| `sync-lines.test.mjs` | `blockForLine`, `lineForBlock` |
| `shortcuts.test.mjs`, `quick-access.test.mjs` | Normalisierung, Eindeutigkeit der Standardbelegung, Umbelegen; Schnellzugriff |
| `slides.test.mjs` | Layouts, Raster/Hilfslinien, Größenänderung, Ausrichten, Beispieldatei `fixtures/slides.json` |
| `math-catalog.test.mjs` | alle Symbole/Strukturen rendern in KaTeX, nur amsmath/amssymb, Katalogtexte übersetzt |
| `bibliography.test.mjs` | Stilwahl je Sprache |

**Nicht** abgedeckt (im Repo kein Test): `App.tsx`, alle NodeViews, `pagination.ts`, `latexPreview.ts`, `miniRender.ts`, `siunitx.ts`,
`latex/settings.ts`, Komponenten, `SketchPad`/`SlideEditor`. Ende-zu-Ende: `window.__visutex` (nur Entwicklung) und
`scripts/screenshots.mjs`. Die Rust-Seite hat die Round-Trip- und Kompiliertests (`docs/ENTWICKLUNG.md`).
Außerdem `npm run typecheck` (`tsc --noEmit`, nur `src/`).

### 7.2 Checkliste: neuen Knotentyp hinzufügen

1. **Schema** `src/editor/schema.ts`: `Node.create({ name, group, atom/content, addAttributes, parseHTML, renderHTML })`;
   Attribute über `dataAttribute` (sichtbar im DOM) oder `jsonAttribute` (nur JSON); in `baseExtensions` aufnehmen (und exportieren).
2. **Blockknoten mit Originalcode?** Namen in `sourceBlockTypes` ergänzen (Rust-Gegenstelle `Exporter::block` mitziehen).
3. **NodeView** in `nodeViews.tsx` (`ReactNodeViewRenderer`), in `extensions.ts` im `baseExtensions`-Aufruf als Override eintragen und importieren.
   Bearbeitungsfelder in `EditPanel` und `isSoleSelection` beachten; Vorschau-Attribute mit `RUNTIME_META` schreiben.
4. **Rust**: Export (`core/export.rs`), Import (`core/import.rs`), ggf. Analyse/Abgabe-Check; Round-Trip-Test.
5. **Fixture**: Beispiel in `tests/fixtures/full-document.json`; erwarteten Typ in `tests/schema.test.mjs` (Liste im ersten Test) ergänzen.
6. **Paginierung**: unteilbar (Standard) oder in `containerTypes`/`splittableTypes` (`pagination.ts`, 47-48) aufnehmen; Block ohne positiven `margin-top` im CSS.
7. **Einfügen**: Aktion in `RibbonActions` (Ribbon.tsx) und Implementierung in `actions` (App.tsx), Schaltfläche im Ribbon, ggf. Shortcut-ID.
8. **Bearbeiten per Dialog**: Variante in `EditRequest` (`state/runtime.ts`) und `useEditOnClick`-Typ ergänzen, Zweig in `editNode` (App.tsx 1892).
9. **Texte**: `t("…")`, danach Übersetzungen (6.2) und `npm run i18n`; Stil: `src/App.css`.
10. Dokumentation: `docs/BEDIENUNG.md`, `.claude/VISUTEX_IMPLEMENTATION.md`.

### 7.3 Checkliste: neuen Befehl (Menüband und Kürzel) hinzufügen

1. Funktion in `RibbonActions` (`Ribbon.tsx` 95) deklarieren, in `actions` (`App.tsx` 1974) umsetzen (nutzt `editor.chain().focus()…`, `dialogs.form`, `notify`).
2. Schaltfläche in der passenden Gruppe/Registerkarte der `Ribbon`-Komponente (`Button`, `Dropdown`, `MenuItem` aus `RibbonParts.tsx`) mit `label`, `icon` und `tip="kennung"`; Satz dazu in `commandHints.ts` (gleiche Kennung wie in `shortcuts.ts`, dann erscheint das Kürzel), Übersetzungen mit `npm run i18n` prüfen (`tests/ribbon.test.mjs` fordert beides). Aktivzustand über `useEditorState` ergänzen.
3. **Kürzel/Schnellzugriff**: Eintrag in `SHORTCUT_COMMANDS` (`shortcuts.ts`, ID `bereich.name`, `scope`), Zweig in `runShortcut` (App.tsx 2373; für den Folien-Editor zusätzlich `runCommand`);
   Symbol in `QuickAccess.tsx` (`commandIcon`); ggf. in `QUICK_ACCESS_SUGGESTIONS`. `tests/shortcuts.test.mjs` und `tests/quick-access.test.mjs` fordern gültige, eindeutige Einträge.
4. Nur-Visuell-Befehle benötigen `scope: "editor"` (in der Code-Ansicht deaktiviert; `isDisabled` in `QuickAccessBar`).
5. Neuer Rust-Befehl: Funktion in `src-tauri/src/lib.rs` (`async`/`spawn_blocking`), in `generate_handler!` eintragen, typisierter Wrapper in `api.ts`,
   Minimalantwort in `devMock.ts` nur falls der Browser-Modus ihn braucht.

### 7.4 Checkliste: neuen Dialog hinzufügen

1. Reicht ein Formular? → `dialogs.form({...})` / `confirm` / `alert` (6.4), keine eigene Komponente.
2. Sonst Komponente in `src/components/` mit `Modal` (`role="dialog"`, damit der globale Shortcut-Listener ruht); `lazy()` bei seltener, großer Nutzung (Muster `ChartDialog`).
3. Zustand in `Workspace` (`useState<{...} | null>`), Auslöser in `actions`/`editNode`, Einbindung im JSX unter `editor-pane` oder am Ende, Ergebnis über `onDone`-Callback.
4. Texte mit `t()`/`useT()`; Fehler über `notify(errorText(error), "error")` oder `dialogs.alert`.
5. Tastaturbedienung: Enter/Esc, Fokus beim Öffnen (`autoFocus`), kein Weiterreichen von Tasten an ProseMirror (Muster `EditPanel`).

---

## 8. Bekannte Schwächen (nur aus dem Code abgelesen)

**Struktur und Wartbarkeit**
- `App.tsx:174-2989`: eine Komponente mit rund 45 `useState`, 30 `useRef`, 31 `useEffect` und rund 55 `RibbonActions`. Jede Zustandsänderung
  rendert Menüband, Dialoge und alle Props neu; `actions` (`App.tsx:1974`) und `runShortcut` (`App.tsx:2373`) entstehen bei jedem Render neu
  (`Ribbon` ist nicht `memo`). Mit `PageCanvas` und `SlideView` (`memo`) gibt es nur Teilentlastung.
- `App.tsx:1085, 1103, 1131, 1148, 1184, 1198, 1259, 1279, 1296, 1967, 2525` (dazu 11 weitere Stellen in `components/`, `nodeViews.tsx:324`,
  `MathEditor.tsx:85`, `SlideEditor.tsx:971, 1002`): `eslint-disable react-hooks/exhaustive-deps`, obwohl ESLint weder in `package.json`
  noch als Konfiguration vorhanden ist – die Kommentare dokumentieren bewusst unvollständige Abhängigkeiten (Ref-Spiegel-Muster), werden aber
  von keinem Werkzeug geprüft.
- `App.tsx:1109` `versionStore()` ist eine Funktion, die `stateRef` liest, kein `useCallback` – im Gegensatz zu den übrigen Funktionen.
- Doppelte Befehlsverteilung: `runShortcut` (`App.tsx:2373-2443`) und `runCommand` (`SlideEditor.tsx:1105-1121`) sind zwei parallele `switch`-Tabellen über
  dieselben Befehls-IDs; neue globale Befehle müssen an beiden Orten bedacht werden.
- `App.tsx:139-140`: zwei Doc-Kommentare hintereinander zu `stripPreviews`; `src/i18n/index.ts:4` nennt den Pfad `src/locales/<code>.json`, die Dateien liegen in
  `src/i18n/locales/`; `src/editor/schema.ts:319` nennt die TikZ-Vorschau „PNG“, `App.tsx:140` und `ARCHITEKTUR.md` sprechen von SVG.
- `App.tsx:875` speichert `editor.getJSON()` **ohne** `stripPreviews`, die Wiederherstellung (`App.tsx:1430`) und alle Rust-Aufrufe mit. Ob die Vorschauen
  absichtlich in `projekt.json` landen, ist aus dem Code nicht ersichtlich.
- `src/devMock.ts` (90 Zeilen) bildet nur einen kleinen Teil der rund 75 Befehle nach; neue Befehle laufen im Browser-Modus ohne Eintrag ins Leere (`call` → `mockInvoke`).

**Leistung**
- Die Analyse (`App.tsx:404-426`, alle 500 ms nach Änderung), der Auto-Compile (`1356-1368`) und die Wiederherstellung (`1413-1456`) serialisieren jeweils das ganze Dokument
  (`editor.getJSON()`) und senden es bzw. schreiben es nach `localStorage`; bei Dokumenten mit eingebetteten Bildern (`DocumentImage.configure({ allowBase64: true })`, `schema.ts:625`)
  wächst das. Die Schreibfehler der Wiederherstellung werden still verworfen (`App.tsx:1438-1440`, `224-227`): bei großen Dokumenten fehlt die Sicherung ohne Hinweis.
- `pagination.ts`: bei jedem Strukturwechsel Messung des gesamten Dokuments (`computeBreaks`, `getBoundingClientRect` je Einheit, `pagination.ts:145-169`); nur Textänderungen
  in gleich hohen Blöcken werden übersprungen (`canSkip`, 445).

**Genauigkeit der Anzeige**
- `pagination.ts` berücksichtigt weder Fußnotenplatz noch Gleitobjekt-Platzierung (`htbp`, kein Eintrag zu `footnote`/`float` in der Datei) und ist einspaltig
  (`App.tsx:378`: `settings.columns === 1`); die Seitenzahl im Editor kann vom PDF abweichen.
- `latex/miniRender.ts` rendert nur eine Teilmenge; unbekannte Makros bleiben Code (Absicht, aber keine Warnung dafür).
- (erledigt durch K2, siehe 1.4 Punkt 4) Der Wechsel Visuell ↔ Code übernimmt jetzt die Schreibmarke.

**Bedienung und Tastatur**
- Menüband-Tabs (`Ribbon.tsx:1217-1230`) haben `role="tab"`, aber keine Pfeiltasten-Navigation und kein `aria-controls`; Gruppen im Überlaufmenü sind nur per Maus/Tab erreichbar.
- Lineal-Griffe (`Ruler.tsx:96-115`) tragen `role="slider"` und `aria-valuenow`, haben aber weder `tabIndex` noch Tastenbehandlung – Ränder lassen sich nur mit der Maus ziehen.
- Folien-Editor: Miniaturen haben `tabIndex={0}` (`SlideEditor.tsx:1680, 1705`), die Elemente auf der Folie nicht; Auswahl und Bearbeiten laufen über Zeigerereignisse
  (`SlideEditor.tsx:1060-1091`), nach der Auswahl wirken Pfeiltasten/Entf. Skizzenwerkzeug: Zeichnen nur per Zeiger (`SketchPad.tsx`), Tasten erst nach Auswahl (`795-830`).
- `PageCanvas` ist `aria-hidden` (`PageCanvas.tsx:36`); der Dokumenteditor trägt ein `aria-label` (`App.tsx:371`).
- Vorführmodus zeigt keine Notizen (`slides/SlideEditor.tsx:308-372`), obwohl `Slide.notes` existiert.

**Hart kodierte Texte**
- `App.tsx:161-162` (`LATEX_TABLE_TEMPLATE`): „Größe“, „Wert“, „Einheit“, „Spannung“, „Strom“, „Beschriftung“, `tab:beispiel` werden unübersetzt als LaTeX in das Dokument geschrieben, unabhängig von
  Dokument- und Oberflächensprache; ebenso `TIKZ_TEMPLATES` (nur Mathematik, unkritisch).
- `App.tsx:306`: Anfangswerte `lang: "de-DE"` und `aria-label: "Dokument"` (Letzteres wird sofort durch `t("Dokument")` ersetzt, 371); `CitationDialog.tsx:188` und `Backstage.tsx:462` zeigen Eigennamen ohne `t()` (beabsichtigt).
- `src/i18n/index.ts` Übersetzungstabellen sind regex-basiert (`scripts/i18n-check.mjs`): Texte außerhalb von `t(...)`, `translate(…)` und der `TABLE_FILES`-Tabellen werden weder erkannt noch gemeldet.

**Tests**
- Keine Tests für Paginierung, Block-Vorschau, NodeViews, `miniRender`, `siunitx` und `App`-Abläufe (7.1). Die Schlüsselinvariante „Quelltreue überlebt JSON-Round-Trip“ ist nur im Schema-Test, die
  Gegenseite (`sourceKey` in Rust) nur in den Rust-Tests abgedeckt.
