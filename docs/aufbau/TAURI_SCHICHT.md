# Tauri- und Rust-Schicht außerhalb des Kerns

Stand: gelesen am Code von Version 0.2.1. Diese Datei vertieft [ARCHITEKTUR.md](../ARCHITEKTUR.md) und
[ENTWICKLUNG.md](../ENTWICKLUNG.md) und wiederholt sie nicht. Sie beschreibt `src-tauri/src/*.rs` **ohne**
`core/`, dazu `src-tauri/src/bin/`, `Cargo.toml`, `tauri.conf.json`, `capabilities/`, `resources/`,
`.github/workflows/` und `scripts/`. Angaben der Form `datei:zeile` beziehen sich auf `src-tauri/src/`, wenn kein
anderer Ordner genannt ist. Zeilen ändern sich: bei Zweifel nach dem Funktionsnamen suchen.

## 1. Start der App

### 1.1 Ablauf

1. **`main.rs`** (29 Zeilen) ist nur der Einstieg. `windows_subsystem = "windows"` (Release, `main.rs:2`) unterdrückt
   das Konsolenfenster. `include!` holt zwei von `build.rs` erzeugte Dateien: `EMBEDDED_ADDONS` (je Datei ein
   `include_bytes!`) und das Assembler-Fragment für das TeX-Bundle (`main.rs:7-8`). `tex_bundle()` liest die Bytes
   zwischen den Symbolen `visutex_tex_bundle_start` und `visutex_tex_bundle_end` (`main.rs:10-22`, mit
   `unsafe`). Danach ruft `main()` `visutex_lib::run_with(EmbeddedAssets { … })` (`main.rs:24-29`).
2. **`run_with`** (`lib.rs:1824`) arbeitet der Reihe nach ab:
   - `embedded::install(assets)` merkt die eingebetteten Bytes in einem `OnceLock` (`lib.rs:1825`, `embedded.rs:24`).
   - `launch::remember(std::env::args_os())` speichert Dateien aus der Befehlszeile (`lib.rs:1827`, siehe 1.3).
   - `setup::cleanup_leftovers()` räumt `*.old`/`*.neu` neben der EXE auf (`lib.rs:1829`, `setup.rs:339`).
   - `fonts::configure_fontconfig()` setzt vor allen weiteren Threads `FONTCONFIG_FILE` (`lib.rs:1831`, `fonts.rs:71`).
   - Ein Hintergrund-Thread baut die Schriftliste auf (`lib.rs:1833-1835`, `fonts::installed_families`).
   - `tauri::Builder::default()` mit den Plugins `opener` und `dialog` (`lib.rs:1837-1838`), `.manage(AppState::default())`
     (`lib.rs:1839`), einem `.setup`-Haken (`lib.rs:1840-1849`), dem `invoke_handler` mit 75 Befehlen
     (`lib.rs:1850-1926`) und `.run(tauri::generate_context!())` (`lib.rs:1927`). Scheitert das, bricht `.expect(…)` ab
     (`lib.rs:1928`) – das einzige `expect` im Nicht-Test-Code der besprochenen Dateien.
3. **`run()`** (`lib.rs:1819`) startet dieselbe Funktion ohne eingebettete Dateien (Entwicklung, Tests); dann gelten die
   Rückfälle auf `resources/` (siehe 1.4).

Im `.setup`-Haken passiert nur eines: ein Thread ruft `setup::refresh_after_update(&data_dir)`, damit nach einem Update
die Versionsnummer unter „Apps“ nachgezogen wird (`lib.rs:1842-1847`, `setup.rs:367`). Seit F41 gibt es `on_window_event` in `fenster.rs` (Fokus, Aufräumen beim Zerstören, siehe 2.0); das Schließen mit ungespeicherten Änderungen steuert weiterhin die Oberfläche
(`src/App.tsx:1502`, `onCloseRequested` → `destroy()`; deshalb die Berechtigung `core:window:allow-destroy`).

### 1.2 Zustand (`AppState`)

`AppState` (`lib.rs:49-53`) hat genau zwei Felder:

| Feld | Typ | Zweck |
|---|---|---|
| `pdfs` | `PdfStore` (`pdf.rs:35`) | zuletzt kompilierte PDFs (höchstens 3, siehe 3.5) |
| `tex` | `Mutex<TexOptions>` (`lib.rs:52`) | Optionen aus der Oberfläche: `allow_online`, `package_cache_dir`, `bundle_path` |

`TexOptions` setzt die Oberfläche über `set_tex_options` (`lib.rs:261`); `bundle_config` (`lib.rs:102`) liest sie bei
jedem Kompilieren/Vorschauen neu. Weitere globale Zustände sind **statische** Strukturen, nicht Teil von `AppState`:

| Statik | Datei:Zeile | Inhalt |
|---|---|---|
| `ENGINE_LOCK: Mutex<()>` | `compile.rs:18` | serialisiert alle Tectonic-Läufe |
| `PENDING: Mutex<Option<Vec<PathBuf>>>` | `launch.rs:12` | Startdateien (einmalig abholbar) |
| `ASSETS`, `BUNDLE_PATH`, `ADDONS_PATH` (`OnceLock`) | `embedded.rs:20-22` | eingebettete Bytes, entpackte Pfade |
| `FAMILIES` (`OnceLock`), `FONTCONFIG` (`Once`) | `fonts.rs:13-14` | Schriftliste, Fontconfig-Einrichtung |
| `CATALOG` (`OnceLock`, lokal in der Funktion) | `lib.rs:771` | Skizzen-Katalog, einmal geparst |
| PDF-Grafik-Cache (`OnceLock<Mutex<HashMap>>`) | `preview.rs:233-238` | SVG-Vorschauen von PDF-Bildern |
| Lesbarkeits-Cache für PNG/JPEG | `prepare.rs:191` | Ergebnis von `graphic_is_readable` |
| `HANDLER` (Windows) | `share.rs:39` | Token des Teilen-Handlers |

### 1.3 Startdateien und Dateizuordnungen

- **Übergabe**: Beim Doppelklick im Dateimanager startet das Betriebssystem `visutex <Datei>`. `launch::file_arguments`
  (`launch.rs:16`) überspringt `argv[0]`, verwirft Argumente mit führendem `-` (z. B. `--uninstall`), filtert auf die
  Endungen `vtxaddon`, `visutex`, `vtxslides`, `tex` (`launch.rs:10`), verlangt `is_file()` und macht die Pfade
  absolut. `startup_files` (`lib.rs:711`) liefert sie **einmalig** (`launch::take`, `launch.rs:41`) an die Oberfläche; ein
  Neuladen öffnet sie nicht erneut.
- **Registrierung je Installationsart**: Setup.exe/MSI und die Linux-Pakete über `bundle.fileAssociations`
  (`tauri.conf.json:42-67`, drei Typen: `vtxaddon` Rolle Viewer, `visutex` und `vtxslides` Rolle Editor) sowie
  `packaging/linux/visutex-mime.xml` (per `files` in deb/rpm, `tauri.conf.json:84,88`). Die einzelne EXE und die
  AppImage registrieren sich selbst: Windows über `reg add` unter `HKCU\Software\Classes` mit eigenen ProgIDs
  (`setup.rs:732-750`, Liste `FILE_TYPES` `setup.rs:27`), Linux über `.desktop`-Dateien und MIME-Dateien im
  Benutzerordner (`setup.rs:838-880`). `dragDropEnabled` ist abgeschaltet (`tauri.conf.json:20`), Ablegen von Dateien
  ins Fenster geht also nicht über Tauri.
- **Zweite Instanz (F41)**: `tauri-plugin-single-instance` ist als **erstes** Plugin in `run_with` eingehängt, aber nur,
  wenn `launch::single_instance_for_this_process` es erlaubt (`SingleInstance::On | Off | AfterExitOf(pid)`):
  `--uninstall` nie; Debug-Builds nur mit `VISUTEX_EINZELINSTANZ=1`; Linux mit kaputter `DBUS_SESSION_BUS_ADDRESS` nie
  (das Plugin würde dort bei `panic = "abort"` abstürzen; Prüfung über `zbus::Address`, nur Linux); Nicht-UTF-8-Argumente
  nie. Die zweite Instanz übergibt ihre Argumente (`file_arguments_in(args, cwd)`: relative Pfade gegen deren
  Arbeitsordner, Schalter verworfen, Doppelte entfernt) an `fenster::handle_forwarded` und endet.
- **Neustart (`restart_into`, `lib.rs`)**: hängt `--neustart=<pid>` an; die neue Instanz wartet bis 15 s auf das Ende
  der alten (`launch::wait_for_exit`: Windows `WaitForSingleObject`, Linux `/proc/<pid>/stat`) und registriert **dann**
  Single-Instance. Das Update-Skript (Setup.exe/MSI) startet mit `--neustart` ohne pid (alte Instanz ist schon beendet).
- **Je Fenster statt einmalig**: `launch` hält `PENDING` je Fensterbezeichnung (`remember_for`, `take_for`, `has_pending`,
  `forget`; auch `NewDocument { template, addon, recovery }`). `startup_files` (jetzt in `fenster.rs`) liefert die Dateien
  des aufrufenden Fensters und verteilt weitere Dokumente sofort an neue Fenster. Das Ereignis `open-files` hat keine
  Nutzlast; das Fenster holt mit `startup_files` ab. Dateien liegen vorher bereit, **keine Pfade in URLs**.

### 1.4 Eingebettete Dateien

`embedded.rs` schreibt TeX-Bundle und Add-ons beim ersten Bedarf in den Cache-Ordner: `<app_cache_dir>/mitgeliefert/
tex-<Version>/tex-bundle.zip` und `…/addons-<Version>/…` (`embedded.rs:33-37`, `68-107`). `<Version>` ist
`CARGO_PKG_VERSION`, **nicht** die CI-Version aus `VISUTEX_VERSION`. Ältere Versionsordner werden entfernt
(`embedded.rs:53`). Geschrieben wird über eine `.tmp`-Datei und `files::replace_with`, aber nur, wenn die Zieldatei
fehlt oder eine **andere Größe** hat (`embedded.rs:40-50`). Die Reihenfolge für das Bundle in `bundle_config`
(`lib.rs:128-132`): eigene Datei aus `TexOptions.bundle_path` → eingebettetes → `resources/tex-bundle.zip` neben dem
Programm → keines (dann Online-Standard-Bundle, falls erlaubt).

## 2. Tauri-Befehle

Die ersten 75 `#[tauri::command]` stehen in `lib.rs` (Zeilenangaben beziehen sich darauf); seit F41 kommen die Fenster-Befehle aus `fenster.rs` (2.0) und `cursor_to_code`/`cursor_to_block` (2.3) hinzu. Die Spalte *Ausführung*:

- **async+bl.** = `async fn`, Arbeit in `blocking(…)` (`lib.rs:68`, ein Wrapper um `tauri::async_runtime::spawn_blocking`,
  Fehler eines abgestürzten Threads werden zu „Interner Fehler: …“).
- **async** = `async fn` ohne `spawn_blocking` (nur Speicherzugriffe oder Pfadberechnungen).
- **sync** = `fn` ohne `async`. Nach der Tauri-Dokumentation laufen solche Befehle auf dem Hauptthread; hier sind es
  neun kurze Befehle (siehe 8).

*Kernmodul* bedeutet ein Modul in `src-tauri/src/core/`; „–“ steht für Befehle, die nur Module außerhalb des Kerns
nutzen. Zeile = Zeile der `fn`.

### 2.1 Allgemein, System, Einstellungen

| Befehl | Zeile | Ausführung | Was er tut | Kern/Modul |
|---|---|---|---|---|
| `app_info` | 242 | async+bl. | Version, Bundle-Art/Dateizahl, installierte Schriften | `core::settings`; `texbundle`, `fonts`, `updates` |
| `set_tex_options` | 261 | sync | speichert `TexOptions` im `AppState` | – |
| `system_check` | 269 | async+bl. | Systemprüfung (Engine, Bundle, Cache, Daten, Schriften, WebView, Zotero) | `system`, `zotero` |
| `startup_files` | 711 | sync | Startdateien, einmalig | `launch` |
| `share_file` | 720 | async+bl. | Teilen-Fenster (Windows) bzw. `xdg-email` (Linux) | `share` |

### 2.2 Einrichtung und Updates

| Befehl | Zeile | Ausführung | Was er tut | Modul |
|---|---|---|---|---|
| `setup_status` | 668 | async+bl. | Einrichtungszustand, ob der Bildschirm erscheint | `setup` |
| `setup_install` | 675 | async+bl. | EXE kopieren, Verknüpfungen/Dateitypen/„Apps“-Eintrag, dann neu starten | `setup` |
| `setup_use_portable` | 684 | async+bl. | Entscheidung „ohne Installation“ merken | `setup` |
| `setup_set_autostart` | 690 | async+bl. | Autostart ein/aus | `setup` |
| `setup_uninstall` | 697 | async+bl. | Integration entfernen, Cache leeren, Programm nach dem Beenden löschen, beenden | `setup` |
| `update_check` | 725 | async+bl. | GitHub-Releases abfragen | `updates` |
| `update_install` | 732 | async+bl. | laden, prüfen, ersetzen/Installer starten; Ereignis `update-progress` | `updates`, `setup` |

### 2.0 Fenster (`fenster.rs`, F41)

Die Befehle dieses Moduls stehen **nicht** in `lib.rs`, sondern in `src-tauri/src/fenster.rs`; alle `async` (Arbeit in
`spawn_blocking`), Berechtigungen für `["main", "dok-*"]` (`capabilities/default.json`).

| Befehl | Was er tut |
|---|---|
| `startup_files` | Dateien des Fensters abholen; weitere Dokumente sofort an neue Fenster verteilen |
| `window_report` | Fenster meldet Dokument (`WindowDoc`: Pfad, Titel, Folien-Pfad, Sitzung) und „settled“ |
| `open_documents` | Dateien/neues Dokument öffnen: `"here"` oder anderes Fenster (`route`) |
| `window_new` | neues leeres Fenster (`dok-<n>`, Versatz 32 px) |
| `windows_list`, `window_focus` | Fensterliste, Fenster nach vorn |
| `windows_side_by_side` | zwei Fenster im Arbeitsbereich des Monitors nebeneinander |

- `Registry` trennt Fokus und Belegung („leer“-Meldung bis 10 s nach Belegung hebt sie nicht auf); `route(files, windows,
  preferred)` ist rein und tabellengetestet; `handle_forwarded` läuft in eigenem Thread unter der Sperre `ROUTING`.
- `on_window_event` merkt Fokus und räumt beim Zerstören auf (`PdfStore::remove_window`, Folien-Arbeitsordner
  `visutex-folien/<label>`, `launch::forget`). `compile-progress` geht per `emit_to(Fenster)`.
- Vor Update/Einrichtung/Deinstallation sendet die Oberfläche `flush-recovery` an alle Fenster und wartet (3 s) auf
  `recovery-flushed` (`api.flushAllWindows`).

### 2.3 LaTeX-Kern (Export, Import, Analyse)

| Befehl | Zeile | Ausführung | Was er tut | Kernmodul |
|---|---|---|---|---|
| `export_document` | 289 | async+bl. | Dokument-JSON → LaTeX, mit Add-on-Präambel | `core::export`, `settings` |
| `import_latex` | 312 | async+bl. | LaTeX → Dokument-JSON | `core::import` |
| `code_to_document` | 336 | async+bl. | Code-Ansicht → Visuell; verwaltete/eigene Präambel; fehlende Dateien | `core::import`, `markers`, `settings` |
| `preamble_macros` | 781 | async+bl. | eigene Makros der Präambel | `core::macros` |
| `analyze_document` | 786 | async+bl. | Wörter, Gliederung u. Ä.; neu `previewLimits` (K1) | `core::analysis` |
| `cursor_to_code` | 416 | async+bl. | Schreibmarke (Block + Texthinweis) → Zeile/Spalte im angezeigten Code (K2) | `core::cursor` |
| `cursor_to_block` | 427 | async+bl. | Zeile/Spalte → Block + Texthinweis (K2, auch Sprung aus Fehlerkarten) | `core::cursor` |
| `review_document` | 793 | async+bl. | Abgabe-Check; liest die `.bib` und prüft Bilddateien | `core::review` |
| `check_resources` | 840 | async+bl. | fehlende Projektdateien zum LaTeX-Code | `files` |
| `chart_to_latex` | 391 | sync | Diagramm → pgfplots/TikZ | `core::chart` |
| `chart_from_code` | 397 | sync | Diagramm-Modell aus Kommentarzeile | `core::chart` |
| `chart_parse_table` | 403 | sync | eingefügten Text in Tabelle zerlegen | `core::chart` |
| `sketch_to_latex` | 635 | sync | Skizze → TikZ/CircuiTikZ | `core::sketch` |
| `sketch_from_code` | 641 | sync | Skizzenmodell aus Code | `core::sketch` |
| `sketch_catalog` | 770 | async+bl. | Symbolkatalog aus eingebettetem JSON, einmal gecacht | `core::sketch_catalog` |
| `compare_texts` | 629 | async+bl. | Zeilen- und Wortvergleich | `core::diff` |

### 2.4 Kompilieren, PDF, Vorschau

| Befehl | Zeile | Ausführung | Was er tut | Modul |
|---|---|---|---|---|
| `compile_document` | 870 | async + eigener `spawn_blocking` | vollständiger Lauf (3.1); Antwort `CompileResult`, Fehler `CompileFailure` | `compile`, `prepare`, `pdf`, `core::synctex`, `core::review` |
| `synctex_to_source` | 943 | async | PDF-Punkt (Seite, x, y in bp) → Zeile | `core::synctex` |
| `synctex_to_pdf` | 959 | async | Zeile → PDF-Stelle | `core::synctex` |
| `render_pdf_page` | 972 | async+bl. | Seite als PNG (`tauri::ipc::Response`, Rohbytes) | `pdf` |
| `render_pdf_page_svg` | 985 | async+bl. | ganze Seite als SVG-Text, weißer Grund | `pdf` |
| `save_pdf` | 995 | async+bl. | PDF-Bytes atomar speichern | `files` |
| `render_tikz` | 1002 | async+bl. | TikZ/CircuiTikZ als eigenständiges Dokument → SVG-data:-URL | `compile`, `pdf`, `core::chart` |
| `render_latex_previews` | 1063 | async+bl. | Roh-LaTeX-Blöcke gesammelt als SVG-Vorschauen | `preview` |
| `resolve_image` | 1087 | async+bl. | Bild wie LaTeX auflösen, Ordner fürs Asset-Protokoll freigeben | `preview`, `files` |

### 2.5 Projekte, Dateien, Bilder

| Befehl | Zeile | Ausführung | Was er tut | Modul |
|---|---|---|---|---|
| `new_project` | 1156 | async+bl. | neues Dokument/Vorlage/Add-on-Vorlage in temporärem Ordner | `templates`, `addons`, `core::project`, `core::languages` |
| `load_project` | 1203 | async+bl. | Container entpacken, `.tex` einlesen (mit `\input`) oder JSON lesen | `container`, `files`, `core::includes`, `core::import`, `core::project` |
| `save_project` | 1290 | async+bl. | Container schreiben (mit `latex`) bzw. altes JSON; Version anlegen | `container`, `history`, `files`, `core::project` |
| `export_tex` | 1413 | async+bl. | `.tex` mit Ressourcen, Add-on-Dateien, Teildateien | `files`, `core::support`, `core::includes` |
| `export_latex_zip` | 588 | async+bl. | reines LaTeX-ZIP ohne VisuTeX-Daten | `container`, `files`, `core::support` |
| `project_copy` | 554 | async+bl. | Kopie der Projektdatei ohne Verlauf/Meta, ggf. nach `teilen/` | `container` |
| `file_stamp` | 1556 | async+bl. | Änderungszeit + Größe | `files` |
| `read_text_file` | 1561 | async+bl. | Textdatei lesen (UTF-8, sonst Latin-1) | `files` |
| `allow_project_dir` | 1566 | sync | Ordner für das Asset-Protokoll freigeben | – |
| `import_image` | 1573 | async+bl. | Bilddatei → `Abbildungen/`, ggf. konvertieren | `images` |
| `import_image_data` | 1581 | async+bl. | Zwischenablage-Bild (data:-URL) → `Abbildungen/` | `images`, `core::export` |

### 2.6 Versionsverlauf

Alle erhalten `store: VersionStore` (`lib.rs:416`) und lösen daraus den Ordner auf (`version_dir`, `lib.rs:438`).

| Befehl | Zeile | Ausführung | Was er tut |
|---|---|---|---|
| `history_location` | 481 | sync | Ordner als Text („Gespeichert in …“) |
| `history_list` | 487 | async+bl. | Versionen, neueste zuerst |
| `history_snapshot` | 498 | async+bl. | Version anlegen (mit Projektdateien) |
| `history_read` | 517 | async+bl. | LaTeX einer Version |
| `history_restore_files` | 524 | async+bl. | Bilder/Literatur einer Version zurückschreiben |
| `history_rename` | 535 | async+bl. | benennen |
| `history_delete` | 546 | async+bl. | löschen + Aufräumen |

Modul jeweils `history` (plus `container::work_dir` für Projektdateien).

### 2.7 Folien

| Befehl | Zeile | Ausführung | Was er tut | Kernmodul |
|---|---|---|---|---|
| `slides_to_latex` | 1488 | async+bl. | Deck → Beamer + eingebettete Bilder | `core::slides` |
| `slides_load` | 1495 | async+bl. | `.vtxslides` lesen | `core::slides` |
| `slides_save` | 1505 | async+bl. | bereinigen, JSON atomar schreiben | `core::slides`, `files` |
| `slides_compile` | 1523 | async, ruft `compile_document` | Export + Kompilieren in `<temp>/visutex-folien` | `core::slides`, `compile` |
| `slides_read_image` | 1551 | async+bl. | Bild als data:-URL (Rest siehe `images.rs:235`ff.) | `images` |

### 2.8 Literatur und Zotero

| Befehl | Zeile | Ausführung | Was er tut | Kernmodul |
|---|---|---|---|---|
| `read_bib` | 1602 | async+bl. | `.bib` parsen (Pfad über `bib_path`, `lib.rs:1590`) | `core::bibtex` |
| `add_bib_entries` | 1646 | async+bl. | Einträge in die `.bib` mischen | `core::bibtex` |
| `lookup_reference` | 1657 | async+bl. | DOI/ISBN nachschlagen (Internet) | `references`, `core::identifiers` |
| `zotero_status` | 1682 | async+bl. | Zotero erreichbar? Better BibTeX? lokale API? | `zotero` |
| `zotero_search` | 1687 | async+bl. | Suche | `zotero` |
| `zotero_import` | 1692 | async+bl. | gewählte Einträge als BibTeX in die `.bib` | `zotero`, `core::bibtex` |

### 2.9 Add-ons und Vorlagen

| Befehl | Zeile | Ausführung | Was er tut | Kernmodul |
|---|---|---|---|---|
| `addons_list` | 1709 | async+bl. | installierte + mitgelieferte Add-ons mit Symbolen | `addons`, `core::addon` |
| `addons_install` | 1715 | async+bl. | Datei/ZIP/Ordner installieren | `addons` |
| `addons_inspect` | 1725 | async+bl. | prüfen ohne Installation | `addons` |
| `addons_problems` | 1732 | async+bl. | nicht ladbare Ordner mit Ursache | `addons` |
| `addons_open_folder` | 1739 | async | Add-on-Ordner im Dateimanager öffnen (opener-Plugin) | – |
| `addons_remove` | 1748 | async+bl. | entfernen (nicht Mitgeliefertes) | `addons` |
| `addons_set_enabled` | 1754 | async+bl. | ein-/ausschalten | `addons` |
| `addons_save` | 1767 | async+bl. | eigenes Add-on aus dem Editor speichern | `addons`, `core::addon` |
| `addons_icon_preview` | 1785 | async+bl. | SVG prüfen, als data:-URL | `addons`, `core::addon` |
| `addons_export` | 1790 | async+bl. | `.vtxaddon` schreiben | `addons` |
| `templates_list` | 1796 | async+bl. | eingebaute + Add-on-Vorlagen | `templates` |

Muster der Befehle: Pfade und Daten kommen als `String`/`Value` von der Oberfläche; `addon_dirs(&app)` (`lib.rs:138`)
wird **vor** `blocking` auf dem Async-Thread aufgerufen und legt dabei ggf. den Add-on-Ordner an.

### 2.9a Add-on-Laufzeit (Add-ons mit Code) – `src-tauri/src/addon_runtime/`

Seit 2026-11-22. Alle Befehle `async`; nichts wartet im Haupt-Thread auf ein Add-on. Zusätzlich zu den Befehlen aus 2.9
(`addons_set_code_enabled`, `addons_set_dev_mode`, `addons_open_data_folder`, `addons_open_log_folder`,
`addons_remove_with_data` in `addons.rs`) gibt es:

| Modul | Aufgabe | Tauri-Befehle |
|---|---|---|
| `app.rs` | ein Supervisor je App (`init` im `setup`, Autostart ≈ 2 s nach dem ersten Fenster, `shutdown_all` beim Ende), Ereignis `addon-status` | `addons_runtime_status`, `addons_restart`, `addons_log`, `addons_stop` |
| `supervisor.rs`, `dispatch.rs` | Zustandsautomat je Add-on (`stopped/starting/running/stopping/failed`), `initialize`/`shutdown`, Neustart-Regel, Hänge-/Rate-Regel, Ereignis-Warteschlange | – |
| `process.rs` | Prozess ohne Shell, Umgebung (Allow-List, AppImage-Bereinigung, `VISUTEX_*`), Job-Objekt/Prozessgruppe | – |
| `bridge.rs` | Rundweg zum Fenster: Ereignis `addon-request` → Fenster → `addon_respond`; Frist 15 s, Revision, `WindowClosed` | `addon_respond`, `addon_cancel`, `addon_host_ready`, `addon_dev_request` (nur Debug-Builds) |
| `host.rs` | Host-API außerhalb von `document.*`: `compile.*`, `project.*`, `ui.*`, `settings.*`; Fenster-Ereignisse | `addon_emit_event`, `addon_window_view`, `addons_set_app_prefs`, `addon_ui_items`, `addon_status_click`, `addons_run_command`, `addons_cancel_command`, `addons_dynamic_commands`, `addons_settings_get/set` |
| `project.rs`, `settings.rs` | Projektdateien (Pfadprüfung, atomar, nie das Hauptdokument), Einstellungen (`settings.json` atomar) | – |
| `log.rs` | Protokolldatei je Add-on (Rotation 1 MB/14 Tage, Geheimnisse geschwärzt), Mitschnitt `<id>.trace.jsonl` im Entwicklermodus | – |

Die Datei `bin/test_addon.rs` (Feature `test-addon`) ist ein Test-Add-on für `tests/addon_runtime.rs` und
`tests/addon_supervisor.rs`. Das Modul ist per Clippy panikfrei. Schnittstelle nach außen: [`../ADDONS-PROTOKOLL.md`](../ADDONS-PROTOKOLL.md).

## 3. Kompilier-Pipeline

### 3.1 Überblick

```
compile_document (lib.rs:870)
  ├─ bundle_config (lib.rs:102)      TexOptions → BundleConfig
  ├─ ensure_project_root (lib.rs:153)  Projektordner anlegen
  ├─ addon_dirs().search_paths()     TeX-Ordner aktivierter Add-ons
  └─ spawn_blocking
       ├─ files::write_assets        eingebettete Bilder als Dateien (nur wenn fehlend)
       ├─ fehlende \input/\include?  → Abbruch (lib.rs:895-906)
       ├─ fonts::hint_prefix         Schrift-Vorabantworten vor das Dokument (lib.rs:908)
       ├─ compile::compile           (compile.rs:218)
       │    ├─ ENGINE_LOCK
       │    ├─ open_bundle           (texbundle.rs:189)
       │    ├─ prepare_for_engine    (prepare.rs:217)
       │    ├─ core::support         eigene .bst/.sty → <temp>/visutex-tex
       │    ├─ ProcessingSessionBuilder → session.run
       │    └─ Log/BLG parsen        → CompileOutput
       ├─ core::review::layout_issues(log)
       ├─ pdf::load                  (hayro parst das PDF)
       └─ core::synctex::parse
  └─ state.pdfs.insert               → pdf_id (lib.rs:929)
```

Antwort `CompileResult` (`lib.rs:858`): `pdf_id`, `pages` (Größe in bp), `messages`, `duration_ms`, `missing_files`,
`layout_issues`. Fehlschlag: `CompileFailure` (`compile.rs:71`) mit `message`, `messages`, `log`, `missing_files` – der
Befehl gibt also im Fehlerfall ein **Objekt** statt eines Strings zurück (`lib.rs:877`). Fortschritt kommt als
Ereignis `compile-progress` (Text) an alle Fenster (`lib.rs:910`).

### 3.2 prepare.rs: Anpassungen für die Engine

`prepare_for_engine` (`prepare.rs:217`) verändert nur den Text, der an die Engine geht, nie die Datei des Nutzers, und
hält Zeilennummern stabil (alles in derselben Zeile):

- `\DocumentMetadata{…}` vor `\documentclass` wird durch Leerzeichen ersetzt (`prepare.rs:230`).
- `biblatex`: `backend=biber` → `backend=bibtex`, fehlt die Angabe, wird sie eingefügt (`prepare.rs:348-374`);
  `pdfx` wird übersprungen (Kopfkommentar `prepare.rs:9`).
- `fontenc` mit `T1` und keine eigene Schriftart → `\usepackage{lmodern}` ergänzt (`prepare.rs:325-345`; Paketliste
  `FONT_PACKAGES`, `prepare.rs:280`).
- Fehlende oder nicht lesbare `\includegraphics` → `\visutexmissinggraphic` (`prepare.rs:17`, `119`), das Makro wird als
  Präfix **ohne Zeilenumbruch** vorangestellt. Lesbarkeit prüft `graphic_is_readable` (`prepare.rs:187`): PNG/JPEG
  werden vollständig dekodiert (beschädigte Dateien brächten xdvipdfmx zum Absturz), Ergebnis zwischengespeichert
  nach (Pfad, Größe, Änderungszeit).
- Hinweise erscheinen als `TexMessage` mit Text „Hinweis: …“ und Stufe `warning` (`compile.rs:292-298`).

### 3.3 Tectonic-Sitzung (compile.rs)

Einstellungen (`compile.rs:248-274`):

- Sicherheit: `SecurityStance::MaybeAllowInsecures`, nötig für `extra_search_paths`; Shell-Escape bleibt aus
  (`.shell_escape_disabled()`).
- Eingabe `primary_input_buffer`, Dateiname `dokument.tex` (`MAIN_NAME`, `compile.rs:20`), Format `latex`,
  `keep_logs(true)`, `keep_intermediates(false)`, `synctex(true)`, `do_not_write_output_files()` (alles bleibt im
  Speicher, `MemoryFileCollection`), Ausgabeformat PDF.
- `filesystem_root(project_root)` macht den Projektordner für `\input`, Bilder, `.bib` sichtbar.
- `continue_on_errors: true` (wie `nonstopmode`): Fehler im Dokument erzeugen trotzdem ein PDF. Fehlende Dateien bleiben
  fatal; `missing_files` wertet das Log aus und die Oberfläche bietet Nachladen an.
- Nach `session.run`: `into_file_data()` liefert Log, `.aux`, `.blg`, PDF, SyncTeX. `core::texlog::parse_log` (früher in
  `compile.rs`) macht aus `! …`/`l.<n>` Fehler und aus `… Warning:` Warnungen (mehrzeilige werden zusammengezogen) und
  ergänzt Art, Argumente, Datei, Spalte (K4); `compile.rs` ruft danach `texlog::locate_columns(…, engine_latex, latex)` auf; aus der `.blg` kommen
  BibTeX-Warnungen (`compile.rs:299-312`). SyncTeX wird bei Bedarf entpackt (`compile.rs:51-67`).
- Ergebnislogik: `Ok` ohne PDF → eigener Fehler (`compile.rs:327-332`); `Err` → erste Fehlermeldung mit Zeile als
  `message`, sonst „Kompilierung fehlgeschlagen“ (`compile.rs:334-355`).

### 3.3a Hilfsdateien wiederverwenden (`AUX_CACHE`, R3-1)

- `compile.rs`: prozessweiter Speicher `AUX_CACHE` (höchstens 16 Einträge, 8 MB je Eintrag), Schlüssel = Projektordner +
  Hash von Präambel und Suchpfaden. Gemerkt werden `aux toc lof lot lol bbl out nav snm vrb`.
- Ablauf: erster Lauf wie bisher; folgende Läufe mit `reruns(0)` und den alten Hilfsdateien, eingespeist über
  `texbundle::OverlayBundle` (umhüllt das Bundle, liefert die Hilfsdateien zuerst; **nichts im Projektordner**). Danach
  Vergleich geschrieben ↔ gelesen; bei Änderung Folgelauf (insgesamt höchstens 4 Läufe). Bei Fehlern oder Misserfolg werden
  die Hilfsdateien verworfen und es wird einmal wie bisher ohne sie gesetzt.
- Messung (Release, 107 Seiten): 9,28 s → 3,35 s (Faktor 2,8); Test `second_compile_uses_one_tex_pass_with_same_pdf`.
  `compile()` bleibt die Schnittstelle; ein Befehl „Cache leeren“ gibt es nicht (`aux_cache_remove` ist intern).

### 3.3b Setz-Dienst, Live-Lauf, Präambel-Format (R3-3 bis R3-7, Stand 2026-11-23)

Die Zeilenangaben in 3.1, 3.3 und 3.8 beschreiben den Zustand **vor** R3; maßgeblich ist hier das Folgende.

- **Gliederung `compile.rs`:** `run_engine` (Lauf bis stabil; im App-Prozess oder im Setz-Dienst) und `compile_inner`
  (Vorbereitung, Hilfsdateien-Speicher, Formatwahl, Auswertung). Öffentlich: `compile` (Vorschauen, App-Prozess, ohne
  Format), `compile_doc` (mit geprüftem Format, App-Prozess, Tests), **`compile_document`** (App: Setz-Dienst,
  Abbruchmarke), `compile_forced_format` (Tests). `CompileFailure.cancelled` kennzeichnet abgebrochene Läufe.
- **Setz-Dienst (`tex_worker.rs`):** Verzweigung in `main.rs` vor `run_with` (kein Fenster, kein Single-Instance).
  Protokoll **v1**: Der Elternprozess legt `<Temp>/visutex-tex-dienst/<pid>-<n>/` an (Hilfsdateien in `seed/`,
  Ergebnisse in `out/`), startet `visutex --tex-dienst` über `AddonProcess` (Windows: Job-Objekt, kein Konsolenfenster;
  Unix: Prozessgruppe + `PDEATHSIG`) und schreibt **eine** JSON-Zeile (`WorkerJob`) auf stdin. Antwortzeilen
  (`WorkerLine`): `ready`, `progress`, `done`/`built`/`failed`. Der Dienst nimmt nur Ordner unter dem Dienst-Temp-Ordner
  an; Shell-Escape bleibt aus. Zeitlimit 300 s (`JOB_TIMEOUT`); meldet er nicht binnen 20 s `ready`, setzt die App im
  eigenen Prozess (für die Sitzung abgeschaltet). Abbruch = Prozess beenden. `lib.rs` ruft `tex_worker::enable` beim
  Start; ein geschlossenes Fenster bricht seinen Live-Lauf ab. Gemessen (Debug-EXE, Windows): Start bis `ready` 35 bis
  37 ms warm (808 ms beim allerersten Start), Abbruch 8 bis 34 ms. Linux-Lauf des Tests: [zu prüfen, CI].
- **Befehle:** `compile_document` (F5) und `live_compile` (`lib.rs`; bricht den vorigen Live-Lauf des Fensters ab,
  abgebrochene Läufe enden mit `cancelled: true`). `CompileResult.pageFingerprints` liefert je Seite einen Fingerabdruck.
- **Hilfsdateien (`AUX_CACHE`, 3.3a):** je Projektordner + Präambel-Hash. Ein Prüflauf mit ungeprüftem Format schreibt
  seine Hilfsdateien **nicht** in den Speicher (sonst bekäme der nächste echte Lauf den falschen Stand).
- **Gekürzte Map (`texbundle.rs`):** Schriftnamen aus den `fnt_def` der XDV, Zeilen der `pdftex.map` wörtlich übernommen;
  Grundschriften virtueller Schriften (`vf_font_names`) kommen hinzu; bei Abbruch oder Warnung von xdvipdfmx und ohne
  passende Schrift gilt die volle Map. Gemessen: xdvipdfmx bei 1 Seite 0,61 s auf 0,10 s.
- **Seitenfingerabdrücke (`pdf::page_fingerprints`):** SHA-256 (16 Byte, hex) über Seitengröße, entpackten Inhaltsstrom,
  Schriftnamen (ohne Teilmengen-Kennung) und Inhalt eingebundener Objekte (Bilder, Formulare); Schriftdateien selbst
  nicht. Sie dienen der Gleichheitsprüfung (`compile::pdf_difference`) und dem seitenweisen Aktualisieren in `PdfPreview`.
- **Präambel-Format (`texformat.rs`, `resources/vtx-format.tex`, `HULL_VERSION` 3):** Cache höchstens 3 Formate bzw.
  150 MB (atomar geschrieben); Bau und Gleichheitsprüfung laufen im Setz-Dienst und blockieren F5 nicht.
  **Standardmäßig aus** (`compile::FORMAT_ENABLED`; Versuch mit `VISUTEX_PRAEAMBEL_FORMAT=1`): Beim VisuTeX-Export
  (129 Seiten) ergab das Format 130 Seiten (Abweichung auf Seite 11, Ursache nicht gefunden), die Prüfung sperrt es zu
  Recht; zudem gilt „geprüft“ nur für den geprüften Dokumentstand. Ohne Format läuft Phase A mit Hilfsdateien, gekürzter
  Map und Dienst. Gemessen (Debug, 129 Seiten): erster Lauf 12,1 s, folgende 4,2 s; Release, 100 Seiten: etwa 3 s.
- **Nebenläufigkeit:** Der Dienst setzt ein Dokument je Prozess; im App-Prozess bleibt `ENGINE_LOCK` (Vorschauen, TikZ,
  Rückfall). Die Aussage in 3.8 „kein Abbruch, kein Zeitlimit“ gilt damit nur noch für den App-Prozess.

### 3.4 Bundle und Formatcache (texbundle.rs)

`open_bundle` (`texbundle.rs:189`) liefert `(Bundle, Formatordner)`:

| Fall | Ergebnis |
|---|---|
| ZIP vorhanden (eingebettet/eigen) | `CompositeBundle { primary: ZipBundle, fallback: Option<Standard-Bundle> }` (`texbundle.rs:51`); Fallback nur bei `allow_online`; Formatordner `<cache_dir>/tex-formats` |
| keine ZIP, `allow_online` | Tectonic-Standard-Bundle (`default_bundle`, `texbundle.rs:151`), Formatordner `<Paketordner>/formate` |
| keine ZIP, offline | Fehlertext mit Hinweis auf die Systemprüfung (`texbundle.rs:206`) |

- Nachgeladene Pakete liegen in `TexOptions.package_cache_dir` bzw. `<app_data_dir>/tex-pakete` (`lib.rs:114-126`),
  nach dem ersten Laden auch offline nutzbar.
- `CompositeBundle::get_digest` nimmt den Digest des primären Bundles (`texbundle.rs:73-75`); Tectonic legt die
  Formatdatei im übergebenen Ordner ab (`format_cache_path`, `compile.rs:255`). Der Zusammenhang zwischen Digest und
  Formatdateiname ist im Tectonic-Quelltext nicht nachgelesen.
- `promote_index_files` (`texbundle.rs:92`) benennt unfertige Index-Zwischendateien des Online-Bundles selbst um, weil
  das Umbenennen unter Windows an gemischten Pfadtrennern scheitern kann.
- `bundle_info` (`texbundle.rs:210`) und die Systemprüfung (`system.rs:98-101`) öffnen das ZIP jeweils neu und zählen
  alle Dateien.

### 3.5 PDF-Anzeige (pdf.rs)

- `pdf::load` parst die Bytes mit `hayro_syntax::Pdf` und liest die Seitengrößen (`pdf.rs:40`). `StoredPdf` hält
  `bytes: Arc<Vec<u8>>`, die geparste Struktur und optional `SyncTex` (`pdf.rs:26-32`).
- `PdfStore` (`pdf.rs:35`) ist eine `VecDeque` hinter einem `Mutex`; `MAX_DOCUMENTS = 3` (`pdf.rs:16`), älteste werden
  verworfen. IDs zählt ein zweiter `Mutex<u64>`. `get` meldet einen verworfenen Stand als „bitte erneut kompilieren“
  (`pdf.rs:83`). Vorschauen für Blöcke, TikZ und PDF-Grafiken laufen über `pdf::load`, **nicht** über den Store.
- Zwei Wege zur Anzeige: SVG (`render_page_svg_white`, `pdf.rs:152`, Standard) und PNG (`render_page_png`, `pdf.rs:88`;
  Skalierung 0,1–8, Kante höchstens 16 000 Pixel, `pdf.rs:104-108`). Der Kommentar am Dateianfang (`pdf.rs:1-3`)
  nennt noch PNG als einzigen Weg.
- `content_view` (`pdf.rs:182`) rastert eine Seite mit 1 Pixel je Punkt und sucht Pixel unter 245 je Kanal, um den
  Inhaltsrahmen zu bestimmen; `stack_svg` (`pdf.rs:244`) setzt Ausschnitte zusammen und macht IDs eindeutig
  (`prefix_ids`, `pdf.rs:235`).
- `save_pdf` (`lib.rs:995`) schreibt die Bytes des gespeicherten PDFs atomar.

### 3.6 SyncTeX

Tectonic liefert die `.synctex.gz` im Speicher, `compile.rs:51` entpackt sie, `core::synctex::parse` macht daraus
`SyncTex` und `compile_document` hängt es an das `StoredPdf` (`lib.rs:923`). `synctex_to_source` (`lib.rs:943`) und
`synctex_to_pdf` (`lib.rs:959`) fragen es nur ab (`line_at(page, x, y)` / `pdf_for_line(line)`). Die Zuordnung Zeile
→ Block liegt im Export (`blockLines`, siehe ARCHITEKTUR) und in der Oberfläche, nicht in dieser Schicht.

### 3.7 Block-Vorschauen (preview.rs)

- `render_blocks` (`preview.rs:184`) kürzt auf `MAX_BLOCKS = 80` (`preview.rs:19`, `take` in Zeile 191) und baut **ein**
  Dokument: Präambel des Dokuments bis vor `\begin{document}`, dann je Block `\visutexblock{i}` (`preview.rs:53-65`).
  Das Makro macht `\clearpage` und schreibt `\visutexblockpage{i}{abs. Seite}` in die `.aux` (über den Hook
  `shipout/before`); `block_pages` liest das zurück (`preview.rs:68`).
- Pro Block höchstens `MAX_PAGES = 3` Seiten (`preview.rs:21`), auf den Inhalt zugeschnitten und als **eine** SVG
  gestapelt, `SCALE = 2.0`; `\begin{titlepage}` als erster Code gilt als ganzseitig und bleibt unbeschnitten
  (`preview.rs:37`, `153-161`).
- Scheitert der gemeinsame Lauf und gibt es mehr als einen Block, wird **jeder Block einzeln** kompiliert, damit
  Fehler dem richtigen Block zugeordnet werden (`preview.rs:197-209`).
- `render_tikz` (`lib.rs:1002`): leerer Code und mehr als 100 000 Zeichen werden abgewiesen; Dokument
  `standalone` mit `border=4pt`, `tikz`-Bibliotheken, `circuitikz` bzw. `pgfplots` je nach Inhalt und der
  Add-on-Präambel; Ergebnis SVG (Skalierung 2,5) als data:-URL (`lib.rs:1038-1055`).
- `resolve_image` (`preview.rs:283`) findet Bilder wie LaTeX (Unterordner, `\graphicspath`, Endungen). PDF-Grafiken
  werden zu SVG gerendert und gecacht (Schlüssel Pfad + Änderungszeit; Grenze 64 Einträge oder 32 MB, dann wird der
  ganze Cache geleert, `preview.rs:274-277`); Dateien außerhalb des Projektordners kommen als data:-URL, weil das
  Asset-Protokoll sie nicht freigibt (`preview.rs:314-330`). EPS wird nicht gerendert (`kind: "eps"`).

### 3.8 Sperren und Nebenläufigkeit

- **Ein Lauf zugleich.** `compile::compile` hält `ENGINE_LOCK` (`std::sync::Mutex`) vom Öffnen des Bundles bis zum
  Ende der Sitzung (`compile.rs:223-226`). Dokument-Kompilieren, Folien-Kompilieren, Block-Vorschauen und TikZ-Vorschau
  stehen damit in einer Schlange. Eine vergiftete Sperre wird übergangen (`into_inner`).
- Jeder wartende Befehl belegt einen Thread des `spawn_blocking`-Pools. Es gibt weder Abbruch noch Zeitlimit eines
  laufenden Kompilierens; die Oberfläche kann nur das Ergebnis verwerfen.
- Zwischenablagen: `visutex-tex` im Temp-Ordner für eigene TeX-Dateien (`compile.rs:240`), je Aufruf überschrieben.
- Fontconfig ist prozessweit (`std::env::set_var` in `call_once`, `fonts.rs:79,107`), die Schriftliste wird einmal
  erzeugt. Ohne die Vorabantworten (`hint_prefix`, `fonts.rs:133`) durchsuchte Tectonic bei jedem Lauf alle
  Systemschriften (im Kopfkommentar `fonts.rs:5-6` mit 4 min 45 s statt 15,7 s gemessen).
- Alle anderen Befehle (Dateien, Verlauf, Add-ons …) haben **keine** gemeinsame Sperre; Schreibvorgänge auf dieselbe
  Datei aus zwei Befehlen gleichzeitig sind nicht abgesichert (Hilfsdateien haben feste Namen, siehe 4.1).
- `panic = "abort"` im Release-Profil (`Cargo.toml:101`): ein Panic in einem Worker-Thread beendet die App; der Pfad
  „Interner Fehler“ aus `blocking` greift nur in Debug-Builds.

## 4. Dateien, Speichern, Verlauf, Wiederherstellung

### 4.1 files.rs

- **Lesen**: `read_text` (`files.rs:32`) liest Bytes, entfernt ein UTF-8-BOM und fällt bei ungültigem UTF-8 auf
  **Latin-1** zurück (jedes Byte wird zu einem Zeichen). Andere Kodierungen (UTF-16, Windows-1252 mit Zeichen
  0x80–0x9F) werden nicht erkannt.
- **Schreiben**: immer UTF-8 ohne BOM (`write_text_atomic`, `files.rs:48`). Eine als Latin-1 gelesene Datei wird beim
  Speichern also zu UTF-8 umkodiert.
- **Atomar ersetzen**: `write_bytes_atomic` (`files.rs:52`) legt den Ordner an, schreibt `.<Name>.visutex-tmp` im selben
  Ordner und ersetzt über `replace_with` (`files.rs:84`): `rename`, sonst `copy` + Löschen (für Netz-/Sync-Ordner und
  umgeleitete App-Daten). Die Zwischendatei wird **nicht** per `sync_all` gesichert; der Kopierweg ist nicht atomar.
- **Projektdateien**: `write_assets` (`files.rs:94`) schreibt eingebettete Bilder nur, wenn sie fehlen;
  `copy_project_files` (`files.rs:121`) kopiert nur bei gleichem oder fehlendem Ziel und bricht bei **abweichendem
  Inhalt** am Ziel ab. Pfade laufen über `is_safe_relative_path` (`core/settings.rs:216`: kein `/` am Anfang, kein
  Laufwerk, kein `..`, keine TeX-Sonderzeichen `{}\%#$&~^`); unzulässige Pfade werden **stillschweigend übersprungen**
  (`files.rs:96-98`, `131-133`).
- **Ressourcenerkennung**: `referenced_resources` (`files.rs:198`) sucht Befehle `includegraphics`, `bibliography`,
  `addbibresource`, `input`, `include`, `usepackage`, `RequirePackage`, `documentclass`, `bibliographystyle`;
  `resolve_graphic`/`find_resource` ergänzen Endungen und `\graphicspath` (`files.rs:312`, `332`).

### 4.2 Öffnen und Speichern (lib.rs)

- `load_project` (`lib.rs:1203`) unterscheidet drei Fälle: **Container** (ZIP, Erkennung an den Magic-Bytes
  `PK\x03\x04`, `container.rs:39`) → Entpacken nach `<app_local_data_dir>/projekte/<Schlüssel>/dateien`; **`.tex`** →
  Ordner der Datei als Projektordner, `core::includes::expand` liest `\input`/`\include` ein, danach Import;
  **sonstige Dateien** → altes JSON-Projekt. `finish_opened` (`lib.rs:1128`) schreibt eingebettete Bilder, gibt den
  Ordner für das Asset-Protokoll frei und meldet fehlende Dateien.
- `new_project` (`lib.rs:1156`) legt einen temporären Ordner `<app_cache_dir>/ungespeichert/projekt-<ms>` an und räumt dabei
  Ordner `projekt-*` älter als 14 Tage weg (`lib.rs:183-215`).
- `save_project` (`lib.rs:1290`): Kommt `latex` mit, wird ein **Container** geschrieben (`lib.rs:1324-1387`): Verlauf
  bei „Speichern unter“ übernehmen (`history::copy_store`), Ressourcenliste bestimmen, `history::snapshot`, dann
  `container::write`. Ein Fehler beim Anlegen der Version bricht das Speichern nicht ab (`version_error`). Ohne `latex`
  wird das alte JSON-Format geschrieben (`lib.rs:1388-1397`).
- `export_tex` (`lib.rs:1413`) schreibt das Hauptdokument, kopiert Ressourcen und Add-on-TeX-Dateien (nur wenn das Ziel
  fehlt), liefert eigene Dateien von VisuTeX (`core::support`) und schreibt per `core::includes::split` eingebundene
  Teildateien nur bei geänderten Inhalten zurück.

### 4.3 Projektdatei als ZIP (container.rs)

Aufbau (`container.rs:6-12`): `<Name>.tex`, `LIESMICH.txt`, `visutex/projekt.json`, Projektdateien an ihren relativen
Pfaden, optional `visutex/versionen/…`.

- **Schreiben** (`container.rs:72-163`): in `.~<Name>.tmp` neben dem Ziel, Reihenfolge Hauptdokument → LIESMICH →
  `projekt.json` → Projektdateien → Verlauf; Deflate, bereits komprimierte Endungen (`png`, `jpg`, `pdf`, `zip` …)
  nur „stored“ (`container.rs:47-54`); danach `sync_all` und Ersetzen über `files::replace_with`. Pfade `visutex/…`
  und der Hauptdokumentname werden bei den Projektdateien ausgelassen. Alle Dateien werden vollständig in den
  Speicher gelesen.
- **Entpacken** (`container.rs:167-223`): Grenzen `MAX_ENTRIES = 50 000` und `MAX_TOTAL = 2 GiB` (aus
  `entry.size()` summiert, `container.rs:24-25`, `209-212`). Jeder Pfad muss aus `Component::Normal` bestehen (Schutz
  vor Zip-Slip). Vorher werden `dateien/` und – nur wenn der Container einen Verlauf enthält – `versionen/` **gelöscht**
  (`reset_dir`, `container.rs:184-187`, `271`); Dateien in `visutex/` außer `versionen/` werden nicht entpackt.
- **Kopien**: `copy_filtered` (`container.rs:227`) kopiert Einträge roh (`raw_copy_file`) und lässt Verlauf bzw. alle
  VisuTeX-Daten weg. Die Zieldatei wird dabei **direkt** angelegt, nicht über eine Zwischendatei; `export_latex_zip`
  nutzt dafür selbst `.~<Name>.tmp.zip` (`lib.rs:601-621`), `project_copy` mit eigenem Ziel nicht (`lib.rs:579`).
- **Arbeitsordner** (`container::work_dir`, `container.rs:302`): `<app_local_data_dir>/projekte/<path_key>`, wobei
  `path_key` die ersten 8 Bytes (16 Hexzeichen) des SHA-256 des Pfads sind, unter Windows kleingeschrieben
  (`history.rs:54-64`). Der Name des Hauptdokuments ersetzt TeX-kritische Zeichen durch `_` (`container.rs:281`).

### 4.4 Versionsverlauf (history.rs)

- **Ablageorte** (`version_dir`, `lib.rs:438-460`): Projektdatei → `<Arbeitsordner>/versionen`; `.tex` → `location`
  `app` (`<app_local_data_dir>/versionen/<path_key>`), `beside` (`.visutex-versionen/<Name>` neben dem Dokument) oder
  `custom` (`<dir>/<Name>-<path_key>`). Ohne Pfad: Fehler „erst nach dem Speichern“.
- **Inhalt**: `index.json` (`Index { document, versions }`), je Version `<id>.txt` (id = Zeitstempel in ms, nur Ziffern,
  `history.rs:79-84`), Projektdateien inhaltsadressiert in `dateien/<sha256>` (`history.rs:86-91`).
- **`snapshot`** (`history.rs:191`): liest alle Projektdateien, hasht sie, vergleicht mit der letzten Version; bei
  unverändertem Stand passiert nichts (mit Namen wird die letzte Version benannt). Reihenfolge: erst Inhalte, dann
  `<id>.txt`, dann Index, dann Aufräumen (`collect_garbage`, `history.rs:285`) – ein Absturz hinterlässt höchstens
  verwaiste Dateien.
- **Aufbewahrung** (`prune`, `history.rs:261`): benannte immer; automatische der letzten 24 Stunden bis `MAX_RECENT = 200`;
  davor je UTC-Tag die neueste.
- **Beschädigter Index**: `load_index` (`history.rs:94`) baut ihn aus den `*.txt` neu auf – Namen und Dateizuordnungen
  gehen dabei verloren (`name` leer, `files` leer).
- **Wiederherstellen**: `restore_files` (`history.rs:314`) schreibt nur fehlende oder abweichende Dateien zurück. Den
  LaTeX-Text der Version liefert `history_read`; das Einsetzen ins Dokument macht die Oberfläche.
- **Wiederherstellung nach Absturz** liegt **nicht** in Rust: Die Oberfläche sichert den Zustand in
  `localStorage` unter `visutex-recovery` (`src/App.tsx:128`, `226`, `1502`ff.). Rust liefert dafür nur den
  temporären Ordner `ungespeichert/projekt-…` (4.2).

## 5. Add-ons, Updates, Systemprüfung, Zotero, Teilen

### 5.1 Add-ons (addons.rs, core/addon.rs)

- **Speicherorte** (`addon_dirs`, `lib.rs:138`): Nutzer-Add-ons `<app_data_dir>/addons/<id>/addon.json`; mitgelieferte
  schreibgeschützt im entpackten Cache (`embedded::addons`) bzw. `resources/addons`. Aktivierung steht in
  `<app_data_dir>/addons/addons-state.json` (`addons.rs:20`, `94-100`): Nutzer-Add-ons sind standardmäßig **an**
  (Liste `disabled`), mitgelieferte standardmäßig **aus** (Liste `enabled`). Gleiche ID: das Nutzer-Add-on gewinnt
  (`addons.rs:144`).
- **Manifest** (`core/addon.rs:57-71`): `id`, `name`, `version`, `author`, `description`, `texFiles`, `preamble`,
  `snippets`, `ribbon`, `templates`, `icon`. Kein ausführbarer Code. Prüfungen: ID `a-z0-9-_`, 1–64 Zeichen;
  TeX-Dateien nur mit Endungen aus `TEX_EXTENSIONS` (`core/addon.rs:12`) und sicherem relativem Pfad; höchstens 100
  Präambelzeilen à 1000 Zeichen ohne `\write18`, `\openout`, `\documentclass`, `\begin{document}`; Snippets bis
  20 000 Zeichen; SVG-Symbole bis 64 KB ohne `<script`, `javascript:`, Ereignis-Attribute und externe Verweise
  (`core/addon.rs:88-148`).
- **Installieren** (`addons.rs:263`): Ordner, `addon.json` oder ZIP/`.vtxaddon`. ZIP → Zwischenordner
  `<Add-on-Ordner>/.installation-<pid>`, Prüfung, dann Umbenennen (Kopieren als Rückfall), ein vorhandenes Add-on mit
  gleicher ID wird vorher gelöscht (`addons.rs:352-373`). Entpacken wie beim Container: nur `Component::Normal`,
  Gesamtgröße `MAX_ZIP_SIZE = 200 MB` aus `entry.size()` (`addons.rs:21`, `593-596`); `addon.json` im Wurzelordner oder
  genau einem Unterordner. Liegt der Ordner schon im Add-on-Ordner, wird nur geprüft (`addons.rs:336`).
- **Vorprüfung** (`inspect`, `addons.rs:271`): entpackt nach `<temp>/visutex-addon-vorschau-<pid>`, liefert
  `AddonPreview` (Manifest, Symbole, Dateizahl, Größe, installierte Version) für die Sicherheitsabfrage der Oberfläche.
- **Erstellen/Exportieren**: `save_custom` (`addons.rs:377`) prüft alles vor dem Schreiben und räumt bei Fehlern auf;
  `export_zip` (`addons.rs:441`) packt unter `<id>/…` ohne versteckte Dateien.
- **Wirkung**: `preamble()` → Export, TikZ-Vorschau; `search_paths()` → Tectonic (`extra_search_paths`);
  `tex_files()` → `.tex`-Export (werden mitkopiert); Vorlagen → `templates_list`/`new_project`.
- **Kosten**: Jeder Aufruf von `list()` liest alle Manifeste und lädt alle SVG-Symbole (`scan`, `addons.rs:126-159`,
  `load_icons`); `enabled()`, `preamble()` und `search_paths()` gehen über `list()`.

### 5.2 Updates (updates.rs)

1. **Prüfen** (`check`, `updates.rs:198`): `GET api.github.com/repos/Lama072004/VisuTEX/releases?per_page=30`,
   Entwürfe werden übergangen, höchste Version nach SemVer mit Vorabstufen (`alpha < beta < rc < final`,
   `updates.rs:58-127`). `current_version()` ist `VISUTEX_VERSION` (zur Bauzeit, von der CI aus dem Tag gesetzt) oder die
   Version aus `Cargo.toml` (`updates.rs:25`).
2. **Passende Datei** (`pick_asset`, `updates.rs:141`) nach `setup::install_kind()` (`setup.rs:162`): `nsis` →
   `*-setup.exe`, `msi` → `*.msi`, `appimage` → `*.appimage`, `package` (deb/rpm) → keine, sonst Windows
   `*_windows_x64.exe` oder `*-portable.zip`.
3. **Installieren** (`install`, `updates.rs:279`): URL muss mit `https://github.com/` oder
   `https://objects.githubusercontent.com/` beginnen (im Testmodus auch `http://127.0.0.1:`, `updates.rs:190-195`);
   Download in `<app_cache_dir>/update/update.download` in 64-KB-Blöcken mit laufender SHA-256 und Fortschritt
   (Ereignis `update-progress`, höchstens etwa je 1 MB, `lib.rs:739`); Größenvergleich; `digest_matches`
   (`updates.rs:427`): `sha256:<hex>` wird verglichen, leere Angabe lässt nur die Größenprüfung zu, ein anderes
   Verfahren gilt als bestanden.
4. **Ersetzen**: Setup.exe/MSI → Datei nach `VisuTeX-Setup.exe`/`VisuTeX-Update.msi`, ein verstecktes PowerShell-Skript
   wartet auf das Beenden, führt `/S /UPDATE` bzw. `msiexec /i … /passive /norestart` (mit `-Verb RunAs`) aus und
   startet VisuTeX neu, falls es nicht läuft (`updates.rs:365-415`); die App beendet sich nach 400 ms
   (`lib.rs:752-758`). Einzelne EXE/ZIP → `<exe>.neu` ablegen, `setup::replace_file` (`setup.rs:314`: alte Datei als
   `.old` beiseite, neue umbenennen), `restart_into` startet die neue Datei (`lib.rs:657`). Reste räumt
   `setup::cleanup_leftovers` beim nächsten Start auf.
5. **Testmodus** nur in Debug-Builds: `VISUTEX_UPDATE_FEED`, `VISUTEX_SETUP_SANDBOX` (siehe ENTWICKLUNG).

### 5.3 Einrichtung (setup.rs)

- `status` (`setup.rs:220`) entscheidet über `show_setup`: nicht in Debug-Builds (ohne `VISUTEX_SETUP`), nicht bei
  Paket-/MSI-/NSIS-Installation (`is_packaged`, `setup.rs:148`), nicht bei `--uninstall`, nicht bei gemerkter
  Entscheidung „portable“, und bei „installiert“ nur, wenn eine andere EXE läuft. Zustand: `<app_data_dir>/einrichtung.json`
  (`SetupState`, `setup.rs:55-67`), geschrieben mit `std::fs::write` (nicht atomar, `setup.rs:216`).
- `install_kind` (`setup.rs:162`): `appimage` (Umgebungsvariable `APPIMAGE`), `nsis` (`uninstall.exe` neben der EXE),
  `msi`/`package` (Pfad unter `Program Files` bzw. `/usr`, `/opt`), sonst `exe`.
- Windows: Verknüpfungen und Ordnerpfade über PowerShell (`WScript.Shell`, `setup.rs:569-600`), Autostart
  `HKCU\…\Run`, „Apps“-Eintrag unter eigenem Schlüsselnamen `com.mathias-lampert.visutex` (damit NSIS und eigene
  Einrichtung sich nicht überschreiben, `setup.rs:641-648`), Dateitypen per `reg.exe`, anschließend
  `SHChangeNotify`. Linux: `.desktop`-Dateien (Anwendungen, Desktop, `~/.config/autostart`), MIME-XML in
  `~/.local/share/mime`. Für macOS gibt es keine eigene Einrichtung; dort laufen dieselben Nicht-Windows-Zweige.
- Deinstallieren (`setup.rs:407`): Integration entfernen, `<app_cache_dir>/mitgeliefert` löschen (außer im Testmodus),
  Zustandsdatei löschen, nach dem Beenden nur die eigenen Programmdateien (`program_files`) und den Ordner nur, wenn er
  leer ist.

### 5.4 Systemprüfung (system.rs)

`system::run` (`system.rs:85`) liefert `CheckItem`s mit `status` (`ok|warning|error|info`) und optionaler `action`
(`choose-bundle`, `choose-package-dir`, `enable-online`): Engine (fester Text „Tectonic 0.17“), Bundle (ZIP öffnen,
Dateien zählen, Digest lesen), Nachladen (Schreibtest im Paketordner), Zwischenspeicher, App-Daten, Schriften,
WebView-Version (`tauri::webview_version`), Zotero. `writable` (`system.rs:47`) legt den Ordner an und schreibt
`.visutex-schreibtest`.

### 5.5 Zotero und Literatur (zotero.rs, references.rs)

- Verbindung: `http://127.0.0.1:23119` (`zotero.rs:15`), `reqwest::blocking` mit `no_proxy()`, Verbindungs-Timeout 2 s,
  Gesamt 15 s (`zotero.rs:39-46`), Kopfzeile `Zotero-Allowed-Request: 1` bei GET.
- `status` (`zotero.rs:89`): `/connector/ping`; Better BibTeX über `/better-bibtex/cayw?probe=true` (Antwort `ready`);
  lokale API über `/api/users/0/items/top?limit=1`.
- `search` (`zotero.rs:152`) ruft **jedes Mal** `status()` auf (`zotero.rs:157`). Better BibTeX: JSON-RPC `item.search`
  (höchstens 50 Treffer), sonst lokale API (`limit=30`, Anhänge/Notizen/Annotationen werden gefiltert).
  `bibtex` (`zotero.rs:252`) nutzt `item.export` bzw. `format=bibtex`; bei der lokalen API müssen die Schlüssel
  alphanumerisch sein (`zotero.rs:271-275`).
- Übernahme in die `.bib`: `zotero_import` → `merge_into_bib` (`lib.rs:1621`), das nur schreibt, wenn Einträge neu sind;
  `bib_path` (`lib.rs:1590`) verlangt sicheren relativen Pfad und Endung `.bib`.
- DOI/ISBN (`references::lookup`, `references.rs:43`): `https://doi.org/<doi>` mit `Accept: application/x-bibtex` bzw.
  `openlibrary.org/api/books`; nur auf Knopfdruck; Ergebnis ist ein Vorschlag, geschrieben wird erst durch
  `add_bib_entries`.

### 5.6 Teilen (share.rs)

Geteilt wird immer die gespeicherte Datei (`checked`, `share.rs:13`). Windows: `IDataTransferManagerInterop`
(`ShowShareUIForWindow`) im Hauptthread per `run_on_main_thread`, Antwort mit 20-s-Timeout (`share.rs:96-107`);
frühere Handler werden abgemeldet (`share.rs:52-56`). Linux: `xdg-email --attach <Datei>` (`share.rs:111`). Eine
temporäre Kopie ohne Verlauf entsteht vorher über `project_copy` in `<app_cache_dir>/teilen` (`lib.rs:561-579`).

### 5.7 Sonstiges: Bilder und Schriften

- `images.rs`: Ablage unter `Abbildungen/`; Namen werden bereinigt (`sanitize_stem`, `images.rs:25`: Umlaute → `ae` usw.,
  höchstens 60 Zeichen), gleicher Inhalt wird wiederverwendet, sonst Zähler-Suffix (`images.rs:58-82`). PNG, JPEG, PDF
  direkt; GIF/WebP/BMP/TIFF → PNG; SVG → PDF über `svg2pdf` (mit Systemschriften, `images.rs:103-114`); EPS abgelehnt.
- `fonts.rs`: Fontconfig-Datei unter Linux aus `/etc/fonts/fonts.conf`, sonst eigene `fonts.conf` mit Systemordnern
  und Cache unter `<lokaler Cache-Ordner>/VisuTeX` (`fonts.rs:49-109`).

## 6. Konfiguration und Sicherheit (Ist-Zustand)

### 6.1 Fenster, CSP, Asset-Protokoll (`tauri.conf.json`)

| Einstellung | Wert | Zeile |
|---|---|---|
| Fenster | ein Fenster 1400 × 900, Mindestgröße 900 × 600, `dragDropEnabled: false` | 13-21 |
| `app.security.csp` | `null` (**keine** Content-Security-Policy) | 24 |
| `assetProtocol` | `enable: true`, `scope: []` (leer) | 25-27 |
| Kennung | `com.mathias-lampert.visutex` | 5 |
| Windows-WebView2 | `offlineInstaller`, still | 73 |
| NSIS | `installMode: both`, 8 Sprachen, Sprachauswahl an | 74-79 |
| Linux deb/rpm | Abhängigkeiten `libwebkit2gtk-4.1-0`/`webkit2gtk4.1`, GTK3, Fontconfig; MIME-XML | 80-92 |
| `bundle.resources` | nur `LICENSE`, `THIRD_PARTY_NOTICES.md`, `licenses/GPL-2.0.txt` (nach `licenses/`) | 37-41 |

Das Asset-Protokoll (`protocol-asset`-Feature, `Cargo.toml:45`) beginnt mit leerem Geltungsbereich; Rust erweitert ihn
zur Laufzeit mit `app.asset_protocol_scope().allow_directory(root, true)` (rekursiv, `lib.rs:179-181`), und zwar
- beim Öffnen/Speichern (`finish_opened` `lib.rs:1137`, `save_project` `lib.rs:1378`/`1397`, `export_tex` `lib.rs:1471`),
- für temporäre Projektordner (`new_temp_root`, `lib.rs:213`),
- für Unterordner, in denen `resolve_image` ein Bild gefunden hat, sofern sie im Projektordner liegen (`lib.rs:1098-1103`),
- auf Zuruf der Oberfläche über `allow_project_dir` (`lib.rs:1566`).

Die Oberfläche macht daraus URLs mit `convertFileSrc` (`src/api.ts:424`, `432`). Freigaben werden während der Sitzung
nie zurückgenommen.

### 6.2 Capabilities

`capabilities/default.json` (eine Datei, Fenster `main`): `core:default`, `core:window:allow-set-title`,
`core:window:allow-destroy`, `opener:default`, `dialog:default`. Es gibt **kein** `fs`-, `shell`- oder `http`-Plugin;
Dateizugriffe laufen ausschließlich über die eigenen Befehle (Kopfkommentar `files.rs:1-2`: das fs-Plugin blockierte
Speichern/Kopieren außerhalb des Dialogpfads). Die Oberfläche nutzt die Plugins `dialog` (Datei-Dialoge) und `opener`
(`revealItemInDir`, `openUrl`). Die eigenen Befehle sind **nicht** einzeln in Capabilities aufgeführt (App-Befehle ohne
Plugin-Präfix sind in Tauri 2 standardmäßig erlaubt).

### 6.3 Netzwerk: erlaubte Ziele

Rust öffnet nur diese Verbindungen; alle laufen im `reqwest`-Blocking-Client mit `rustls`:

| Zweck | Ziel | Auslöser | Datei |
|---|---|---|---|
| Update-Suche | `api.github.com/repos/Lama072004/VisuTEX/releases` | Start (nicht im Dev-Modus) bzw. Nutzer | `updates.rs:198` |
| Update-Download | `github.com/…`, `objects.githubusercontent.com/…` | Nutzer | `updates.rs:190` |
| DOI | `doi.org` | Nutzer | `references.rs:48` |
| ISBN | `openlibrary.org` | Nutzer | `references.rs:70` |
| Zotero | `127.0.0.1:23119` | Nutzer/Systemprüfung | `zotero.rs:15` |
| TeX-Pakete | Tectonic-Standard-Bundle (Adresse aus der Tectonic-Konfiguration) | nur bei erlaubtem Nachladen | `texbundle.rs:161` |

Zur Laufzeit gibt es keine CDN-Zugriffe. Für Pfad- und Größenprüfungen gilt:

| Stelle | Prüfung | Datei:Zeile |
|---|---|---|
| ZIP-Container beim Öffnen | nur `Component::Normal`, 50 000 Einträge, 2 GiB deklarierte Gesamtgröße | `container.rs:24-25`, `172`, `202-212` |
| Add-on-ZIP | nur `Component::Normal`, 200 MB deklarierte Gesamtgröße | `addons.rs:21`, `586-596` |
| Add-on-Manifest/Symbole | siehe 5.1 | `core/addon.rs` |
| Relative Projektpfade | `is_safe_relative_path` | `core/settings.rs:216` |
| Versionskennung/Blob | nur Ziffern / 64 Hexzeichen | `history.rs:79-91` |
| Eingebettete Dateien | kein leeres Segment, kein `..` | `embedded.rs:94-98` |
| `.bib`-Pfad | sicher + Endung `.bib` | `lib.rs:1590` |
| TikZ-Eingabe | höchstens 100 000 Zeichen | `lib.rs:1013` |
| Update-Download | Host-Präfix, Größe, SHA-256 | `updates.rs:190`, `315-325` |
| TeX-Engine | kein Shell-Escape; Add-on-Präambel ohne `\write18`/`\openout` | `compile.rs:262`, `core/addon.rs:202` |

Die Befehle selbst prüfen **absolute** Pfade von der Oberfläche nicht gegen eine Liste (z. B. `read_text_file`
`lib.rs:1561`, `save_pdf` `lib.rs:995`, `export_tex` `lib.rs:1413`); das Vertrauensmodell ist: Die Oberfläche ist
eigener Code und die Pfade stammen aus den Dialogen.

## 7. Bau und Release

### 7.1 Cargo und Build-Skript

- **Pakete** (`Cargo.toml`): Bibliothek `visutex_lib` (`staticlib`, `cdylib`, `rlib`, `Cargo.toml:14-19`), Programm
  `visutex` (`default-run`), zwei Entwickler-Programme hinter `required-features = ["dev-tools"]`
  (`Cargo.toml:26-35`); das Feature `dev-tools` ist leer und schaltet nur diese beiden Programme frei (`Cargo.toml:37-39`).
- **Wichtige Abhängigkeiten**: `tauri 2` (Feature `protocol-asset`), `tectonic 0.17`, `tectonic_bundles 0.4`
  (ohne Standardfeatures), `hayro`/`hayro-svg 0.8`, `zip 8` (nur `deflate`), `reqwest 0.13` (blocking, rustls),
  `svg2pdf`, `image` (png, jpeg, gif, webp, bmp, tiff), unter Windows `windows 0.61` für das Teilen-Fenster.
- **Profile**: Release mit `lto = true`, `codegen-units = 1`, `opt-level = 3`, `panic = "abort"`, `strip = true`
  (`Cargo.toml:97-102`); in Debug werden Abhängigkeiten mit `opt-level = 2` gebaut (`Cargo.toml:93-94`).
- **`build.rs`**: (1) `embed_tex_bundle` (`build.rs:15`) bindet `resources/tex-bundle.zip` per Assembler-`.incbin`
  ein (statt `include_bytes!`, das bei LTO den Build stark verlängerte); Abschnitt je Zielsystem (`.rdata`, `__TEXT,__const`,
  `.rodata`). (2) `list_embedded_addons` (`build.rs:50`) erzeugt die Liste der Add-on-Dateien mit `include_bytes!`.
  (3) `link_vcpkg_statically_on_linux` (`build.rs:95`) bindet unter Linux die statischen vcpkg-Bibliotheken (graphite2,
  fontconfig, freetype, expat, uuid, png16, bz2, brotli, ICU) ausdrücklich ein, damit nicht die Systemversionen von
  WebKitGTK gewählt werden; reagiert auf `VISUTEX_VERSION`, `VCPKG_ROOT`, `VCPKGRS_TRIPLET`, `CARGO_TARGET_DIR`,
  `TECTONIC_DEP_BACKEND`. (4) `tauri_build::build()`.
- **vcpkg** (`Cargo.toml:109-120`): feste Revision, statische Triplets für Windows (x64/arm64), Linux und macOS.

### 7.2 Dev-Tools-Programme (`src/bin/`)

| Programm | Datei | Was | Ausgabe |
|---|---|---|---|
| `build-tex-bundle` | `bin/build_tex_bundle.rs:767` | kompiliert Abdeckungsdokumente (Vorlagen, Sprachen, Skizzen, Folien, Literaturstile) mit dem Tectonic-Standard-Bundle, zeichnet über einen `Recording`-Bundle-Wrapper jede gelesene Datei auf (`bin/build_tex_bundle.rs:22-41`), ergänzt Verwandtes und schreibt ein flaches ZIP mit `SHA256SUM` (`:901`) | `resources/tex-bundle.zip` (oder Pfad als Argument); Arbeitsordner `<temp>/visutex-bundle-build` |
| `build-sketch-symbols` | `bin/build_sketch_symbols.rs:55` | kompiliert jeden Eintrag aus `core::sketch_catalog` mit dem **mitgelieferten** Bundle (offline), je Eintrag eine Seite, sortiert Fehlerhafte aus, rastert nur zum Zuschneiden, speichert SVG und liest Anschlüsse aus dem Log | `resources/sketch-symbols.json` (≈ 0,5 MB, per `include_str!` in `lib.rs:765` eingebettet) |

Beide Programme sind Teil desselben Cargo-Pakets und nutzen `visutex_lib` (`compile`, `texbundle`, `core::export`).
Reihenfolge nach einem Bundle-Neubau: erst Bundle, dann Symbole. `build_tex_bundle.rs` verwendet `unwrap()` (reines
Entwicklerwerkzeug).

### 7.3 Skripte (`scripts/`)

| Skript | Zweck |
|---|---|
| `setup.mjs` | Einrichtungsassistent (`npm run setup`/`doctor`; `--check`, `--yes`); prüft Werkzeuge, vcpkg-Triplet je Betriebssystem/CPU, schreibt Rechnerspezifisches in `src-tauri/.cargo/config.toml` |
| `portable.mjs` | `VisuTeX-portable/` (EXE + `licenses/`); `--target`, `--zip`, `--exe` (Datei `VisuTeX_<Version>_windows_x64.exe`, die die Update-Suche lädt); Version aus `VISUTEX_VERSION`, sonst `package.json` |
| `check-latex-engines.sh` | exportiertes Dokument mit pdfLaTeX, XeLaTeX, LuaLaTeX (inkl. BibTeX) |
| `i18n-check.mjs`, `i18n-keys.mjs` | Übersetzungen prüfen bzw. exportieren/importieren |
| `screenshots.mjs` | Screenshots über WebView2-Remote-Debugging (siehe ENTWICKLUNG) |

### 7.4 CI-Workflow (`.github/workflows/build.yml`)

Auslöser: `push`, `pull_request`, `workflow_dispatch` (`build.yml:16-20`). Vier Jobs:

1. **`build`** (`build.yml:22`): Matrix `windows-latest` (`x86_64-pc-windows-msvc`) und `ubuntu-22.04`
   (`x86_64-unknown-linux-gnu`, ältestes unterstütztes System), `fail-fast: false`, Shell `bash`. Schritte: Linux-Pakete,
   Node 22, Rust stable mit `rustfmt`, Rust- und vcpkg-Cache, `cargo vcpkg build` (Reste ohne `.git` werden entfernt),
   `VISUTEX_VERSION` aus dem Tag `v…` (`build.yml:98-100`), `npm ci`/`npm test`/`npm run build`, `cargo fmt --check`,
   `cargo test --lib`, `--test core_roundtrip`, `--test foreign_documents`,
   `--test compile_pipeline -- --ignored --nocapture --test-threads=1` (`build.yml:108-115`), Volltest-Dokument als
   Artefakt (Linux), dann `npx tauri build --target …` (`build.yml:125`), unter Windows zusätzlich
   `portable.mjs --zip --exe`.
2. **`latex-engines`**: Container `texlive/texlive:latest`, ruft `check-latex-engines.sh` für `doc` und `doc-de`.
3. **`linux-distributionen`**: installiert das Paket in Ubuntu 22.04/24.04, Debian 12, Linux Mint 22 (deb), Fedora 40
   (rpm), Arch (PKGBUILD aus der deb, `packaging/arch/PKGBUILD`) und openSUSE Tumbleweed (AppImage); prüft `ldd` auf
   fehlende Bibliotheken und eine Programmgröße über 100 MB (eingebettetes Bundle).
4. **`release`** (`build.yml:252`): nur bei Tags `v…` und wenn alle drei vorigen Jobs grün sind; sammelt `*.deb`, `*.rpm`,
   `*.AppImage`, `*-setup.exe`, `*.msi`, `*-portable.zip`, `*_windows_x64.exe` und legt mit `softprops/action-gh-release`
   einen **Entwurf** an; Vorabversion bei `alpha`/`beta`/`rc` im Tag (`build.yml:271-272`).

### 7.5 Pakete je Plattform

| Plattform | Pakete | Erzeugt von |
|---|---|---|
| Windows | NSIS-Setup (`*-setup.exe`), MSI, portable ZIP, einzelne EXE | `tauri build` (Ziele `all`, `tauri.conf.json:33`), `portable.mjs` |
| Linux | `.deb`, `.rpm`, `.AppImage` | `tauri build`; Arch über `packaging/arch/PKGBUILD` (in der CI aus der deb gebaut) |
| macOS | Konfiguration vorhanden (`minimumSystemVersion 12.0`, vcpkg-Triplets), kein CI-Job, keine Einrichtung, kein Teilen | – |

Lokal: `npm run exe` (`tauri build --no-bundle`), `portable`, `installer` (nur NSIS), `installer:alle` (`package.json:19-23`).
Linux-Pakete entstehen laut ENTWICKLUNG.md nicht lokal.

## 8. Bekannte Schwächen

Nur Beobachtungen aus dem gelesenen Code; keine davon wurde durch einen Lauf bestätigt.

**Kompilieren und Vorschau**

1. Eine globale Sperre für alle Engine-Läufe (`compile.rs:18`, `223`): Block-Vorschauen und TikZ-Vorschauen warten auf
   ein laufendes Dokument-Kompilieren und umgekehrt. Kein Abbruch, kein Zeitlimit; wartende Befehle belegen
   Blocking-Threads.
2. `open_bundle` öffnet das ZIP bei jedem Lauf neu (`texbundle.rs:192`); `bundle_info` zählt alle Dateien bei jedem
   `app_info` (`texbundle.rs:219`), `system::run` ebenfalls (`system.rs:98-101`).
3. `render_blocks` kürzt still auf 80 Blöcke (`preview.rs:191`); die Antwortliste ist dann kürzer als die Anfrage.
4. Bei einem gescheiterten Gesamtlauf werden alle Blöcke einzeln kompiliert (`preview.rs:197-209`): bis zu 80
   Engine-Läufe nacheinander unter der Sperre.
5. Fester Temp-Name `visutex-tex` (`compile.rs:240`) ohne Prozessbezug; `visutex-folien` hat seit F41 einen Unterordner je
   Fenster. Mit Single-Instance gibt es normalerweise nur einen Prozess; nur wo es abgeschaltet ist (Debug, kaputtes D-Bus)
   teilen sich zwei Prozesse `visutex-tex`.
6. `compile_document` bekommt die eingebetteten Bilder bei jedem Aufruf als `assets` (Base64) mitgeschickt (`lib.rs:875`).
7. `pdf.rs:1-3` beschreibt das Modul noch als PNG-Vorschau; produktiv ist der SVG-Weg (`render_pdf_page_svg`,
   `lib.rs:985`). `render_pdf_page` (`lib.rs:972`) bleibt als Rückfall.
8. Release-Profil mit `panic = "abort"` (`Cargo.toml:101`): jeder Panic in einem Worker beendet die App; die
   Vergiftungsbehandlung des `ENGINE_LOCK` (`compile.rs:224-226`) und „Interner Fehler“ (`lib.rs:74`) greifen dort
   nicht.

**Dateien und Speichern**

9. Kodierung: nur UTF-8 oder Latin-1 beim Lesen (`files.rs:35-43`), immer UTF-8 beim Schreiben (`files.rs:48`).
   UTF-16 und Windows-1252-Sonderzeichen werden falsch gelesen; das Speichern einer Latin-1-Datei ändert die Kodierung.
10. `write_bytes_atomic` sichert die Zwischendatei nicht mit `sync_all` (`files.rs:66`) und nutzt einen festen
    Namen `.<Name>.visutex-tmp` (`files.rs:65`); der Kopierrückfall in `replace_with` ist nicht atomar (`files.rs:88`).
    Der Container-Weg hat `sync_all` (`container.rs:160`).
11. `copy_filtered` schreibt das Ziel direkt (`container.rs:241`); bricht es ab, bleibt eine halbe Datei, wenn das Ziel
    eine vorhandene Datei war (`project_copy` mit eigenem Ziel, `lib.rs:579`).
12. `container::extract` löscht den Arbeitsordner `dateien/` **vor** dem Entpacken (`container.rs:184`); scheitert das
    Entpacken, ist der Arbeitsordner leer oder halb gefüllt (die Projektdatei bleibt unverändert).
13. Die Entpackgrenzen summieren `entry.size()`, also die vom Archiv **angegebene** Größe (`container.rs:209`,
    `addons.rs:593`); eine einzelne Datei hat keine eigene Obergrenze.
14. `is_safe_relative_path` lässt Pfade mit `~`, `&`, `%`, `#`, `$` nicht zu (`core/settings.rs:216-227`);
    `write_assets`, `copy_project_files` und die Container-Ressourcenliste überspringen solche Dateien **ohne Meldung**
    (`files.rs:96-98`, `131-133`, `container.rs:130-136`).
15. Beim Speichern in den Container wird jede Projektdatei zweimal vollständig gelesen: für den Verlauf
    (`history.rs:204-208`) und fürs ZIP (`container.rs:137`); der Verlauf hasht außerdem bei jedem Speichern alle Dateien.
16. `images::store` schreibt mit `std::fs::write` (nicht atomar) und prüft/schreibt in zwei Schritten (`images.rs:71-76`).
17. Ein beschädigter `index.json` des Verlaufs wird aus den `*.txt` neu aufgebaut; benannte Versionen verlieren dabei
    ihren Namen und die Dateizuordnung (`history.rs:101-124`).

**Add-ons, Updates, Einrichtung, Zotero**

18. `AddonDirs::list()` liest bei jedem Aufruf alle Manifeste und SVG-Symbole (`addons.rs:126-159`); Export,
    Kompilieren, TikZ- und Block-Vorschau rufen es über `enabled()` auf (`lib.rs:295`, `886`, `1023`, `1071`).
19. Die Präambelprüfung der Add-ons sperrt nur `\write18`, `\openout`, `\documentclass`, `\begin{document}`
    (`core/addon.rs:202-213`); andere Befehle (z. B. `\input` beliebiger Dateien) werden nicht untersucht.
20. `updates::allowed_download` akzeptiert **jede** URL unter `https://github.com/` (`updates.rs:190-193`), nicht nur das
    eigene Repository; der HTTP-Client folgt Weiterleitungen mit der Standardregel, das Ziel wird nicht erneut geprüft
    (`updates.rs:131-138`). `update_install` übernimmt `UpdateAsset` (URL, Größe, Digest) von der Oberfläche
    (`lib.rs:732`). Ohne Digest gilt nur die Größe, ein fremdes Digest-Verfahren gilt als bestanden (`updates.rs:432-433`).
21. `embedded::write_if_changed` vergleicht nur die Dateigröße (`embedded.rs:41`); der Zielordner ist nach
    `CARGO_PKG_VERSION` benannt (`embedded.rs:36`), nicht nach `VISUTEX_VERSION`. Ein Bundle gleicher Größe aus
    einem anderen Build derselben Cargo-Version würde nicht neu entpackt.
22. `zotero::search` führt vor jeder Suche bis zu drei Anfragen aus (`zotero.rs:157`, `89-106`); die Systemprüfung ruft
    `status()` bei jedem Öffnen (`system.rs:248`).
23. `setup::save_state` schreibt `einrichtung.json` nicht atomar (`setup.rs:216`).
24. Update-Skript und Einrichtung nutzen unter Windows PowerShell und `reg.exe` als Unterprozesse (`updates.rs:402`,
    `setup.rs:569`, `629`); ohne PowerShell scheitern Installer-Update und Verknüpfungen.

**Konfiguration und Sicherheit**

25. `csp: null` (`tauri.conf.json:24`): keine Content-Security-Policy im WebView.
26. `allow_project_dir` (`lib.rs:1566-1568`) gibt jeden von der Oberfläche genannten Ordner rekursiv für das
    Asset-Protokoll frei, ohne Prüfung; Freigaben werden nie entzogen (`lib.rs:179-181`). Zusammen mit 25 ist eine
    Skriptausführung im WebView nicht durch Rust-Seite begrenzt.
27. Absolute Pfade von der Oberfläche werden von den Befehlen nicht eingeschränkt (`read_text_file` `lib.rs:1561`,
    `save_pdf` `lib.rs:995`, `export_tex` `lib.rs:1413`, `slides_load` `lib.rs:1495`).
28. Neun Befehle sind `sync` (`lib.rs:261`, `391`, `397`, `403`, `481`, `635`, `641`, `711`, `1566`) und laufen damit
    auf dem Hauptthread; die Diagramm- und Skizzen-Umwandlungen sind dabei die einzigen mit nicht trivialer Rechnung.
29. (erledigt durch F41) Single-Instance und Fenster je Dokument (1.3, 2.0). Offen: Linux-Zweig (D-Bus-Prüfung, `.desktop`)
    nur im CI kompilierbar/prüfbar; `ENGINE_LOCK` bleibt **eine** Sperre für alle Fenster (Kompilieren mehrerer Fenster
    wartet nacheinander).
30. `addons_open_folder` (`lib.rs:1739-1745`) ruft `addon_dirs` (Dateisystem) auf dem Async-Thread statt in `blocking`;
    dasselbe Muster gilt für den Vorlauf vieler Befehle (siehe Ende von Abschnitt 2).
