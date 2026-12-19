# Rust-Kern (`src-tauri/src/core/`)

Vertiefung zu [ARCHITEKTUR.md](../ARCHITEKTUR.md): Wie der LaTeX-Kern intern aufgebaut ist. Gedacht als Grundlage,
um neue Funktionen im Detail zu planen. Alle Zeilenangaben (`datei:zeile`) beziehen sich auf den Stand beim Schreiben
dieser Datei und verschieben sich bei Änderungen; die Funktionsnamen sind die stabile Referenz.

Der Kern ist **reine Logik ohne Tauri** (`core/mod.rs`). Die Tauri-Befehle in `src-tauri/src/lib.rs` sind dünne
Hüllen (`blocking(...)` = `spawn_blocking`, `lib.rs:68`); Fehler im Kern erscheinen dort als „Interner Fehler“, wenn
ein Thread panikt.

## 1. Überblick und Abhängigkeiten

```
                 settings ──► preamble ◄── languages (document-languages.json)
                    │            ▲
 Tiptap-JSON ──► export ─────────┘          markers ◄── includes
      ▲            │  ▲                        ▲  ▲
      │            ▼  └── escape, chart        │  │
      │         LaTeX-Text ──► import ─────────┘  │
      └──────────── (JSON) ◄──┘                   │
 analysis · review · project · bibtex · macros · diff · synctex · identifiers · addon · support
 cursor (nutzt export-Blockcodes) · texlog (TeX-Log → Fehlerarten)
 slides (nutzt Exporter) · sketch (+ sketch_catalog) · chart
```

- `import.rs` benutzt `export.rs` selbst (`Exporter` für Titelseite/Vorspann, `split_document`, `CITE_COMMANDS`,
  `QUANTITY_COMMANDS`, `assign_source_keys`). Export und Import sind deshalb eng gekoppelt: **jede Ausgabeform des
  Exporters muss vom Importer wiedererkannt werden** (Round-Trip).
- `slides.rs` erzeugt Beamer-Code und nutzt dafür denselben `Exporter` für Text in Textfeldern.
- `settings.rs` und `languages.rs` sind die gemeinsame Datenbasis (Rust und Oberfläche; die Sprachtabelle ist
  `src/latex/document-languages.json`, per `include_str!` eingebettet, `languages.rs:10`).

Aufrufstellen in `lib.rs` (Auswahl): `export_document` (`lib.rs:289`) → `export_core`; `import_latex` (`lib.rs:312`);
`code_to_document` (`lib.rs:336`, Code-Ansicht → visuell); `load_project` (`lib.rs:1203`, `.tex` mit
`includes::expand` + `import_core`, `lib.rs:1224ff`); `export_tex` (`lib.rs:1413`, schreibt Datei und Teildateien über
`includes::split`); `analyze_document` (`lib.rs:786`); `review_document` (`lib.rs:793`); `compile_*` (`lib.rs:921`
parst SyncTeX und Layoutfunde).

## 2. Datenmodell: das Dokument-JSON

Das Dokument ist ProseMirror/Tiptap-JSON: `{"type":"doc","content":[…Blöcke…]}`. Knoten haben `type`, optional
`attrs`, `content` (Kinder) und – Textknoten – `text` und `marks` (`[{type, attrs}]`). Das Schema der Oberfläche steht in
`src/editor/schema.ts`; der Rust-Kern liest das JSON **ohne festes Schema** über Hilfsfunktionen
(`export.rs:75-124`): `node_type`, `children`, `attr`, `attr_str`, `attr_f64`, `attr_bool`, `text_content`.
`attr_str` wandelt Zahl und Bool in Text um, fehlende Attribute ergeben `""`; unbekannte Knotentypen werden nicht
abgelehnt (siehe Abschnitt 8).

Referenzdokument mit allen Knotentypen: `tests/fixtures/full-document.json` (47 Blöcke auf oberster Ebene).

### 2.1 Knotentypen (Block)

Die Spalte „Attribute“ nennt die vom Kern gelesenen Attribute; Export = Funktion in `export.rs`, Import = Funktion in
`import.rs`. `sourceLatex`/`sourceKey`/`sourceTight` kommen bei allen Typen in `sourceBlockTypes`
(`src/editor/schema.ts:52`) hinzu und werden in Abschnitt 5 erklärt.

| Knotentyp | Wichtige Attribute | LaTeX | Export | Import |
|---|---|---|---|---|
| `paragraph` | `textAlign`, `lineHeight`, `indent`, `border`, `paragraphShading` | Text; mit Attributen `{\centering … \par}`, `\parbox` mit `\fbox`/`\colorbox` | `paragraph` 1319 | `Importer::paragraph` 1797, `formatted_paragraph` 1830 |
| `heading` | `level` 1-6, `numbered`, `label`, `inToc`, `tocTitle` | `\section`…`\subparagraph` (bzw. `\chapter` ab Berichtsklasse), `*`, `\label`, `\addcontentsline` | `heading` 1377, `heading_command` 670 | `block_command` 1962 (`SECTIONING` 78) |
| `bulletList`, `orderedList`, `listItem` | `start`, `listOptions` (enumitem), `listEnvironment` (`description`), `itemLabel` | `itemize`/`enumerate`/`description`, `\item[…]`, `\setcounter` | `list` 1409 | `list` 2375, `split_items` 3917 |
| `blockquote` | – | `quote` | `generate_block` 2656 | `environment` 2183 |
| `codeBlock` | `language`, `environment`, `listingOptions`; Text als Kind | `verbatim`, `lstlisting`, `minted`, `Verbatim` | `code_block` 1728 | `listing` 2275, `verbatim` 2224 |
| `horizontalRule` | – | `\noindent\rule{\linewidth}{0.4pt}` | `generate_block` 2662 | `parse_blocks` 1627, `paragraph` 1806 (auch `\hrule`) |
| `image` | `src` (Laufzeit), `latexPath`, `alt`, `title`, `caption`, `shortCaption`, `label`, `widthPercent`, `placement`, `graphicsOptions`, `wrapper`, `centered`, `captionAbove`, `captionLatex` | `\includegraphics` in `center` oder `figure` | `image` 1542, `graphic` 1604, `float_environment` 1497 | `figure` 2518, `image_node` 2480 |
| `subfigures` | `items[]` (je Bild wie `image` plus `boxPercent`, `position`), `caption`, `label`, `placement` | `figure` mit `subfigure` (subcaption) | `subfigures` 1556 | `subfigures` 2552, `subfigure_item` 2596 |
| `table`, `tableRow`, `tableHeader`, `tableCell` | `tableStyle` (`grid`/`booktabs`/`plain`), `columnSpec`, `rowRules`, `tableEnvironment`, `tableWidth`, `breakAcrossPages`, `fontSize`, `arrayStretch`, `caption`, `label`, `wrapper`; Zellen: `colspan`, `rowspan`, `colwidth`, `align` | `tabular`/`tabularx`/`tabular*`, `longtable`, `\multicolumn`, `\multirow`, in `table`/`center` | `table` 1806, `long_table` 2173 | `table` 2747, `long_table` 2664, `table_float` 2648, `centered_table` 2360 |
| `mathBlock` | `latex`, `numbered`, `label`, `environment` (`equation`/`align`/`gather`/`multline`/`eqnarray`) | `\[…\]`, `equation`, `align*` … | `math` 1687 | `environment` 2144/2162, `parse_blocks` 1595 (`\[`, `$$`) |
| `tikzBlock` | `code`, `environment` (`tikzpicture`/`circuitikz`), `options`, `caption`, `label` | `tikzpicture`/`circuitikz` (mit `center`/`figure`) | `tikz` 1653 | `environment` 2204 |
| `rawLatexBlock` | `rawLatex` | unverändert | `generate_block` 2668 | `raw_block` 1440 |
| `directoryBlock` | `kind` (`contents`/`figures`/`tables`/`acronyms`/`bibliography`), `inToc`, `tocTitle`, `tocLevel`, `command`, `options` | `\tableofcontents`, `\listoffigures`, `\listoftables`, Abkürzungsliste, `\bibliography…`/`\printbibliography` – **in Markern** | `directory` 2352 | Marker `directory` (`replace_marker_regions` 1286) und `block_command` 2039-2101 |
| `frontmatterBlock` | `kind` (`abstract`, `confidentiality` …), `title`, `inToc`; Kinder = Inhalt | Überschrift + Inhalt in Markern | `frontmatter` 2478 | Marker `frontmatter` (1253) |
| `titlePage` | `title`, `subtitle`, `thesisType`, `degree`, `institution`, `author`, `supervisor`, `logoPath` … (nur Text) | `titlepage` in Markern | `title_page` 2565, `title_page_latex` 2498 | Marker `titlepage` (1235) |
| `pageBreak` | `breakType` (`page`/`section`), `columns`, `orientation` | `\clearpage`; Abschnitt: `multicols`/`landscape` in Markern | `generate_block` 2672, `section_break` 2603 | `block_command` 2073; Marker `sectionbreak` (1328) |
| `verticalSpace` | `command`, `size` | `\vspace{…}`, `\medskip`, … | `vertical_space_latex` 535 | `standalone_spacing` 872 |
| `maketitle`, `appendixMarker` | – | `\maketitle`, `\appendix` | `generate_block` 2680/2684 | `block_command` 2084/2085 |
| `environmentBlock` | `name`, `args`; Kinder = Inhalt | beliebige Umgebung mit Textinhalt (`tcolorbox`, `abstract`, `minipage`, `proof` …) | `environment_block` 2412 | `container` 2239 (Liste `CONTAINER_ENVIRONMENTS` 926 + Präambel-Umgebungen) |
| `includeBlock` | `file`, `command` (`input`/`include`/`subfile`), `preamble`, `postamble`; Kinder = Inhalt | Inhalt der Teildatei **in Markern** | `include_block` 2436 | Marker `include` (1389) |

Unbekannter Blocktyp: `generate_block` gibt den Inhalt der Kinder aus (`export.rs:2687`).

### 2.2 Inline-Knoten und Marks

| Knoten/Mark | Attribute | LaTeX | Export | Import (`parse_inline` 2993) |
|---|---|---|---|---|
| `text` | `text` | maskiert über `escape_latex` (`escape.rs:156`) | `inline_node` 1175 | Standardzweig, Zusammenfassen mit `merge_text_nodes` 543 |
| `hardBreak` | – | `\\` (Absatz), `\newline` (Zelle), Leerzeichen (Überschrift) | 1189 | `\\`, `\newline`, `\linebreak` |
| `inlineMath` | `latex` | `$…$` | 1209 | `$…$`, `\(…\)`, `\ensuremath` |
| `citation` | `keys`, `command`, `prenote`, `postnote`, `label` (nur Anzeige) | `\cite`, `\citep`, `\parencite[..][..]{…}` | 1218 | `CITE_COMMANDS`-Zweig (~3405) |
| `footnote` | `text` (nur Klartext) | `\footnote{…}` (`\protect` in Überschriften) | 1248 | Zweig `footnote` |
| `acronym` | `key`, `short`, `long`, `command` | `\ac{key}` usw. (Paket `acronym`) | 1252 | Zweig `ac…`; Definitionen aus `collect_acronyms` 1069 |
| `crossReference` | `label`, `kind` (`ref`/`pageref`/`eqref`/`autoref`) | `\ref{…}` | 1267 | Zweig `ref…` |
| `quantity` | `command`, `value`, `value2`, `unit`, `options` | siunitx `\SI`, `\qty`, `\num`, `\ang`, Bereiche | 1281, `quantity_latex` 314 | `QUANTITY_COMMANDS`-Zweig (~3388) |
| `rawLatexInline` | `latex` | unverändert | 1280 | Rückfall für alles Unbekannte (~3496) |
| Mark `bold`/`italic`/`underline`/`strike`/`superscript`/`subscript`/`code` | – | `\textbf`, `\textit`, `\uline`, `\sout`, `\textsuperscript`, `\textsubscript`, `\texttt` | `pseudo_marks` 953 | Zweig `simple` (~3290) mit `Marks` 480 |
| Mark `textStyle` | `color`, `backgroundColor`, `fontSize`, `fontFamily` | `\textcolor[HTML]`, `\colorbox[HTML]`, `{\fontsize…\selectfont}`, `\visutexfont` | `pseudo_marks` | `declaration_group` 3529 und Zweige `textcolor`/`visutexfont` |
| Mark `highlight`, `link` | `color`, `href` | `\colorbox`, `\href` (nur http/https/mailto) | `pseudo_marks` | Zweige `href`/`url` |

## 3. Export: JSON → LaTeX

Einstieg: `export_document` (`export.rs:2838`), Rückgabe `ExportResult` (`export.rs:26`: `latex`, `preamble`,
`generated_preamble`, `body`, `assets`, `warnings`, `missing_packages`, `block_lines`).

1. **Vorbereitung** (2839-2851): ist `custom_preamble` gesetzt (fremdes Dokument), bestimmt `class_has_chapters`
   (679) die Gliederungsebenen, sonst `settings.has_chapters()` (`settings.rs:360`). `Exporter::new` (731) startet den
   Zustand; `biblatex` wird aus `preamble::loaded_packages` abgeleitet, vordefinierte Abkürzungen aus
   `defined_acronym_keys` (197).
2. **`Exporter::body`** (2695): zuerst der **Vorlauf** `scan` (846) über alle Blöcke. Er sammelt `Usage` (welche
   Pakete gebraucht werden: Zitate, Abkürzungen, TikZ, Spalten, Schriften …) und die Abkürzungstabelle
   (`acronyms`). Danach Abkürzungsdefinitionen (`\acrodef` in Marker `acronym-definitions`), wenn keine Liste vorhanden
   ist, dann pro Block der Reihe nach `block` (2641). Beim ersten „Inhaltsblock“ wird bei `settings.columns > 1`
   `\begin{multicols}` (Marker `layout-start`) geöffnet (2739-2751); leere Absätze am Dokumentende erzeugen keinen
   Code (2729-2735). Am Ende ggf. automatisches Literaturverzeichnis (Marker `auto-bibliography`, 2768) und
   Layout-Abschluss (`layout-end`, 2781). Jeder erzeugte Blockcode wird für `block_lines` in `block_codes`
   gemerkt (2756).
3. **`block`** (2641) ruft `generate_block` (2652, die große `match`-Verteilung nach Knotentyp) und ersetzt die
   Ausgabe durch den Originalcode, wenn `preserved_source` (211) zutrifft (Abschnitt 5).
4. **Inline** (`inline_internal` 1133): Marks sind „Pseudo-Marks“ (`pseudo_marks` 953) mit Sortierreihenfolge; zwischen
   benachbarten Textknoten wird der **gemeinsame Präfix** der offenen Marks beibehalten statt `\textbf{a}\textbf{b}`
   zu erzeugen (1139-1150). `inline_node` (1162) behandelt Sonderfälle (z. B. `{}`/`\ ` hinter einem Befehlswort,
   1177-1186, sowie `[`/`*` nach `\\`, 1197).
5. **Präambel** (`preamble::generate`, `preamble.rs:267`): Dokumentklasse (`scrreprt` oder `article`), Schrift
   (`engine_font_lines` 330, engine-neutral mit `iftex`), Sprache (`languages::babel_line`), danach `generate_rest`
   (369) mit `geometry`, Standardpaketen und nur den Paketen, die `Usage` verlangt, Kopf-/Fußzeile, Metadaten,
   Add-on-Zeilen, Literaturstil.
6. **Eigene Präambel** (fremde Dokumente): `preamble::missing_packages` (721) vergleicht `required_packages` (668) mit
   `loaded_packages` (633). Nur `tikz`, `circuitikz`, `pgfplots` werden automatisch mit den Zeilen aus der erzeugten
   Präambel nachgeladen (`package_lines` 2805, Zeilen 2860-2870); alle anderen fehlenden Pakete erscheinen nur als
   Warnung/`missing_packages` (Quelltreue vor Vollständigkeit).
7. **Zusammenbau** (2874): `{Präambel}\begin{document}\n\n{body}\n\n\end{document}\n`. Danach
   `block_line_ranges` (40): jeder Blockcode wird der Reihe nach im fertigen Text gesucht, daraus entstehen die
   Zeilenbereiche `blockLines` für die SyncTeX-Zuordnung.

`Usage` hat zwei Quellen: strukturierte Knoten (`scan` und die Methoden selbst setzen Flags) und **Roh-Text**
(`note_raw_usage` 752 sucht in `rawLatex`, `latex` und übernommenem Originalcode nach Stichwörtern wie
`\begin{tikzpicture}`, `\toprule`, `\SI{`).

Hilfsfunktionen mit Wiederverwendung: `escape_latex`/`escape_url` (`escape.rs`), `is_balanced` (554),
`split_options`/`option_value`/`set_option` (478-534), `embedded_asset`/`parse_data_url` (610/621; Bilder als
`data:`-URL werden zu Dateien `Abbildungen/eingebettet-<Hash>.<Endung>` in `assets`), `content_hash` (601, SHA-256).

## 4. Import: LaTeX → JSON

Einstieg: `import_latex` (`import.rs:4168`), Rückgabe `ImportResult` (22): `doc`, `preamble`, `postamble`,
`has_chapters`, `settings_patch`, `warnings`, `raw_block_count`.

1. **Zerlegen** (`export::split_document` 2901): Präambel, Körper, Rest nach `\end{document}`. `find_begin_document`
   (2915) überspringt auskommentierte `\begin{document}`. Fehlt die Struktur, wird der gesamte Text als Fragment
   (ohne Präambel) importiert.
2. **Voreinstellungen aus dem Dokument** (4176-4203): `has_chapters` (Klasse), `german_shorthands` (babel-Optionen,
   Sprachtabelle `languages::from_babel`/`german_shorthands`), `collect_acronyms` (1069),
   `collect_environments` (975; `\newtcolorbox`, `\newenvironment`, `\newtheorem` … → eigene Umgebungen mit
   Argumentzahl), `read_preamble_metadata` (1120; `\addbibresource`, `\title`, `\author`, `\DocumentMetadata`).
3. **`parse_blocks`** (1481): Kernschleife über den Körper.
   - Zuerst `replace_marker_regions` (1220, Abschnitt 5.5): Markerbereiche werden durch Platzhalter aus den
     Privatzeichen U+E000/U+E001 (`import.rs:133`) ersetzt, deren Knoten in `self.placeholders` liegen.
   - Pro Schleifendurchlauf: Zustand `pending` merkt Blockanfang, Knotenanzahl davor und „Abstand < 2 Zeilenumbrüche“
     (`tight`, 1501-1504); beim nächsten Durchlauf hängt `attach_source` (1453) den Originalcode an.
   - Reihenfolge der Erkennung: eigenständiger Abstand (`standalone_spacing` 872) → `\noindent`+Tabelle → Platzhalter
     → Kommentarzeilen (werden zu `rawLatexBlock`, alte `%VISUTEX_…`-Marker verworfen, 1546-1592) → `\[…\]` und
     `$$…$$` (1595-1624) → horizontale Linie → **Umgebung** (`read_environment` 241 → `environment` 2142) →
     **Blockbefehl** (`BLOCK_COMMANDS` 88 → `block_command` 1962) → Formatgruppe (`formatted_paragraph` 1830) →
     **Absatz** (`paragraph_end` 1721 → `paragraph` 1797).
   - Jede Stelle, die ein Handler nicht deuten kann (`None`), wird `raw_block` (1440, zählt in `raw_blocks`):
     unbekannte Umgebungen, ungewöhnliche Tabellen, nicht geschlossene Umgebungen (1665-1669).
4. **Inline** (`parse_inline` 2993, über 500 Zeilen): zeichenweise; Leerraum wird zu einem Leerzeichen zusammengefasst,
   `~` → geschütztes Leerzeichen, `%`-Kommentare → `rawLatexInline`, Akzente (`accent_mark`/`compose`),
   Textsymbole (`escape::text_symbol`), deutsche Kurzschreibweisen (`"a`, wenn `german_shorthands`), Formatbefehle
   (rekursiv mit akkumuliertem `Marks`), Zitate, Verweise, siunitx, `\href`/`\url`. **Alles Unbekannte wird als
   Name plus unmittelbar folgende `[..]`/`{..}`-Argumente zu `rawLatexInline`** (3496-3526) – der Text bleibt
   erhalten, wird aber im Editor als Roh-LaTeX-Chip angezeigt.
5. **Absatz-/Blockgrenzen**: `paragraph_end` beendet einen Absatz an Leerzeile, `$$`, `\[`, einer Umgebung aus
   `BLOCK_ENVIRONMENTS` (34) oder einem Blockbefehl auf Klammertiefe 0 und überspringt `\verb` und Kommentare.
6. **Einstellungen**: `importer.patch` (Literatur, Metadaten, Spaltenanzahl aus Markern) wird mit
   `infer_settings_from_preamble` (3987: Klasse/Schriftgröße/Papier aus `\documentclass`, `geometry`-Ränder, `babel`,
   Grundschrift aus `mathpazo`, `times` …) per `entry().or_insert` ergänzt (4227-4233) – **ausdrückliche Werte aus
   Markern/Literatur haben Vorrang**.
7. **Fingerabdrücke**: `assign_source_keys` (`export.rs:230`) mit den eingearbeiteten Einstellungen
   (`settings.with_patch`, 4235), siehe Abschnitt 5.

Scanner-Bausteine (alle UTF-8-sicher über `char_at`/Byteindizes): `read_group` (148; berücksichtigt `\`-Maskierung,
Kommentare, bei `[` verschachtelte `{}`), `read_environment` (241; verschachtelte gleichnamige Umgebungen, auskommentierte
`\begin`/`\end`, Sonderfall wörtlicher Umgebungen wie `verbatim`/`lstlisting`/`minted`), `read_arguments` (295; Spezifikation
`o` = optional, `m` = Pflicht), `read_command_name` (188), `skip_spaces` (207).

Weitere Importer-Teile: `float_parts` (658) zerlegt `figure`/`table` (Platzierung, `\centering`, `\caption`, `\label`);
`caption_attrs` (2312) legt Klartext oder (bei Formeln/Einheiten) LaTeX-Beschriftung mit `captionLatex` ab;
`parse_column_spec` (3712) und `split_table_rows_with_rules` (3789) liefern Spaltenausrichtung und Linien (`rowRules`).

`latex_to_plain_text` (4250) nutzt denselben Importer, um BibTeX-Felder in Klartext zu wandeln (`bibtex.rs`).

## 5. Quelltreue

Ziel: Code → visuell → Code ändert **unveränderte Blöcke nicht**.

### 5.1 Die drei Attribute

| Attribut | Gesetzt von | Bedeutung |
|---|---|---|
| `sourceLatex` | `Importer::attach_source` (`import.rs:1453`) | exakter Originaltext des Blocks (rechts getrimmt) |
| `sourceKey` | `assign_source_keys` (`export.rs:230`) | SHA-256 (`source_key` 192 → `content_hash` 601) der Ausgabe, die der Exporter **jetzt** für den Block erzeugen würde |
| `sourceTight` | `attach_source` (1464) | Block folgt im Original ohne Leerzeile auf den vorigen |

`attach_source` setzt `sourceLatex` nur, wenn **genau ein** Knoten entstand, dieser kein `rawLatexBlock` ist (der trägt
seinen Code ohnehin) und der Ausschnitt keine Platzhalterzeichen enthält (1467-1476) – Blöcke mit eingebetteten
Markerbereichen behalten also keinen Originalcode.

### 5.2 Wann wird das Original zurückgeschrieben?

`Exporter::block` (2641): `generated = generate_block(node)`; `preserved_source` (211) gibt das Original zurück, wenn
`sourceLatex` nicht leer ist **und** `sourceKey == source_key(generated)`. Beim Bearbeiten im Editor ändert sich die
erzeugte Ausgabe, der Schlüssel passt nicht mehr, und der Block wird **neu erzeugt**. Das Original wird dabei auch
nicht „zusammengeführt“: Es gilt alles oder nichts je Block. Auch bei Treffer wird `note_raw_usage(source)` aufgerufen,
damit Pakete für den Originalcode erkannt werden.

### 5.3 `assign_source_keys` im Detail (`export.rs:230`)

- Läuft **nach** dem Import mit den dann gültigen Einstellungen (`import.rs:4235`) und einem frischen `Exporter`, der
  vorab alle Blöcke `scan`t (damit z. B. `usage.citations` und die Abkürzungen für `directory`-Ausgabe stimmen).
- Die rekursive `visit` arbeitet **Kinder zuerst**: Kinderblöcke (z. B. in `environmentBlock`) haben ihren Schlüssel schon,
  wenn die Ausgabe des Elternblocks erzeugt wird, und fließen mit ihrem Original ein.
- Entspricht die erzeugte Ausgabe ohnehin dem Original (`trim_end`), werden `sourceLatex` und `sourceKey` **entfernt**
  (251-253) – nur abweichend formatierte Blöcke tragen Originalcode.

### 5.4 Abstände zwischen Blöcken

`blocks` (1298) und `body` (2757-2763) trennen Blöcke mit einer Leerzeile; `joins_tight` (221) verwendet nur einen
Zeilenumbruch, wenn `sourceTight` gesetzt ist **und** nicht beide Blöcke Absätze sind. Mehrere Leerzeilen im Original werden
deshalb zu einer. Der Testlauf `foreign_documents` vergleicht darum mit zusammengefasstem Leerraum (`foreign_documents.rs`,
„collapse“).

### 5.5 Marker (`markers.rs`)

Für Strukturen ohne eindeutige LaTeX-Form schreibt der Export gewöhnliche Kommentare:

```
%% VisuTeX-begin: <art> {json}
…LaTeX…
%% VisuTeX-end: <art>
```

- `markers::wrap` (18) erzeugt, `find_regions` (97) findet Bereiche der obersten Ebene (gleichartige verschachtelte werden
  gezählt; unvollständige Bereiche ignoriert), `same_latex` (141) vergleicht whitespace-normalisiert.
- Arten: `titlepage`, `frontmatter`, `directory`, `sectionbreak`, `layout-start`, `layout-end`, `acronym-definitions`,
  `auto-bibliography`, `include`.
- Der Importer (`replace_marker_regions` 1220) **berechnet den Inhalt erneut** und übernimmt den Marker nur, wenn der
  Code zwischen den Markern noch dem entspricht, was der Exporter erzeugen würde (`same_latex`). Wurde der Code
  verändert, erscheint eine Warnung und der Inhalt wird als gewöhnliches LaTeX importiert (z. B. 1248, 1283, 1356).
  Ausnahmen: `include` übernimmt den Inhalt immer, `acronym-definitions` und `auto-bibliography` werden verworfen/neu gelesen.
- Marker sind von Kommentarzeilen im Fließtext unterscheidbar: `parse_blocks` verwirft verwaiste Marker (1571-1576).

### 5.6 Includes (`includes.rs`)

`\input`/`\include`/`\subfile` als **eigene Zeile** im Körper (`include_line` 51; ohne `\`, `#`, `{` im Argument) werden
beim Öffnen einer `.tex`-Datei (`expand` 141, rekursiv bis `MAX_DEPTH` 8, Zyklenwarnung) durch einen `include`-Marker
mit dem Dateiinhalt ersetzt. `\subfile`-Teildateien tragen `preamble`/`postamble` in den Marker-Daten, nur der Körper
ist bearbeitbar. Beim Speichern (`split` 155) werden Marker wieder zu `\input{…}`, der Inhalt geht zurück in die
Teildatei (`lib.rs:1455`, nur bei geänderten Bytes). Andere Marker bleiben als Kommentare in der Hauptdatei stehen.

### 5.7 Zusammenfassung

| Situation | Ergebnis |
|---|---|
| Block unverändert, Schlüssel passt | exakt das Original |
| Block bearbeitet | neu erzeugter Code, Original verworfen |
| Roh-Block (`rawLatexBlock`) | Text zeichengenau (`rawLatex`) |
| Marker-Region unverändert | strukturierter Knoten, Marker beim Export neu geschrieben |
| Marker-Region im Code verändert | Warnung, Inhalt als normale Blöcke/Rohcode |
| Präambel fremdes Dokument | `custom_preamble` unverändert, ggf. ergänzt um tikz/circuitikz/pgfplots (Abschnitt 3, Punkt 6) |

## 6. Weitere Module

Aufrufer sind jeweils die Befehle in `src-tauri/src/lib.rs` bzw. genannte Dateien.

### `settings.rs` – Dokumenteinstellungen
- Zweck: `DocumentSettings` (Papier, Ränder, Spalten, Klasse, Schrift, Sprache, Kopf-/Fußzeile, Metadaten,
  `Bibliography`), tolerantes Einlesen **mit Validierung** (`from_value` 232 über `number`/`pick`/`color`/`text`).
- Wichtig: `with_patch` (365) = Serialisieren + `merge_json` (198) + erneut `from_value` – so landen Importwerte
  immer validiert in den Einstellungen. `is_safe_relative_path` (216) ist die zentrale Pfadprüfung (kein `..`, kein
  Laufwerk, keine LaTeX-Sonderzeichen) und wird von Export, Includes, Add-ons, Container und Verlauf genutzt.
- Aufrufer: Export, Import, Präambel, Projektformat, Folien (`Default` + Sprache).

### `preamble.rs` – Präambel
- Typen/Funktionen: `Usage` (13), `generate` (267), `engine_font_lines` (330), `generate_rest` (369),
  `loaded_packages` (633), `required_packages` (668), `missing_packages` (721), `strip_comments` (615),
  `bibliography_style`/`style_for_bst` (93/120), `header_footer_latex` (172, `{seite}`/`{kapitel}`-Platzhalter).
- Besonderheiten: engine-neutral über `iftex` (pdfLaTeX: T1/utf8/lmodern; sonst `fontspec`); Schrift wird nur gesetzt, wenn
  vorhanden (`FONT_CHECK_MACRO` 54 merkt das Ergebnis je Schrift). `strip_comments` kennt `\%`, aber keine
  `verbatim`-Umgebungen. Wird von Import (`infer_settings…`), `fonts.rs`, `files.rs`, `templates.rs` mitbenutzt.

### `languages.rs` – Sprachen
- `all()` (55, `OnceLock`), `get` (67, unbekannte ID → `ngerman`), `from_babel` (80, inkl. Aliase), `babel_line` (93),
  `siunitx_setup` (105). Enthält Beschriftungen (`LanguageLabels`) für Verzeichnistitel/Titelseite.
- Fallstrick: `serde_json::from_str(...).expect` (58) und `expect("Standardsprache vorhanden")` (76) – abgesichert nur
  durch den Test `table_is_complete_and_unique`; die JSON-Datei darf nie ungültig werden.

### `escape.rs` – Maskierung
- `escape_latex` (156): Sonderzeichen, `"` → `\textquotedbl{}` (wegen babel-Kurzbefehlen), mathematische Unicode-Zeichen →
  `\ensuremath{…}` (Tabelle `UNICODE_SYMBOLS` 11, Rückweg `unicode_for_math_command` 145; `∆`/`Δ` teilen sich `\Delta`,
  Rückweg gewinnt das griechische). `is_valid_key` (202) validiert Label/Zitierschlüssel, `escape_url`/`unescape_url`
  (236/259) für `\href`.

### `chart.rs` – Diagramme
- `Chart` (29), `parse_table` (95, CSV/Tabellen aus Zwischenablage), `to_latex` (187) → `pgfplots` (Kreis: reines TikZ,
  `pie` 398), `from_code` (460: Modell aus erster Kommentarzeile `% VisuTeX-Diagramm: {…}`), `uses_pgfplots` (467).
- Aufrufer: `lib.rs:391-404` und `Exporter` (`usage.pgfplots`). Ergebnis ist der **Inhalt** eines `tikzBlock`.

### `sketch.rs` und `sketch_catalog.rs` – Skizzen
- `Sketch`/`SketchElement` (85/147, Raster 0,5 cm `UNIT_CM`, y nach unten), `to_latex` (375, ca. 280 Zeilen) →
  `SketchCode { code, environment }` (`circuitikz` sobald ein Bauteil/Anschluss/Erde vorkommt), `from_code` (669).
- `sketch_catalog.rs`: `ENTRIES` (132, statische Liste aller Bauteile/Formen, ~1150 Zeilen), `CATEGORIES`, `entry`
  (1428), `build_catalog` (1483) kombiniert sie mit `resources/sketch-symbols.json` (Symbolbilder, Anschlüsse; erzeugt vom
  Dev-Werkzeug `build-sketch-symbols`). **Nur Einträge mit erzeugtem Symbol erscheinen in der App.**
- Aufrufer: `sketch_to_latex`/`sketch_from_code`/`sketch_catalog` (`lib.rs:635-775`, Katalog in `OnceLock`).

### `slides.rs` – Folien
- `SlideDeck`/`Slide`/`SlideElement` (23/103/114, alles in mm), `parse_deck` (195, tolerant), `sanitize` (208, begrenzt
  Werte), `deck_to_latex` (543) → `SlidesLatex`. Positionierung über `textpos` + TikZ; Text in Textfeldern =
  Tiptap-JSON, erzeugt mit `Exporter::blocks` (451); SVG-Bilder werden über `svg2pdf` zu PDF (`svg_to_pdf` 508).
- Besonderheit: eigene Beamer-Präambel (Formelschriften Latin Modern, ab `slides.rs:599`), `slide_packages` (688) filtert Pakete, die Beamer
  selbst lädt. Der `Exporter` bekommt **keinen** `scan`-Vorlauf (nur `blocks`).

### `analysis.rs` – Analyse
- `analyze` (75) → `Analysis` (Labels mit Art, Gliederung, Zitierschlüssel, Abkürzungen, Wort-/Zeichenzahl, doppelte Labels);
  `walk` (103), `plain_text` (199). Für Querverweis-Dialog, Navigation, Statusleiste (`analyze_document`).
- **`preview_limits`** (K1): `Vec<PreviewLimit { kind, count }>` mit den Gründen, warum die Seitenansicht vom PDF abweichen
  kann: `footnotes`, `floats`, `raw-blocks`, `includes`, `long-tables` (feste Reihenfolge `PREVIEW_LIMIT_KINDS`, Zähler
  über `bump_limit` beim Durchlauf in `walk`). Die Texte stehen im Frontend (`src/latex/previewNotice.ts`); Schrift und
  Mehrspaltigkeit kommen aus den Einstellungen bzw. der Schriftprüfung der Oberfläche, nicht aus Rust. Tests
  `counts_preview_limits`, `empty_document_has_no_preview_limits`.

### `cursor.rs` – Cursor-Sync visuell ↔ Code (K2)
- Reines Modul, keine Änderung an Dokument oder Code. Typen `CursorHint { before, after, fraction }` (bis 40 Zeichen vor/nach
  der Schreibmarke + Lage im Block), `CodeCursor { line, column, quality: exact|approx|block }`,
  `BlockCursor { block, hint, inside }`.
- `block_for_line` (letzter Block, der an/vor der Zeile beginnt, wie `syncLines.ts`); `locate_block_lines` /
  `locate_for_document` ordnen die Blockcodes des Exporters (`export_with_block_codes`) dem **tatsächlich angezeigten**
  Code zu (`[0, 0]` = nicht gefunden); `project` bildet LaTeX auf Klartext mit Rückverweis auf die Code-Stelle ab;
  `to_code` (Block + Hinweis → Zeile/Spalte) und `to_block` (Zeile/Spalte → Block + Hinweis). Rückfallkette: Text-
  hinweis → Bruchteil im Block → Blockanfang; der Wechsel scheitert nie an der Suche. Aufrufer: `cursor_to_code`,
  `cursor_to_block` (`lib.rs`), `export_document` mit `exact_code` (liefert `blockLines` für Fremdcode, `blockLinesLocated`).
  Das Gegenstück in TypeScript (`src/editor/cursorSync.ts`) rechnet nur Positionen, nicht LaTeX.

### `texlog.rs` – TeX-Protokoll (K4)
- `parse_log` (aus `compile.rs` hierher verschoben, dort bleibt nur der Aufruf) → `Vec<TexMessage>`; Felder wie bisher
  `line`, `message`, `severity` (alte Aufrufer, Abgabe-Check, Monaco-Marker unverändert) und neu optional `column`, `file`,
  `kind`, `args`, `context`. Tabellengetriebene Regeln ordnen jede Meldung einer stabilen Art zu
  (z. B. `undefined-command`, `missing-dollar`, `file-not-found`); unbekannte Meldungen haben kein `kind`.
- Dateistapel des Logs (`(./datei.tex` … `)`) → `file = None` bedeutet Hauptdokument (Sprung möglich); bei unklarem
  Klammerstand bleibt die Zuordnung „unsicher“ (`reliable`). `locate_columns` ermittelt die Spalte gegen den an die Engine
  gegebenen Text und korrigiert den Vorspann in Zeile 1; `group` fasst gleiche Art + Argumente zusammen.
  Obergrenze `MAX_MESSAGES` = 500, panikfrei bei leeren/kaputten/riesigen Logs (Tests).

### `review.rs` – Abgabe-Check
- `review` (244) → `Vec<Finding>` (`severity`, `code`, `detail`, `block`); Codes u. a. `reference-unknown`, `label-duplicate`,
  `label-unused`, `citation-unknown`, `citation-no-bibliography`, `figure-no-caption`, `table-no-caption`, `image-missing`,
  `placeholder`, `comment`, `heading-skip`, `section-empty`, `compile-errors`, `overfull`, `not-compiled`. Die Oberfläche übersetzt die Codes.
- `layout_issues` (84) liest `Overfull \hbox/\vbox` aus dem TeX-Protokoll (Schwelle 1 pt), `block_for_line` (123) ordnet Zeilen über
  `block_lines` Blöcken zu. Eingabe `ReviewInput` bekommt Dateizugriff als Funktion (`file_exists`) – der Kern liest selbst keine Dateien.

### `synctex.rs` – PDF ↔ Zeile
- `parse` (77) liest die Textform von `.synctex`; `SyncTex::line_at` (157: PDF-Punkt → Zeile, nächstgelegener Eintrag, senkrechter
  Abstand ×3) und `pdf_for_line` (199: Zeile → Seite/Position). Nur das Hauptdokument (kleinster Tag) wird zugeordnet.
- Einheiten: TeX-sp → PDF-bp über `SP_TO_BP` (17). Aufrufer: Kompilierbefehl (`lib.rs:923`), `pdf.rs`.

### `diff.rs` – Vergleich
- `compare` (252): Zeilen-Diff nach Myers (`myers` 87, `MAX_EDITS` 3000 → sonst „vollständig ersetzt“), danach Wort-Diff geänderter
  Zeilenpaare (`word_diff` 216), Hunks mit `CONTEXT = 3` Zeilen. Aufrufer: `compare_texts` (`lib.rs:629`), `history.rs`.

### `identifiers.rs`, `bibtex.rs` – Literatur
- `identifiers`: `parse_identifier` (47: DOI/ISBN, ISBN-Prüfziffer `isbn_valid` 16), `bibtex_from_openlibrary` (127), `citation_key` (203),
  `rekey_and_format` (231); reine Textlogik, die Netzabfragen stehen in `references.rs`.
- `bibtex`: `parse` (74, tolerant, `BibEntry.raw` = Originaltext), `merge` (178, hängt nur neue Schlüssel an). Nutzt den
  Importer (`latex_to_plain_text`) für Titel/Autor. Aufrufer: `references.rs`, `zotero.rs`, Zitatauswahl, `review.rs`.

### `macros.rs` – Präambel-Makros
- `collect` (49) liest `\newcommand`, `\def`, `\DeclareMathOperator`, `\NewDocumentCommand` aus der Präambel als `MacroDef`
  (nur zur **Anzeige**, KaTeX), Makros mit Rumpf > 2000 Zeichen werden verworfen (54). Aufrufer: `preamble_macros` (`lib.rs:781`).

### `project.rs` – Projektformat v2
- `Project` (27), `parse_project` (69, akzeptiert v2 oder altes Tiptap-JSON, lehnt neuere Versionen ab), `serialize_project` (134),
  `strip_runtime_attributes` (143: entfernt `missingResource(s)`, `logoSrc`, `src` verknüpfter Bilder – `sourceLatex`/`sourceKey` bleiben
  erhalten), `referenced_files` (179), `migrate_document` (233, idempotent; `Migrator` wandelt alte Knoten, bettet alte Bilder aus).
- Aufrufer: `load_project`, `save_project`, `templates.rs`, `addons.rs`.

### `addon.rs` – Add-on-Manifest
- `AddonManifest` (57), `parse_manifest` (167), `validate` (173: ID-Format, sichere relative Pfade, erlaubte Endungen `TEX_EXTENSIONS`,
  höchstens 100 Präambelzeilen ohne `\write18`/`\openout`/`\documentclass`), `check_svg_icon` (88: Größe ≤ 64 KB, keine Skripte/externen
  Verweise). Deklarative Add-ons haben **keinen ausführbaren Code**; Add-ons mit Code ergänzen `run`, `apiVersion`,
  `minAppVersion`, `requires`, `commands`, `events`, `settings` (`validate_code_part`, `KNOWN_FIELDS` – unbekannte Felder
  außer `$…`/`_…` werden abgelehnt –, `RunSpec::resolve` mit Plattformauswahl `os-arch` → `os` → `default`, `substitute` für
  `${addonDir}` u. a., `API_VERSION`, `normalize_command`, `check_setting_value`). Fehler statt stilles Ignorieren.
  Aufrufer: `addons.rs`, `lib.rs:1718ff`, `addon_runtime/`.

### `addon_protocol.rs` und `addon_api.rs` – Protokoll und Dokument-API der Code-Add-ons
- **`addon_protocol.rs`** (rein, panikfrei): `LineFramer` (NDJSON: BOM, CRLF, leere Zeilen, Müllzeilen, 32-MB-Grenze), `parse_message`,
  `Message`/`Id`/`RpcError`, **`ErrorCode`** (22 Codes, für v1 eingefroren), Parametertypen aller Methoden und die
  Methodentabelle **`METHODS`** (Name, Richtung, Art, Fenster?, ändert?, Parameterprüfer, `doc`, `example`) mit `validate_incoming`.
  `docs/ADDONS-PROTOKOLL.md` ist die lesbare Fassung dieser Tabelle (Gleichlauf: jede Methode, jedes Ereignis, jeder Fehlercode).
- **`addon_api.rs`** (rein): `blocks_view` (Blockliste Format 1), `latex_to_blocks` (Fragment-Import über
  `import::import_fragment`; lehnt Dokumentgerüst und Abschnittsumbruch-Markierungen mit `ImportFailed` ab), `locate_latex_edit`/`find_unique`
  (`document.editLatex`), `find_in_code`/`find_in_blocks`/`replacement_texts` (Suchen/Ersetzen, Regex über Crate `regex`),
  `inherit_leading_gap` (Quelltreue beim Ersetzen), `project_path` (Pfadprüfung für `project.*`). Round-Trip-Tests: `core_roundtrip`, `foreign_documents`.

### `support.rs` – eigene TeX-Dateien
- `files_for` (15) erkennt am `\bibliographystyle{…}`, welche mitgelieferten Dateien (`visutex-ieee-de.bst`, per `include_str!`) nötig sind;
  `write_files` (37) schreibt sie (im Projektordner nie überschreiben). Aufrufer: `compile.rs:239`, `lib.rs:599`, `lib.rs:1433`.

## 7. Tests

### 7.1 Rust (`src-tauri/tests/`, zusätzlich `#[cfg(test)]` in den Modulen)
| Test | Prüft |
|---|---|
| `core_roundtrip::full_document_round_trips_through_latex` | `full-document.json` → LaTeX → JSON ist (nach `normalize`) identisch; keine Exportwarnungen; nur die erwartete Importwarnung; zweiter Export identisch; Literaturdatei im Patch; deutscher IEEE-Stil schreibt `.bst` |
| `core_roundtrip::long_table_breaks_across_pages_and_round_trips` | `longtable` (`breakAcrossPages`) Export/Import |
| `core_roundtrip::subfigures_import_from_foreign_code_and_export_stably` | Unterabbildungen aus fremdem Code (`tests/fixtures/subfigures.tex`) |
| `core_roundtrip::pdfa_setting_writes_document_metadata_and_imports_back` | `\DocumentMetadata` vor `\documentclass`, Rückweg in `metadata.pdfStandard`, ungültige Werte verworfen |
| `core_roundtrip::foreign_thesis_template_imports_without_losing_content` | optionale lokale Fremdvorlage; wird übersprungen, wenn nicht vorhanden |
| `foreign_documents::fremddokumente_round_trip` | Alle `.tex`-Hauptdokumente in `tests/fixtures/fremd/` (und, falls lokal vorhanden, weitere private Ordner): Import → Export → Import stabil, Export = Original bis auf Leerraum; Bericht `target/visutex-fremd/bericht.md` (Roh-LaTeX-Stellen) |
| `foreign_documents::fremddokumente_kompilieren` (`#[ignore]`) | Original und Export kompilieren mit der eingebauten Engine |
| `cursor_sync` (4 Tests, `src-tauri/tests/cursor_sync.rs`) | Cursor-Sync über Volltest-Dokument und Fremddokumente: Hin-/Rückweg landen im selben Absatz, Export ohne `exact_code` bytegleich |
| `texlog`-Unit-Tests (`core/texlog.rs`) | Regeltabelle je Art, Dateistapel, Klammern in Texten, Spalten (auch abgeschnittener Kontext), Gruppierung, kaputte/riesige Logs |
| `compile_pipeline::error_fixtures_are_classified` (`#[ignore]`) | die 12 Fixtures in `tests/fixtures/fehler/` kompilieren und werden der erwarteten Art zugeordnet |
| `compile_pipeline::second_compile_uses_one_tex_pass_with_same_pdf` (`#[ignore]`) | zweiter Lauf = ein TeX-Lauf, PDF pixelgleich, Projektordner unverändert (R3-1) |
| `compile_pipeline::*` (alle `#[ignore]`) | Echtes Kompilieren mit dem TeX-Bundle: Volltest, Vorlagen, TikZ-/Block-Vorschau (SVG), Fehlerzeilen, Folien, alle Dokumentsprachen, PDF/A, IEEE-de, Add-on-Vorlage, SyncTeX, Diagramme, SVG-Größe |

Fixtures (`tests/fixtures/`): `full-document.json` (alle Knotentypen), `slides.json`, `literatur.bib`, `pdfa.tex`,
`subfigures.tex`, `fremd/*.tex` (synthetisch, versioniert; `fremd/mehrteilig/` für Includes).

Die Modul-Unit-Tests (z. B. `export.rs:2936ff`, `includes.rs` `expands_and_splits_included_files`, `markers.rs`,
`synctex.rs`, `diff.rs`) prüfen Einzelheiten ohne Dateien außerhalb von Temp-Ordnern.

Node-Tests (`npm test`, `tests/*.test.mjs`): `schema.test.mjs` prüft, dass das Editor-Schema (`src/editor/schema.ts`) das
Volltest-Dokument akzeptiert und `sourceLatex`/`sourceKey`/`sourceTight` sowie Tabellen-/Listenattribute erhält.

### 7.2 Checkliste: neuen Knotentyp hinzufügen
1. **Schema** (`src/editor/schema.ts`): Knoten und Attribute definieren; ist es ein Block, den der Import mit Originalcode
   versehen soll, den Namen in `sourceBlockTypes` (52) aufnehmen. Ansichtsteile (`extensions.ts`, `nodeViews.tsx`) ergänzen.
2. **Export** (`export.rs`): Zweig in `generate_block` (2652) bzw. `inline_node` (1162) und eine eigene Methode; `Usage`-Flags in
   der Methode **und** in `scan` (846) setzen; Paket ggf. in `preamble::Usage`, `required_packages` (668) und `generate_rest`
   (369) ergänzen; Marker verwenden (`markers::wrap`), wenn die LaTeX-Form nicht eindeutig zurückführbar ist.
3. **Import** (`import.rs`): Erkennung in `environment` (2142), `block_command` (1962) bzw. `parse_inline` (2993); Umgebungsnamen in
   `BLOCK_ENVIRONMENTS` (34), Befehle in `BLOCK_COMMANDS` (88) eintragen, wenn sie Absätze beenden müssen; bei Containerumgebungen
   `CONTAINER_ENVIRONMENTS` (926). Marker: Zweig in `replace_marker_regions` (1220) mit `same_latex`-Prüfung.
4. **Round-Trip:** Normalisierung für Standardattribute in `core_roundtrip.rs` (`normalize`, 20) anpassen, wenn Standardwerte beim Import
   weggelassen werden.
5. **Fixture:** Knoten in `tests/fixtures/full-document.json` aufnehmen (und in `schema.test.mjs` in die erwartete Liste, falls sie
   einen Typ prüft); bei fremden Formen zusätzlich ein synthetisches `.tex` unter `tests/fixtures/fremd/`.
6. **Weitere Verbraucher:** `analysis::walk` (103, Labels/Gliederung), `review::review` (244), `project::referenced_files` (179, wenn Dateien
   referenziert werden), `project::strip_runtime_attributes` (143, wenn Laufzeitattribute existieren), `slides` (erbt vom Exporter).
7. **Texte:** Fehlermeldungen/UI auf Deutsch, Übersetzungen in `src/i18n/locales/*.json`, dann `npm run i18n`.
8. **Prüfen:** `cargo fmt --check`, `cargo test --lib`, `cargo test --test core_roundtrip`, `cargo test --test foreign_documents`, `npm test`,
   bei Layout-Änderungen `cargo test --test compile_pipeline -- --ignored`.

## 8. Bekannte Schwächen

Nur Beobachtungen aus dem Code; **nicht** durch Tests belegt, sofern nicht anders vermerkt.

**Sehr lange Funktionen** (erschweren Änderungen und Tests)
- `Importer::parse_inline` – `import.rs:2993-3526` (~530 Zeilen, eine Kette aus `if name == …`-Zweigen).
- `Exporter::table` – `export.rs:1806-~2171` (~360 Zeilen), `Importer::table` – `import.rs:2747-2976` (~230).
- `sketch::to_latex` – `sketch.rs:375-657` (~280); `preamble::generate_rest` – `preamble.rs:369-~612` (~240);
  `Importer::parse_blocks` – `import.rs:1481-1718`; `replace_marker_regions` – `import.rs:1220-1436`;
  `infer_settings_from_preamble` – `import.rs:3987-4166`; `review::review` – `review.rs:244-~555`.
- `import.rs` hat 4296, `export.rs` 3086 Zeilen in je einer Datei.

**Mögliche Panics durch Slicing/Indexierung**
- `macros.rs:38`: `rest[1..]` – bei leerem Rest (Präambel endet direkt nach `\newcommand`/`\def`) oder wenn das erste Zeichen
  mehrbytig ist (z. B. `\def ä`) panikt der Thread. Wegen `blocking` (`lib.rs:68`) kommt nur „Interner Fehler“ zurück, aber
  die Makroanzeige fällt aus.
- `import.rs:4041`: `segment[start + 1..end]` – würde panicken, wenn `]` vor dem ersten `[` stünde; außerdem findet `before.rfind("\\usepackage")`
  nur das letzte `\usepackage` vor `{geometry}`, `\RequirePackage[...]{geometry}` ergibt dann einen falschen Optionstext (kein Panic).
- `synctex.rs:112`: `result.pages.resize(number, …)` – die Seitenzahl kommt ungeprüft aus der Datei (sehr große Zahl → großer Speicher).
- Allgemein: zahlreiche Indizes `source[a..b]` hängen davon ab, dass `skip_spaces`/`read_group` nur ASCII überspringen; die
  Scanner sind dafür geschrieben (`char_at`, `source.get`), aber jede neue Slicing-Stelle muss das einhalten.
- `expect` in Nicht-Testcode gibt es nur in `languages.rs:58` und `:76`.

**Stille Rückfälle (`_ =>`) ohne Warnung** (insgesamt 11 `_ => {}` in `export.rs`, 8 in `import.rs`)
- `export.rs:2687` (`generate_block`): unbekannter Blocktyp → nur Kinder, ohne Kinder **verschwindet** der Block lautlos.
- `export.rs:1285` (`inline_node`): unbekannter Inline-Knoten wie oben; `export.rs:1118`: unbekannte Marks werden ignoriert;
  `export.rs:2406`: unbekannte `directoryBlock`-Art → leer.
- Ungültige Werte werden stillschweigend ersetzt: Mathematik-Umgebung → `equation` (`export.rs:1704-1709`), Zitierbefehl → `cite` (1228),
  Abkürzungsbefehl → `ac` (1258), Verweisart → `ref` (1273); ungültige Labels in Überschriften/Gleitumgebungen/Gleichungen werden weggelassen
  (1387, 1528, 1698). Nur 6 Stellen im Export rufen `warn` auf (871, 1607, 1626, 2392, 2614, 2778).
- Import: `block_command` und `environment` geben bei jeder Abweichung `None` und damit einen `rawLatexBlock`; der Grund erscheint nur als Zahl in der Warnung
  „n Abschnitt(e) …“ (`import.rs:4218`), nicht als Ursache.

**Tote bzw. verdächtige Stellen**
- `import.rs:1642-1646`: Die Bedingung (`position != skip_spaces(…)` bzw. `source[position..].len() != rest.len()`) ist nach der vorherigen
  Zeile 1495 bzw. 1505 immer falsch – offenbar Überbleibsel.
- Zwei verschiedene `CITE_COMMANDS`: `export.rs:266` (vom Importer verwendet) und `review.rs:60` (enthält z. B. `citealt`, `citealp`,
  `citeyearpar`, fehlt aber `Cite`, `fullcite`). `\citealt{…}` wird im Import deshalb zu `rawLatexInline`, vom Abgabe-Check aber dennoch geprüft.
- `BLOCK_ENVIRONMENTS` (`import.rs:34`) und `CONTAINER_ENVIRONMENTS` (`import.rs:926`) sind getrennte Listen: Text, der ohne Leerzeile direkt vor
  `\begin{tcolorbox}` o. Ä. steht, wird nicht als Absatzende erkannt (`paragraph_end` prüft nur `BLOCK_ENVIRONMENTS`, 1733).
- Das Privatzeichen-Platzhalterverfahren (`import.rs:133`, 1475, 1533) verwechselt Eingaben, die selbst U+E000/U+E001 enthalten.

**Quelltreue-Randfälle**
- Der Text nach `\end{document}` (`ImportResult.postamble`) wird nirgends weiterverwendet (Suche in `lib.rs`/`src/`), `export_document`
  schreibt immer nur `\end{document}\n` (`export.rs:2874`) – Inhalt dahinter geht beim Wechsel Code → visuell → Code verloren.
- `assign_source_keys` (`export.rs:230`) nutzt einen frischen `Exporter` ohne die Zustände von `export_document` (`biblatex`, `layout_started`/`columns`
  in mehrspaltigen Dokumenten, `block`-Reihenfolge). Hängt die Ausgabe eines Blocks davon ab (`directory` 2377, `float_placement` 1482),
  kann `sourceKey` beim Export nicht passen und das Original wird verworfen. Auswirkung nicht getestet.
- Das Speichern der Projektdatei behält `sourceLatex`/`sourceKey` (`project.rs:143-174`), d. h. der Originaltext aller abweichend formatierten
  Blöcke steht zusätzlich im JSON.
- `includes.rs:81-90`: Teildateien in Latin-1 werden beim Lesen umgewandelt, `split` schreibt UTF-8; der Byte-Vergleich in `lib.rs:1458-1461`
  sieht sie dann bei jedem Speichern als geändert. `includes.rs:143` sucht `\begin{document}` mit `find` ohne Kommentarprüfung, `export::split_document` (2915)
  dagegen überspringt auskommentierte Stellen.
- `export.rs:40` (`block_line_ranges`) sucht den Blockcode **textuell** im fertigen Dokument; sehr kurze oder gleiche Blöcke können nur dank des
  fortlaufenden Cursors richtig zugeordnet werden.

**Sonstiges**
- `slides.rs:508` (`svg_to_pdf`) lädt Systemschriften (`load_system_fonts`) – SVG-Text kann so je Rechner unterschiedlich gesetzt werden.
- `preamble::strip_comments` (615) erkennt `%` in `verbatim`-Umgebungen nicht; `loaded_packages`/`infer_settings_from_preamble` arbeiten darauf.
- `import.rs:1130`: `read_arguments(...)?` im Closure `find_argument` bricht nach dem ersten fehlgeschlagenen Treffer die Suche für
  `\title`/`\author`/`\addbibresource` ab.
