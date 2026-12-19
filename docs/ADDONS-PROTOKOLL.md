<!--
Format dieser Datei (für den Gleichlauftest mit src-tauri/src/core/addon_protocol.rs):
- Jede Methode aus `METHODS` hat genau eine Überschrift der Form:  ### `methodenname`
  (auch `$/cancelRequest`, `$/log`, `ping`, `initialize` …).
- Jedes Ereignis hat eine Überschrift der Form:  ### `event.name`  (Namen = `EVENT_NAMES` in core/addon.rs, mit Präfix `event.`).
- Jeder Fehlercode steht als Tabellenzeile in Abschnitt 5:  | -32012 | `RevisionConflict` | … |
- Neue Methoden, Ereignisse oder Codes immer in beiden Dateien eintragen (Code und diese Referenz).
-->

# Host-API v1 – Protokoll-Referenz für Add-ons mit Code

Dies ist die vollständige Referenz der Schnittstelle zwischen VisuTeX und einem Add-on mit Code: Nachrichtenformat,
Ablauf, jede Methode mit Parametern, Ergebnis, Fehlern und Beispiel, alle Ereignisse und alle Fehlercodes.
Die Anleitung zum Bauen eines Add-ons steht in [ADDONS-ENTWICKLUNG.md](ADDONS-ENTWICKLUNG.md); wer nur ein Add-on
schreiben will, braucht diese Datei als Nachschlagewerk, nicht zum Durchlesen. Die Wahrheit steht im Code
(`src-tauri/src/core/addon_protocol.rs`, `src-tauri/src/addon_runtime/`); unklare Stellen sind mit **[zu prüfen]**
markiert.

> **Vorabversion.** Die Host-API trägt die Version **1.0**. Bis sie ausdrücklich eingefroren wird, können sich
> Einzelheiten noch ändern. Danach gilt: Neue Methoden, Felder, Ereignisse und Fehlercodes erhöhen nur die Neben-
> version; nichts wird umbenannt, entfernt oder in der Bedeutung geändert (Abschnitt 7).

## Inhalt

1. [Konventionen](#1-konventionen)
2. [Lebenszyklus](#2-lebenszyklus)
3. [Methoden](#3-methoden)
4. [Ereignisse](#4-ereignisse)
5. [Fehlercodes](#5-fehlercodes)
6. [Datenformate](#6-datenformate)
7. [Versionen und Änderungsprotokoll](#7-versionen-und-änderungsprotokoll)

---

## 1. Konventionen

### Transport
- VisuTeX startet das Add-on als **eigenen Prozess** (ohne Shell) und spricht mit ihm über **stdin/stdout**.
- **JSON-RPC 2.0**, **eine Nachricht je Zeile** (NDJSON): ein JSON-Objekt, Zeilenende `\n` (ein `\r` davor wird
  toleriert). Zeilenumbrüche *im* JSON sind verboten (jeder Serialisierer erzeugt einzeilige Ausgabe; `\n` in Texten
  steht als `\\n`). Kodierung UTF-8 ohne BOM (ein BOM am Anfang des Stroms wird toleriert).
- Leere Zeilen werden ignoriert. Höchstlänge einer Zeile: **32 MB** (Add-on → VisuTeX). Wird sie überschritten, gilt
  das Add-on als „flutend“ und wird beendet. Für Zeilen von VisuTeX zum Add-on gilt keine feste Grenze außer den
  Grenzen der einzelnen Methoden **[zu prüfen]**.
- **stdout gehört dem Protokoll.** Zeilen, die kein JSON-Objekt sind (typisch: `print()` zum Debuggen), werden ins
  Add-on-Protokoll geschrieben und ignoriert; nach 100 solchen Zeilen erscheint einmal der Hinweis „Das Add-on
  schreibt Text auf die Standardausgabe …“. Menschenlesbare Ausgaben gehören nach **stderr** (landet im Protokoll)
  oder in `$/log`.
- Batch-Anfragen (JSON-Listen) werden nicht unterstützt (Fehler `-32600`).
- `params` ist immer ein **Objekt** (nie eine Liste); fehlt es oder ist `null`, gilt `{}`. Jede Seite ignoriert
  **unbekannte Felder** in Nachrichten (Pflicht für Add-ons, damit neuere Nebenversionen sie nicht stören).

### Nachrichtenarten
```json
{"jsonrpc":"2.0","id":1,"method":"document.get","params":{"format":"text"}}       // Anfrage
{"jsonrpc":"2.0","id":1,"result":{"revision":4,"mode":"visual","text":"…"}}        // Antwort
{"jsonrpc":"2.0","id":1,"error":{"code":-32014,"message":"…","data":{}}}            // Fehlerantwort
{"jsonrpc":"2.0","method":"event.documentSaved","params":{"window":"main"}}         // Benachrichtigung (ohne id)
```
- **Beide Seiten** senden Anfragen. VisuTeX → Add-on: `initialize`, `shutdown`, `command.execute` (und `ping`);
  Add-on → VisuTeX: alle Host-API-Methoden (Abschnitt 3). Benachrichtigungen werden nie beantwortet.
- `id`: ganze Zahl oder Text (höchstens 256 Zeichen), eindeutig unter den **offenen** Anfragen der jeweiligen Seite.
  VisuTeX benutzt Zahlen; Antworten auf Anfragen von VisuTeX müssen die Zahl unverändert zurückgeben.
- Eine Antwort enthält **entweder** `result` **oder** `error`, nie beides.
- Eine Methode, die es nicht gibt oder die in diese Richtung nicht erlaubt ist: `-32601`. Anfrage statt
  Benachrichtigung (oder umgekehrt): `-32600`. Ungültige Parameter: `-32602` mit Beschreibung. Eine Nachricht ohne
  lesbare `id`, die nicht gelesen werden kann, wird nur protokolliert.
- **Host-API-Anfragen vor `initialized`** werden mit `-32002` abgelehnt (Ausnahmen: `ping`, `$/log`,
  `$/cancelRequest`).

### Fehlerform
`error.code` (ganze Zahl, Abschnitt 5), `error.message` (Klartext für Menschen, in der Sprache der App – **nie
auswerten**), `error.data` (optional, strukturiert, je Fehler dokumentiert). Programme entscheiden nur nach `code`
und `data`.

### Fenster
Methoden, die ein Dokumentfenster brauchen, nehmen optional `window` (Kennung wie `"main"`, `"dok-1"`; aus
`window.list`). Fehlt es, gilt das **aktive Fenster** (das zuletzt fokussierte). Alle Anfragen an Fenster
(`document.*`, `selection.*`, `compile.*`, `project.*`, `ui.notify`, `ui.progress`, Dialoge) können deshalb – zusätzlich
zu den je Methode genannten Fehlern – diese enden:

| Fehler | Wann | `data` |
|---|---|---|
| `NoDocumentWindow` (-32010) | kein Fenster, das genannte `window` unbekannt, Fenster noch nicht bereit | `{"retry": true}` = später nochmal versuchen (Start, Neuladen), `{"retry": false}` = dauerhaft |
| `WindowClosed` (-32011) | das Fenster wurde während der Anfrage geschlossen | – |
| `Timeout` (-32021) | das Fenster antwortet nicht innerhalb von 15 s (Dialoge und `compile.run` mit `wait: true` haben keine Frist) | `{"timeoutMs": 15000}` |
| `Unsupported` (-32023) | im Fenster ist der **Folien-Editor** offen (Dokument-API gibt es nur für Dokumente) | – |
| `Busy` (-32020) | mehr als 64 offene Anfragen dieses Add-ons an Fenster | `{"limit": 64}` |

### Revision und optimistische Sperre
Jedes Fenster führt eine **Revision** (ganze Zahl). Sie steigt bei jeder Änderung am Dokument oder Code, bei jedem
Wechsel der Ansicht und beim Laden; **Änderungen der Auswahl zählen nicht**. Lesende Methoden liefern `revision`.
Ändernde Methoden nehmen optional `revision` entgegen: weicht sie von der aktuellen ab, antwortet VisuTeX mit
`RevisionConflict` (`data.revision` = aktuelle Revision) und ändert **nichts**. Ohne `revision` gilt „letzter
gewinnt“ – bequem, aber riskant, wenn der Nutzer gleichzeitig tippt. Empfohlenes Muster: lesen → ändern mit
`revision` → bei `RevisionConflict` neu lesen und neu entscheiden.

### Änderungen: Undo, Quelltreue, Reihenfolge
- **Jede ändernde Methode ist genau ein Undo-Schritt** (verschmilzt nicht mit Tippen davor oder danach), setzt das
  Dokument auf „geändert“, lässt den geänderten Block kurz aufleuchten und zeigt die Hinweiszeile „*Name* hat das
  Dokument geändert – Strg+Z macht es rückgängig“ (höchstens eine je 3 Sekunden und Add-on).
- **Quelltreue:** Neue oder ersetzte Blöcke entstehen über denselben Import wie beim Öffnen einer Datei (mit den
  Einstellungen, der Präambel und den Abkürzungen des Dokuments). Nicht betroffene Blöcke bleiben **Zeichen für
  Zeichen unverändert**. In der Code-Ansicht wird der Quelltext zeichengenau bearbeitet.
- Eine Änderung wird nur angewandt, wenn die Frist (14 s) noch läuft; ein `Timeout` bedeutet „nichts geändert“.
- Ändernde Anfragen eines Fensters laufen nacheinander.

### Grenzen auf einen Blick
| Grenze | Wert |
|---|---|
| Zeile Add-on → VisuTeX | 32 MB |
| offene Anfragen eines Add-ons an VisuTeX | 64 (darüber `Busy`) |
| offene Anfragen eines Add-ons an Fenster | 64 (darüber `Busy`) |
| Nachrichten je Sekunde | mehr als 10 000 über 5 s hintereinander → Add-on wird als „flutend“ beendet |
| LaTeX je Änderung | 4 MB; höchstens 500 Blöcke je Änderung |
| Treffer `document.find` | Vorgabe 200, höchstens 1000 |
| Datei je `project.read`/`project.write` | 16 MB |
| Einträge `project.list` | Vorgabe 1000, höchstens 5000 (Ordnertiefe 32, höchstens 100 000 durchsuchte Einträge) |
| Hinweis `ui.notify` | 500 Zeichen |
| Dialogtext | 20 000 Zeichen; Titel 120; Knopfbeschriftung 40; höchstens 3 Knöpfe |
| Felder `ui.input` | 20 |
| Statuszeile | Text 40 Zeichen, Tooltip 200; höchstens 3 Einträge und 3 Fortschrittszeilen je Add-on |
| dynamische Befehle | 100 |

---

## 2. Lebenszyklus

```
VisuTeX                                         Add-on
  ── Prozess starten (ohne Shell) ─────────────▶
  ── initialize {apiVersion, app, addon, settings, windows} ──▶
  ◀── result {apiVersion, ready?, commands?} ──   (Frist 10 s)
  ── initialized (Benachrichtigung) ───────────▶
  ◀──▶ Host-API-Anfragen, event.*, command.execute …
  ── shutdown ──────────────────────────────────▶   (Frist 3 s)
  ◀── result null ──────────────────────────────
  ── exit (Benachrichtigung), stdin schließen ──▶   (Frist 2 s, danach Prozessbaum beenden)
```

- **Start:** beim Einschalten von „Code aktiv“ und ca. 2 Sekunden nach dem ersten bereiten Fenster beim Start von
  VisuTeX (`"start": "onActivate"`), oder erst beim ersten Befehl (`"start": "onCommand"`; Ereignisse kommen dann
  erst nach dem ersten Start). Startbefehl, Umgebung und Arbeitsordner: [ADDONS-ENTWICKLUNG.md](ADDONS-ENTWICKLUNG.md).
- **Umgebung:** Das Add-on erbt nur eine feste Auswahl von Umgebungsvariablen (`PATH`, `HOME`/`USERPROFILE`,
  Sprache, Proxy …), nicht die ganze Umgebung. Dazu kommen die `env`-Einträge des Manifests und immer
  `VISUTEX_ADDON_ID`, `VISUTEX_API_VERSION`, `VISUTEX_DATA_DIR`, `VISUTEX_APP_VERSION`, `VISUTEX_LOCALE`.
- **Ein Prozess je Add-on** für die ganze App (nicht je Fenster).
- **Bereit** ist das Add-on, sobald es `initialize` mit einer gültigen `apiVersion` beantwortet hat. Antwortet es
  nicht innerhalb von 10 s, lehnt es den Start ab (Fehlerantwort) oder verlangt es eine neuere API, als VisuTeX bietet,
  gilt der Start als fehlgeschlagen (kein automatischer Neustart).
- **Absturz:** automatischer Neustart nach 1 s, dann 5 s, dann 30 s, höchstens dreimal in 10 Minuten, danach Zustand
  „Fehler“ (im Entwicklermodus nie automatisch). Beendet sich das Add-on mit Code 0 ohne `shutdown`, gilt es als
  absichtlich beendet (kein Neustart). Ein Add-on, das stdin 10 s lang nicht liest, gilt als hängend und wird beendet.
- **Beenden:** `shutdown` (Antwort `null`), dann `exit` und Schließen von stdin; reagiert das Add-on nicht,
  beendet VisuTeX den ganzen Prozessbaum. Beim Beenden der App passiert das für alle Add-ons parallel (insgesamt
  höchstens ca. 3 s).

---

## 3. Methoden

Jeder Abschnitt nennt: **Zweck · Richtung · seit** (API-Nebenversion) · **Parameter** · **Ergebnis** · **Fehler** ·
**Beispiel** (einzeilig, wie auf der Leitung; `→` = Add-on sendet, `←` = VisuTeX antwortet bzw. sendet).
Fehler aus dem Kasten „Fenster“ (Abschnitt 1) gelten für alle Methoden mit Fenster und stehen nicht jedes Mal dabei.
„Ändert“ = ein Undo-Schritt, setzt „geändert“.

### 3.1 Lebenszyklus

### `initialize`
Startet das Add-on. **Richtung:** VisuTeX → Add-on (Anfrage). **Seit:** 1.0.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `apiVersion` | Text | Version der Host-API, z. B. `"1.0"` |
| `app` | Objekt | `version` (VisuTeX), `os` (`windows`, `linux`, `macos`), `arch` (`x64`, `arm64` …), `locale` (Sprache der Oberfläche, z. B. `de`), `theme` (`light`/`dark`) |
| `addon` | Objekt | `id`, `version`, `addonDir` (Ordner des Add-ons), `dataDir` (Daten-Ordner, beschreibbar) |
| `settings` | Objekt | aktuelle Einstellungen (Vorgaben aus dem Manifest + gespeicherte Werte) |
| `windows` | Liste | Fenster wie in `window.list` |

**Ergebnis:** `apiVersion` (Text, Pflicht: die vom Add-on genutzte Version, Hauptversion gleich, Nebenversion höchstens
die des Hosts), `ready` (optional, Wahrheitswert), `commands` (optional: Liste dynamischer Befehle wie bei
`commands.register`; ungültige werden verworfen und protokolliert; ein Befehl, dessen ID schon im Manifest steht, auch).
**Fehler:** antwortet das Add-on mit einem Fehler, gilt der Start als abgelehnt. In `initialize` darf das Add-on die
Host-API noch **nicht** aufrufen.
**Beispiel:**
```
← {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"apiVersion":"1.0","app":{"version":"0.2.1","os":"windows","arch":"x64","locale":"de","theme":"light"},"addon":{"id":"wortzaehler","version":"1.0.0","addonDir":"C:\\…\\wortzaehler","dataDir":"C:\\…\\addons-data\\wortzaehler"},"settings":{"mindestlaenge":1},"windows":[]}}
→ {"jsonrpc":"2.0","id":1,"result":{"apiVersion":"1.0"}}
```

### `initialized`
Die Initialisierung ist abgeschlossen; ab jetzt sind Host-API-Anfragen erlaubt. **Richtung:** VisuTeX → Add-on
(Benachrichtigung). **Seit:** 1.0. **Parameter:** `{}`. **Beispiel:** `← {"jsonrpc":"2.0","method":"initialized","params":{}}`

### `shutdown`
Bittet das Add-on, sich zu beenden. **Richtung:** VisuTeX → Add-on (Anfrage). **Seit:** 1.0. **Parameter:** `{}`.
**Ergebnis:** `null`, binnen 3 s. Danach keine Host-API-Anfragen mehr senden. **Beispiel:**
`← {"jsonrpc":"2.0","id":9,"method":"shutdown","params":{}}` · `→ {"jsonrpc":"2.0","id":9,"result":null}`

### `exit`
Letzte Nachricht vor dem Schließen von stdin; danach wird der Prozess spätestens nach 2 s beendet. **Richtung:**
VisuTeX → Add-on (Benachrichtigung). **Seit:** 1.0. **Parameter:** `{}`.

### `ping`
Lebenszeichen. **Richtung:** beide (Anfrage). **Seit:** 1.0. **Parameter:** `{}`. **Ergebnis:** `{}`. VisuTeX pingt
nicht zyklisch (ein rechnendes Add-on gälte sonst als hängend); ein Add-on darf pingen. **Beispiel:**
`→ {"jsonrpc":"2.0","id":2,"method":"ping","params":{}}` · `← {"jsonrpc":"2.0","id":2,"result":{}}`

### `$/cancelRequest`
Bricht eine offene Anfrage ab. **Richtung:** beide (Benachrichtigung). **Seit:** 1.0. **Parameter:** `id` (die ID der
abzubrechenden Anfrage *des Absenders*). Die abgebrochene Anfrage endet mit Fehler `Cancelled` (-32800).
Add-on → VisuTeX: bricht z. B. einen offenen Dialog oder `compile.run` ab. VisuTeX → Add-on: Der Nutzer klickt
bei einem laufenden Befehl auf „Abbrechen“; das Add-on sollte `command.execute` dann mit `Cancelled` beantworten.
**Beispiel:** `{"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":7}}`

### `$/log`
Schreibt eine Zeile ins Add-on-Protokoll. **Richtung:** Add-on → VisuTeX (Benachrichtigung). **Seit:** 1.0.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `level` | Text | `debug`, `info`, `warn` oder `error` |
| `message` | Text | die Zeile |

Alternative zu stderr; im Protokoll steht `[level] message`. Werte von `secret`-Einstellungen werden im Protokoll durch
`***` ersetzt. **Beispiel:** `→ {"jsonrpc":"2.0","method":"$/log","params":{"level":"info","message":"bereit"}}`

### `command.execute`
Führt einen Befehl des Add-ons aus (Klick im Menüband, Befehlspalette, Tastenkürzel, Statuszeile). **Richtung:**
VisuTeX → Add-on (Anfrage). **Seit:** 1.0.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `command` | Text | die Befehls-ID (aus `commands` im Manifest oder dynamisch registriert) |
| `window` | Text | das auslösende Fenster (kann fehlen) |
| `args` | Objekt | derzeit immer `{}` |

**Ergebnis:** beliebig (üblich `{}`), oder ein Fehler; die Meldung erscheint als „*Add-on-Name*: …“. Bei `"start":
"onCommand"` startet VisuTeX das Add-on erst jetzt und wartet bis zu 12 s auf die Bereitschaft. Dauert der Befehl
länger als 0,5 s, zeigt VisuTeX „*Titel* läuft … [Abbrechen]“ (→ `$/cancelRequest`); nach weiteren 5 s ohne Antwort
„Add-on antwortet nicht – Warten / Add-on beenden“.
**Beispiel:** `← {"jsonrpc":"2.0","id":5,"method":"command.execute","params":{"command":"zaehlen","window":"main","args":{}}}`
· `→ {"jsonrpc":"2.0","id":5,"result":{}}`

### 3.2 App und Fenster

### `app.info`
Version, API-Version, Betriebssystem, Architektur, Sprache und Farbschema der App. **Richtung:** Add-on → VisuTeX.
**Seit:** 1.0. **Parameter:** `{}`. **Ergebnis:** `version`, `apiVersion` (die des Hosts), `os`, `arch`, `locale`, `theme`.
**Beispiel:** `→ {"jsonrpc":"2.0","id":3,"method":"app.info","params":{}}` ·
`← {"jsonrpc":"2.0","id":3,"result":{"version":"0.2.1","apiVersion":"1.0","os":"linux","arch":"x64","locale":"de","theme":"dark"}}`
Sprache und Farbschema ändern sich zur Laufzeit; wer sie braucht, fragt neu **[zu prüfen: ob die Werte beim Start
< 2 s nach dem Fenster noch die Vorgaben `de`/`light` sein können]**.

### `window.list`
Alle Dokumentfenster. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Parameter:** `{}`. **Ergebnis:** eine **Liste**
von Fensterinfos (Abschnitt 6): `window`, `title`, `path?`, `projectRoot?`, `mode` (`visual`/`code`), `dirty`,
`active`, `slidesOpen`. **Beispiel:** `← {"jsonrpc":"2.0","id":4,"result":[{"window":"main","title":"Bericht","path":"/home/anna/bericht.tex","projectRoot":"/home/anna","mode":"visual","dirty":false,"active":true,"slidesOpen":false}]}`

### 3.3 Dokument lesen

### `document.info`
Revision, Ansicht, Pfad, Sprache, Dokumentklasse, Blockzahl, Wortzahl und Gliederung. **Richtung:** Add-on → VisuTeX.
**Seit:** 1.0. **Fenster:** ja.

**Parameter:** `window?`. **Ergebnis:**

| Feld | Typ | Bedeutung |
|---|---|---|
| `window` | Text | das gewählte Fenster |
| `revision` | Zahl | aktuelle Revision |
| `mode` | Text | `visual` oder `code` |
| `path` | Text/`null` | Pfad der Datei, `null` bei ungespeichertem Dokument |
| `projectRoot` | Text/`null` | Projektordner |
| `saved` | Wahrheitswert | hat einen Pfad |
| `dirty` | Wahrheitswert | ungespeicherte Änderungen |
| `language` | Text/`null` | Dokumentsprache (z. B. `de`) |
| `documentClass` | Text/`null` | z. B. `article` |
| `blockCount` | Zahl | Anzahl der Blöcke |
| `wordCount` | Zahl | Wörter |
| `outline` | Liste | `[{block, level, title}]` (Überschriften) |

**Fehler:** nur die Fensterfehler. **Beispiel:** `→ {"jsonrpc":"2.0","id":10,"method":"document.info","params":{"window":"main"}}`
· `← {"jsonrpc":"2.0","id":10,"result":{"window":"main","revision":4,"mode":"visual","path":"/home/anna/bericht.tex","projectRoot":"/home/anna","saved":true,"dirty":false,"language":"de","documentClass":"article","blockCount":12,"wordCount":840,"outline":[{"block":0,"level":1,"title":"Einleitung"}]}}`

### `document.get`
Inhalt als Blockliste (Vorgabe), LaTeX, Klartext oder internes JSON. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0.
**Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `format` | Text | `"blocks"` (Vorgabe), `"latex"`, `"text"`, `"internal"` |
| `fromBlock`, `toBlock` | Zahl | optional, Blockbereich (einschließlich, ab 0); nur für `blocks` und `text`; `fromBlock` ≤ `toBlock` |

**Ergebnis:** immer `revision` und `mode`, dazu je Format:
- `blocks`: `format` (= 1), `blocks` (Blockliste, Abschnitt 6), `preambleEnd` (Zeile von `\begin{document}`, 0 = keine
  Präambel), `blockLinesLocated` (alle Blöcke im Code gefunden; sonst haben einige `exact: false`).
- `latex`: `latex` (der vollständige Code, wie in der Code-Ansicht), `preambleEnd`, `blockLines` (je Block `[von, bis]`,
  1-basiert, `[0,0]` = nicht gefunden).
- `text`: `text` (Klartext der Blöcke, durch Leerzeilen getrennt).
- `internal`: `internal` (internes Editor-JSON) und `note`. **Ohne Kompatibilitätszusage** – nur zum Ansehen.

Auch in der Code-Ansicht werden die Blöcke geliefert (der aktuelle Code wird dafür importiert).
**Fehler:** `InvalidParams` (`fromBlock` > `toBlock`, unbekanntes `format`), Fensterfehler.
**Beispiel:** `→ {"jsonrpc":"2.0","id":11,"method":"document.get","params":{"format":"blocks","fromBlock":0,"toBlock":1}}`
· `← {"jsonrpc":"2.0","id":11,"result":{"revision":4,"mode":"visual","format":1,"blocks":[{"index":0,"type":"heading","level":1,"text":"Einleitung","latex":"\\section{Einleitung}\n","lines":[12,12],"exact":true}],"preambleEnd":9,"blockLinesLocated":true}}`

### `document.find`
Sucht wie die Suchleiste. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `query` | Text | Suchtext, nicht leer |
| `regex` | Wahrheitswert | regulärer Ausdruck (Vorgabe `false`) |
| `caseSensitive` | Wahrheitswert | Groß/Klein beachten (Vorgabe `false`) |
| `wholeWord` | Wahrheitswert | nur ganze Wörter (Vorgabe `false`) |
| `limit` | Zahl | Höchstzahl der Treffer, Vorgabe 200, höchstens 1000 |

**Ergebnis:** `revision`, `matches`. Visuell: Suche im **Klartext der Blöcke**; Treffer `{block, offset, length, text,
context}` (`offset`/`length` in UTF-16-Einheiten im Klartext des Blocks). Code-Ansicht: Suche im **Quelltext**; Treffer
`{line, column, length, text, context}` (1-basiert, UTF-16). **Fehler:** `InvalidParams` (leerer Suchtext, `limit` >
1000, ungültiger regulärer Ausdruck), Fensterfehler.
**Beispiel:** `→ {"jsonrpc":"2.0","id":12,"method":"document.find","params":{"query":"Einleitung","limit":10}}`
· `← {"jsonrpc":"2.0","id":12,"result":{"revision":4,"matches":[{"block":0,"offset":0,"length":10,"text":"Einleitung","context":"Einleitung"}]}}`

### `selection.get`
Markierung bzw. Schreibmarke. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja. **Parameter:** `window?`.

**Ergebnis:** `revision`, `empty` (nichts markiert), `text` (Klartext der Markierung), `latex` (LaTeX des markierten
Ausschnitts; in der Code-Ansicht der markierte Quelltext), `from`, `to` (Positionen, Abschnitt 6: visuell
`{block, offset}`, Code-Ansicht `{line, column}`), `selection` (undurchsichtige Kennung der Auswahl; ändert sich bei
jeder Auswahländerung). **Fehler:** Fensterfehler.
**Beispiel:** `← {"jsonrpc":"2.0","id":13,"result":{"revision":4,"empty":false,"text":"Welt","latex":"Welt","from":{"block":1,"offset":6},"to":{"block":1,"offset":10},"selection":"s-3"}}`

### 3.4 Auswahl setzen und Dokument ändern

### `selection.set`
Setzt Auswahl bzw. Schreibmarke und scrollt hin. **Ändert nichts** (kein Undo-Schritt). **Richtung:** Add-on →
VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `from` | Position | Beginn (visuell `{block, offset}`, Code `{line, column}` ab 1) |
| `to` | Position | optional, Ende (dieselbe Art wie `from`); fehlt es, wird nur die Schreibmarke gesetzt |

**Ergebnis:** `{}`. **Fehler:** `InvalidParams` (`line`/`column` 0, gemischte Positionsarten), `NotFound` (Block oder Zeile
gibt es nicht), `WrongMode` (Positionsart passt nicht zur Ansicht), Fensterfehler.
**Beispiel:** `→ {"jsonrpc":"2.0","id":14,"method":"selection.set","params":{"from":{"block":2,"offset":0},"to":{"block":2,"offset":5}}}`

### `selection.replace`
Ersetzt die Markierung durch Text oder LaTeX. **Ändert.** **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `revision` | Zahl | optional (Sperre) |
| `text` **oder** `latex` | Text | **genau eines** von beiden |
| `kind` | Text | nur mit `latex`: `inline` (Vorgabe), `block`, `math`, `inlineMath`, `tikz` |
| `selection` | Text | optional: die Kennung aus `selection.get`; hat sich die Auswahl seitdem geändert → `RevisionConflict` mit `data.selectionChanged: true` |

`text` wird unverändert eingefügt. `latex` mit `inline` ersetzt durch den Inhalt eines importierten Absatzes (besteht
das LaTeX aus mehr als einem Absatz, wird es als Roh-LaTeX im Text eingefügt); `block` fügt importierte Blöcke ein;
`math` einen Formelblock, `inlineMath` eine Formel im Text, `tikz` eine TikZ-Zeichnung (Umgebung `circuitikz`, wenn
`to[` vorkommt). In der Code-Ansicht wird immer der Text an der Stelle der Markierung eingesetzt.
**Ergebnis:** `{revision}` (die neue). **Fehler:** `InvalidParams` (weder noch oder beides), `RevisionConflict`,
`TooLarge` (> 4 MB), `ImportFailed`, `Timeout`, Fensterfehler.
**Beispiel:** `→ {"jsonrpc":"2.0","id":15,"method":"selection.replace","params":{"text":"neu","selection":"s-3"}}`

### `document.insertText`
Fügt Text oder LaTeX an der Schreibmarke ein (über der Markierung: ersetzt sie). **Ändert.** **Richtung:** Add-on →
VisuTeX. **Seit:** 1.0. **Fenster:** ja. **Parameter, Ergebnis, Fehler:** wie `selection.replace`, aber ohne
`selection`. **Beispiel:** `→ {"jsonrpc":"2.0","id":16,"method":"document.insertText","params":{"latex":"\\textbf{fett}","kind":"inline"}}`
· `← {"jsonrpc":"2.0","id":16,"result":{"revision":5}}`

### `document.insertBlocks`
Fügt Blöcke aus LaTeX ein. **Ändert. Nur visuelle Ansicht** (sonst `WrongMode`, `data.mode`). **Richtung:** Add-on →
VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window`, `revision` | | optional |
| `before` | Zahl oder Text | Index des Blocks, **vor** den eingefügt wird (0 bis Blockzahl), `"end"` (am Ende) oder `"cursor"` (hinter dem Block der Schreibmarke; steht sie am Blockanfang, davor) |
| `latex` | Text | LaTeX-Fragment (kein `\documentclass`, kein `\begin{document}`/`\end{document}`) |

**Ergebnis:** `revision`, `newBlocks` (`[von, bis]` der neuen Blöcke oder `null`), `warnings` (Liste von Hinweisen des
Imports). **Fehler:** `WrongMode`, `RevisionConflict`, `NotFound` (Index zu groß; `data.blockCount`), `TooLarge`
(4 MB bzw. mehr als 500 Blöcke; `data.limit`), `ImportFailed` (Dokumentgerüst im Fragment; Abschnittsumbrüche – siehe
Hinweis bei `document.replaceBlocks`; `data.warnings`), `Timeout`, Fensterfehler.
**Beispiel:** `→ {"jsonrpc":"2.0","id":17,"method":"document.insertBlocks","params":{"before":"end","latex":"\\section{Neu}\n"}}`
· `← {"jsonrpc":"2.0","id":17,"result":{"revision":6,"newBlocks":[12,12],"warnings":[]}}`

### `document.replaceBlocks`
Ersetzt die Blöcke `fromBlock` bis `toBlock` (einschließlich) durch den Import des LaTeX. Ein leeres `latex` löscht sie.
**Ändert. Nur visuelle Ansicht.** **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window`, `revision` | | optional |
| `fromBlock`, `toBlock` | Zahl | Blockbereich ab 0; `fromBlock` ≤ `toBlock` < Blockzahl |
| `latex` | Text | neues LaTeX (Fragment) |

**Ergebnis und Fehler:** wie `document.insertBlocks`; `NotFound`, wenn der Bereich nicht existiert (`data.blockCount`).
**Hinweis (Abschnittsumbrüche):** Abschnittsumbrüche und Layoutbereiche (Spalten, Querformat) hängen vom Zustand davor
ab und lassen sich nicht als einzelnes Fragment einfügen; ein Fragment mit solchen Markierungen wird mit
`ImportFailed` abgelehnt. Dafür die Code-Ansicht und `document.editLatex` benutzen. Der erste neue Block übernimmt
den Abstand vom ersten ersetzten Block (Quelltreue: ein Block, der durch sein eigenes LaTeX ersetzt wird, bleibt
byte-gleich).
**Beispiel:** `→ {"jsonrpc":"2.0","id":18,"method":"document.replaceBlocks","params":{"fromBlock":1,"toBlock":1,"latex":"Neuer Absatz.\n","revision":4}}`

### `document.deleteBlocks`
Löscht die Blöcke `fromBlock` bis `toBlock`. **Ändert. Nur visuelle Ansicht.** **Richtung:** Add-on → VisuTeX.
**Seit:** 1.0. **Fenster:** ja. **Parameter:** `window?`, `revision?`, `fromBlock`, `toBlock`. **Ergebnis:** `revision`,
`newBlocks: null`, `warnings: []`. **Fehler:** `WrongMode`, `RevisionConflict`, `NotFound`, `Timeout`, Fensterfehler.
**Beispiel:** `→ {"jsonrpc":"2.0","id":19,"method":"document.deleteBlocks","params":{"fromBlock":2,"toBlock":3}}`

### `document.editLatex`
Ersetzt eine **genau einmal** vorkommende Stelle im LaTeX. **Ändert. Beide Ansichten.** **Richtung:** Add-on →
VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window`, `revision` | | optional |
| `oldText` | Text | zu ersetzender Text; muss im **vollständigen LaTeX-Code** genau einmal vorkommen; nicht leer |
| `newText` | Text | Ersatz (höchstens 4 MB) |

- **Code-Ansicht:** zeichengenaue Bearbeitung des Quelltexts. Ergebnis `{revision}`.
- **Visuelle Ansicht:** Die Fundstelle muss vollständig in **einem** Block liegen; dieser Block wird aus dem
  geänderten LaTeX neu importiert. Ergebnis `revision`, `newBlocks`, `warnings`, dazu `block` (Index) und `line`
  (Zeile der Fundstelle).

**Fehler:** `InvalidParams` (leerer `oldText`), `NotFound` (kommt nicht vor), `Ambiguous` (mehrfach; `data.count` – mehr
Umgebung angeben), `SpansBlocks` (liegt in der Präambel, über Blockgrenzen oder zwischen Blöcken – Präambel nur in der
Code-Ansicht), `RevisionConflict`, `TooLarge`, `ImportFailed`, `Timeout`, Fensterfehler.
**Beispiel:** `→ {"jsonrpc":"2.0","id":20,"method":"document.editLatex","params":{"oldText":"Hallo","newText":"Guten Tag"}}`

### `document.replaceText`
Suchen und Ersetzen wie die Suchleiste. **Ändert** (ein Undo-Schritt für alle Ersetzungen). **Richtung:** Add-on →
VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window`, `revision` | | optional |
| `query` | Text | Suchtext, nicht leer |
| `replacement` | Text | Ersatz; bei `regex: true` mit Gruppenbezügen (`$1`) |
| `regex`, `caseSensitive`, `wholeWord` | Wahrheitswert | wie `document.find` |
| `all` | Wahrheitswert | alle Treffer (Vorgabe `false`: nur der erste) |
| `preview` | Wahrheitswert | Vorschau mit „Übernehmen / Verwerfen“ zeigen. Vorgabe: ja bei `all` und mehr als 20 Treffern, sonst nein |

Visuell wird nur in Textknoten **innerhalb eines Blocks** ersetzt – nicht in Formeln, Roh-LaTeX-Blöcken, über
Zeilenumbrüche oder Textgrenzen hinweg (diese Treffer werden übersprungen und in `skipped` gezählt). In der Code-Ansicht
wird im Quelltext ersetzt. **Ergebnis:** `revision`, `replaced`, `skipped`; ohne Treffer `replaced: 0`. Mit
Vorschau wartet die Anfrage auf die Entscheidung des Nutzers (keine Frist). **Fehler:** `InvalidParams` (leerer Suchtext,
ungültiger Ausdruck), `UserDeclined` (Vorschau verworfen), `RevisionConflict`, `TooLarge`, `Timeout`, Fensterfehler.
**Beispiel:** `→ {"jsonrpc":"2.0","id":21,"method":"document.replaceText","params":{"query":"Fehler","replacement":"Hinweis","all":true}}`
· `← {"jsonrpc":"2.0","id":21,"result":{"revision":7,"replaced":3,"skipped":0}}`

### `document.save`
Speichert wie Strg+S. **Ändert den Inhalt nicht.** **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja.
**Parameter:** `window?`. **Ergebnis:** `{path, kind}` (`kind`: `visutex` oder `tex`). Bei einem unbenannten Dokument öffnet
sich „Speichern unter“; bricht der Nutzer ab: `UserDeclined`. Keine Frist. **Beispiel:** `→ {"jsonrpc":"2.0","id":22,"method":"document.save","params":{}}`

### 3.5 Kompilieren

### `compile.run`
Kompiliert wie der Knopf (die PDF-Vorschau aktualisiert sich). **Richtung:** Add-on → VisuTeX. **Seit:** 1.0.
**Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `wait` | Wahrheitswert | Vorgabe `true`: auf das Ende warten (keine Frist; Abbruch über `$/cancelRequest`). `false`: nur starten |

**Ergebnis:** mit `wait: true` `{ok, durationMs, messages}` (`messages` wie bei `compile.messages`); mit `wait: false`
`{started: true}`. **Fehler:** `Busy` (es wird schon kompiliert), `Unsupported` (Folien-Editor offen), Fensterfehler.
**Sicherheit:** Das Add-on kann weder Shell-Escape einschalten noch das Online-Nachladen ändern; beides bleibt, wie der
Nutzer es eingestellt hat.
**Beispiel:** `→ {"jsonrpc":"2.0","id":23,"method":"compile.run","params":{"wait":true}}`
· `← {"jsonrpc":"2.0","id":23,"result":{"ok":true,"durationMs":4210,"messages":[]}}`

### `compile.messages`
Meldungen des letzten Kompilierlaufs. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja. **Parameter:** `window?`.
**Ergebnis:** `{messages: [...]}`; jede Meldung `{severity, kind, message, hint, file, line, column}`: `severity` =
`error` oder `warning`; `kind` Art der Meldung (kann `null` sein); `message` Text aus dem TeX-Protokoll; `hint`
Alltagstext zur Meldung (oder `null`); `file`, `line`, `column` (können `null` sein). **Fehler:** Fensterfehler.
**Beispiel:** `← {"jsonrpc":"2.0","id":24,"result":{"messages":[{"severity":"warning","kind":"overfull","message":"Overfull \\hbox …","hint":null,"file":"bericht.tex","line":42,"column":null}]}}`

### 3.6 Projektdateien

Gemeinsame Regeln: Pfade sind **relativ zum Projektordner** des Dokuments (Ordner der geöffneten Datei) und werden
mit `/` geschrieben (`\` wird angenommen). Abgelehnt (`PathNotAllowed`): leere Pfade, absolute Pfade, Laufwerke, UNC,
`..`, NUL und andere Steuerzeichen, reservierte Windows-Namen und alles, was nach Auflösen von Verknüpfungen
außerhalb des Projektordners läge. Unter Windows wird Groß/Klein nicht unterschieden (auch bei `glob`). Ein
**ungespeichertes** Dokument hat keinen Projektordner (`NotFound`, `data.unsaved: true`; bei `project.root` Ergebnis
`null`). Bei einer **Projektdatei (`.visutex`)** ist der Ordner ein interner Arbeitsordner: `project.root` liefert
`null`, `project.write` und `project.rename` sind `Unsupported`; `project.list` und `project.read` funktionieren.
Löschen gibt es bewusst nicht.

### `project.root`
Projektordner des Fensters. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja. **Parameter:** `window?`.
**Ergebnis:** `{projectRoot}` (Text oder `null`). **Beispiel:** `← {"jsonrpc":"2.0","id":25,"result":{"projectRoot":"/home/anna/bericht"}}`

### `project.list`
Dateien im Projektordner. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `dir` | Text | Unterordner (Vorgabe: der ganze Projektordner) |
| `glob` | Text | Muster, höchstens 200 Zeichen: `*` (beliebig ohne `/`), `?` (ein Zeichen), `**` (beliebig, auch über Ordner), `**/`. Ohne `/` im Muster wird nur der **Dateiname** verglichen (`*.tex` findet alle `.tex` in allen Ordnern); mit `/` der ganze relative Pfad |
| `limit` | Zahl | Vorgabe 1000, höchstens 5000 |

Versteckte Dateien und Ordner (Name beginnt mit `.`) fehlen; Verknüpfungen zählen nur, wenn ihr Ziel eine Datei im
Projekt ist. **Ergebnis:** `{files: [{path, size, modified}], truncated}`, sortiert nach Pfad; `modified` in
Millisekunden seit 1970 (oder `null`); `truncated: true`, wenn die Liste gekürzt wurde. **Fehler:** `NotFound` (Ordner
fehlt, ungespeichert), `PathNotAllowed`, `Cancelled`. **Beispiel:** `→ {"jsonrpc":"2.0","id":26,"method":"project.list","params":{"glob":"**/*.tex","limit":100}}`
· `← {"jsonrpc":"2.0","id":26,"result":{"files":[{"path":"kapitel/einleitung.tex","size":2210,"modified":1763800000000}],"truncated":false}}`

### `project.read`
Liest eine Datei. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `path` | Text | Datei relativ zum Projektordner |
| `encoding` | Text | `"utf8"` (Vorgabe; erkennt BOM, UTF-16 und fällt auf Windows-1252 zurück) oder `"base64"` (Rohbytes) |
| `offset`, `length` | Zahl | Bytebereich, um große Dateien in Teilen zu lesen |

**Ergebnis:** `path`, `encoding`, `content`, `size` (Dateigröße in Bytes), `offset`, `length` (gelesene Bytes), `eof`.
Ohne `length` und bei Dateien über 16 MB: `TooLarge` (`data.size`, `data.limit`). **Fehler:** `NotFound`,
`PathNotAllowed`, `TooLarge`. **Beispiel:** `→ {"jsonrpc":"2.0","id":27,"method":"project.read","params":{"path":"kapitel/einleitung.tex"}}`

### `project.write`
Schreibt eine Datei **atomar** (Zwischendatei, dann Umbenennen). **Ändert Dateien, nicht den Editor.** **Richtung:**
Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `path` | Text | Zieldatei |
| `content` | Text | Inhalt (UTF-8 oder Base64) |
| `encoding` | Text | `"utf8"` (Vorgabe) oder `"base64"` |
| `createDirs` | Wahrheitswert | fehlende Ordner anlegen (Vorgabe `false` → `NotFound`) |

**Ergebnis:** `{path, size, created}`. **Fehler:** `FileIsOpenDocument` (die Datei ist das geöffnete Hauptdokument **oder
eine darin eingebundene Teildatei** – dafür `document.*` benutzen), `PathNotAllowed` (auch: Pfade mit versteckten
Teilen wie `.git/…`), `TooLarge` (> 16 MB), `NotFound` (Zielordner fehlt), `InvalidParams` (Ziel ist ein Ordner,
ungültiges Base64), `Unsupported` (Projektdatei `.visutex`). **Beispiel:** `→ {"jsonrpc":"2.0","id":28,"method":"project.write","params":{"path":"daten/werte.csv","content":"a;b\n1;2\n","createDirs":true}}`
· `← {"jsonrpc":"2.0","id":28,"result":{"path":"daten/werte.csv","size":8,"created":true}}`

Der Wettlauf zwischen Prüfen und Schreiben (ein anderer Prozess tauscht in der Zwischenzeit einen Ordner gegen eine
Verknüpfung) ist als Restrisiko bekannt; VisuTeX selbst tut das nie.

### `project.rename`
Benennt eine Datei um. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `from`, `to` | Text | alter und neuer Pfad, beide im Projektordner |
| `createDirs` | Wahrheitswert | fehlende Ordner des Ziels anlegen (Vorgabe `false` → `NotFound`) |

Nur **Dateien** (keine Ordner, keine Verknüpfungen); das Ziel darf **nicht existieren** (nichts wird überschrieben;
nur eine Umbenennung nur in Groß/Klein derselben Datei ist erlaubt). **Ergebnis:** `{from, to}`. **Fehler:** `NotFound`,
`InvalidParams` (Ziel existiert, kein Datei), `FileIsOpenDocument`, `PathNotAllowed`, `Unsupported` (`.visutex`).
**Beispiel:** `→ {"jsonrpc":"2.0","id":29,"method":"project.rename","params":{"from":"alt.bib","to":"neu.bib"}}`

### 3.7 Oberfläche

Dialoge zeigen **immer sichtbar den Namen und das Symbol des Add-ons** („Add-on: *Name*“) und **nur Text** (nie HTML
oder Markdown; Steuerzeichen werden entfernt). Je Add-on ist **höchstens ein Dialog** gleichzeitig offen (weitere
Anfragen: `Busy`). Dialoge haben keine Frist; sie enden durch die Antwort des Nutzers, `$/cancelRequest` (`Cancelled`)
oder das Ende des Prozesses (der Dialog schließt sich). Das Fenster kommt dabei nach vorn.

### `ui.notify`
Hinweiszeile (kurz eingeblendet) mit dem Namen des Add-ons als Präfix. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0.
**Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `level` | Text | `info` (Vorgabe), `warning`, `error` – die Oberfläche unterscheidet derzeit Fehler und Rest **[zu prüfen: Darstellung von `warning`]** |
| `text` | Text | nicht leer, höchstens 500 Zeichen, einzeilig dargestellt |

**Ergebnis:** `{}`. **Beispiel:** `→ {"jsonrpc":"2.0","id":30,"method":"ui.notify","params":{"level":"info","text":"Fertig."}}`

### `ui.message`
Meldungsdialog. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `title` | Text | nicht leer, höchstens 120 Zeichen |
| `text` | Text | höchstens 20 000 Zeichen (Festbreitenschrift ist nicht garantiert) |
| `buttons` | Liste | bis zu 3 Beschriftungen (je höchstens 40 Zeichen); ohne Angabe ein Knopf „OK“ |
| `copyable` | Wahrheitswert | zusätzlicher Knopf „Kopieren“ für den Text |

**Ergebnis:** `{button}` = Nummer des gedrückten Knopfs (ab 0), oder `null`, wenn der Dialog ohne Knopf geschlossen wurde
(Esc, ×). **Fehler:** `InvalidParams`, `Busy`, `Cancelled`. **Beispiel:** `→ {"jsonrpc":"2.0","id":31,"method":"ui.message","params":{"title":"Ergebnis","text":"123 Wörter","buttons":["OK"],"copyable":false}}`
· `← {"jsonrpc":"2.0","id":31,"result":{"button":0}}`

### `ui.input`
Eingabedialog mit Feldern. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `title` | Text | nicht leer, höchstens 120 Zeichen |
| `text` | Text | optional, Erklärung über den Feldern |
| `fields` | Liste | 1 bis 20 Felder im Format der Einstellungsfelder (Abschnitt 6: `key`, `type` = `string`/`number`/`boolean`/`choice`/`secret`, `label`, `default`, `min`/`max`, `choices`); Schlüssel eindeutig |

**Ergebnis:** `{values}` (zu jedem Feld ein Wert, geprüft gegen Typ und Grenzen; nicht ausgefüllte Felder haben den
Vorgabewert). **Fehler:** `UserDeclined` (Nutzer bricht ab), `InvalidParams` (ungültiges Feld), `Busy`, `Cancelled`.
Eingaben von Feldern des Typs `secret` werden im Protokoll geschwärzt. **Beispiel:**
`→ {"jsonrpc":"2.0","id":32,"method":"ui.input","params":{"title":"Suchen","fields":[{"key":"wort","type":"string","label":"Wort"}]}}`
· `← {"jsonrpc":"2.0","id":32,"result":{"values":{"wort":"Fehler"}}}`

### `ui.confirm`
Ja/Nein-Rückfrage. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** ja.

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `title`, `text` | Text | Titel (höchstens 120), Frage (höchstens 20 000) |
| `confirm`, `cancel` | Text | optional: Beschriftung der Knöpfe (höchstens 40 Zeichen) |

**Ergebnis:** `{confirmed}` – `true` bei Bestätigung, `false` bei Ablehnung oder Schließen. (Anders als `ui.input`
gibt es hier **kein** `UserDeclined`.) **Fehler:** `InvalidParams`, `Busy`, `Cancelled`. **Beispiel:**
`→ {"jsonrpc":"2.0","id":33,"method":"ui.confirm","params":{"title":"Ersetzen?","text":"Alle Stellen ersetzen?","confirm":"Ersetzen","cancel":"Abbrechen"}}`
· `← {"jsonrpc":"2.0","id":33,"result":{"confirmed":true}}`

### `ui.statusItem`
Legt einen Eintrag in der Statuszeile an oder aktualisiert ihn. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0.
**Fenster:** nein (der Eintrag erscheint in allen Fenstern).

| Parameter | Typ | Bedeutung |
|---|---|---|
| `id` | Text | 1–64 Zeichen aus `a–z A–Z 0–9 . _ -`; gleiche `id` = Aktualisierung |
| `text` | Text | nicht leer, höchstens 40 Zeichen |
| `tooltip` | Text | optional, höchstens 200 Zeichen |
| `level` | Text | `info` (Vorgabe), `warning`, `error` |
| `command` | Text | optional: ID eines Befehls des Add-ons, der beim Klick ausgeführt wird |

**Ergebnis:** `{}`. **Fehler:** `InvalidParams`, `TooLarge` (schon 3 Einträge; erst einen entfernen). Der Eintrag
verschwindet, wenn der Prozess endet. **Beispiel:** `→ {"jsonrpc":"2.0","id":34,"method":"ui.statusItem","params":{"id":"woerter","text":"1 234 Wörter","level":"info","command":"zaehlen"}}`

### `ui.removeStatusItem`
Entfernt einen eigenen Eintrag der Statuszeile. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** nein.
**Parameter:** `id`. **Ergebnis:** `{removed}` (`false`, wenn es ihn nicht gab). **Beispiel:** `→ {"jsonrpc":"2.0","id":35,"method":"ui.removeStatusItem","params":{"id":"woerter"}}`

### `ui.progress`
Fortschrittstext in der Statuszeile (z. B. während eines langen Befehls). **Richtung:** Add-on → VisuTeX. **Seit:** 1.0.
**Fenster:** ja (nur dieses Fenster zeigt den Text, wenn `window` angegeben ist; sonst alle).

| Parameter | Typ | Bedeutung |
|---|---|---|
| `window` | Text | optional |
| `id` | Text | wie bei `ui.statusItem` |
| `text` | Text | höchstens 200 Zeichen; bei `done: false` nicht leer |
| `done` | Wahrheitswert | `true` entfernt die Zeile (Vorgabe `false`) |

**Ergebnis:** `{}`. **Fehler:** `InvalidParams`, `TooLarge` (schon 3 Fortschrittszeilen). Die Zeile verschwindet auch beim
Prozessende. **Beispiel:** `→ {"jsonrpc":"2.0","id":36,"method":"ui.progress","params":{"id":"zaehlen","text":"Zähle Wörter …"}}`

### 3.8 Einstellungen und Befehle

### `settings.get`
Liest die eigenen Einstellungen. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** nein.
**Parameter:** `key` (optional). **Ergebnis:** mit `key` `{key, value}`, ohne `{settings}` (alle). Es gelten die Vorgaben
aus dem Manifest, überschrieben durch gespeicherte, gültige Werte (ein gespeicherter Wert mit falschem Typ, etwa nach
einem Update des Manifests, wird durch die Vorgabe ersetzt). **Fehler:** `NotFound` (Schlüssel steht nicht im
Manifest). **Beispiel:** `→ {"jsonrpc":"2.0","id":37,"method":"settings.get","params":{"key":"grenze"}}`
· `← {"jsonrpc":"2.0","id":37,"result":{"key":"grenze","value":5}}`

### `settings.set`
Speichert eigene Einstellungen. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** nein.
**Parameter:** `values` (Objekt `Schlüssel → Wert`). Nur Schlüssel aus dem Manifest; der Wert muss zum Typ und zu
`min`/`max`/`choices` passen. Gespeichert wird atomar in `settings.json` im Daten-Ordner des Add-ons (unter Linux nur für
den Nutzer lesbar). **Ergebnis:** `{settings}` (alle Einstellungen nach der Änderung). **Fehler:** `InvalidParams` (-32602;
dann wird **nichts** gespeichert). Werte von `secret`-Einstellungen stehen im Klartext in dieser Datei. **Beispiel:**
`→ {"jsonrpc":"2.0","id":38,"method":"settings.set","params":{"values":{"grenze":5}}}`

### `commands.register`
Meldet einen Befehl zur Laufzeit an (zusätzlich zu `commands` im Manifest). **Richtung:** Add-on → VisuTeX.
**Seit:** 1.0. **Fenster:** nein. **Parameter:** wie ein Eintrag in `commands` (`id`, `title`, `group`, `icon` als
**Textsymbol** – keine SVG-Datei, `places`, `mode`; Regeln im Leitfaden). Gleiche `id` ersetzt einen früher
registrierten Befehl; eine `id`, die schon im Manifest steht, wird abgelehnt. **Ergebnis:** `{command}` (der geprüfte
Befehl). **Fehler:** `InvalidParams`, `TooLarge` (mehr als 100). Dynamische Befehle verschwinden beim Prozessende.
**Beispiel:** `→ {"jsonrpc":"2.0","id":39,"method":"commands.register","params":{"id":"zaehlen","title":"Wörter zählen","group":"Text","icon":"Σ","places":["ribbon","palette"],"mode":"any"}}`

### `commands.unregister`
Entfernt einen zur Laufzeit angemeldeten Befehl. **Richtung:** Add-on → VisuTeX. **Seit:** 1.0. **Fenster:** nein.
**Parameter:** `id`. **Ergebnis:** `{removed}`. **Fehler:** `InvalidParams`. Befehle aus dem Manifest lassen sich nicht
entfernen. **Beispiel:** `→ {"jsonrpc":"2.0","id":40,"method":"commands.unregister","params":{"id":"zaehlen"}}`

---

## 4. Ereignisse

Ereignisse sind **Benachrichtigungen von VisuTeX an das Add-on** (Methodenname `event.<name>`, ohne `id`, ohne
Antwort). Es kommen **nur die im Manifest unter `events` abonnierten**, und nur an laufende, bereite Add-ons. Ereignisse
tragen **keinen Inhalt**, nur Revision und Kennungen – wer den Inhalt braucht, ruft `document.get` auf. Staut sich die
Ausgabe zum Add-on, werden `documentChanged` und `selectionChanged` je Fenster zusammengefasst (nur das letzte);
andere Ereignisse gehen nie verloren.

### `event.documentOpened`
Ein Dokument wurde geöffnet, wiederhergestellt oder neu angelegt. **Daten:** `window`, `path` (Text oder `null`),
`revision`. **Beispiel:** `← {"jsonrpc":"2.0","method":"event.documentOpened","params":{"window":"main","path":"/home/anna/bericht.tex","revision":1}}`

### `event.documentSaved`
Nach erfolgreichem Speichern. **Daten:** `window`, `path`, `kind` (`visutex` oder `tex`). **Beispiel:**
`← {"jsonrpc":"2.0","method":"event.documentSaved","params":{"window":"main","path":"/home/anna/bericht.tex","kind":"tex"}}`

### `event.documentChanged`
Das Dokument wurde geändert (auch durch das Add-on selbst). **Entprellt** auf 500 ms. **Daten:** `window`, `revision`,
`mode`. **Beispiel:** `← {"jsonrpc":"2.0","method":"event.documentChanged","params":{"window":"main","revision":8,"mode":"visual"}}`

### `event.selectionChanged`
Die Auswahl hat sich geändert. **Entprellt** auf 250 ms. **Daten:** `window`, `revision`, `empty` (nichts markiert).

### `event.modeChanged`
Wechsel zwischen visueller Ansicht und Code-Ansicht. **Daten:** `window`, `mode`.

### `event.compileStarted`
Ein Kompilierlauf beginnt. **Daten:** `window`.

### `event.compileFinished`
Ein Kompilierlauf ist zu Ende. **Daten:** `window`, `ok` (Wahrheitswert), `messageCount` (Zahl der Meldungen),
`durationMs`. **Beispiel:** `← {"jsonrpc":"2.0","method":"event.compileFinished","params":{"window":"main","ok":true,"messageCount":2,"durationMs":3900}}`

### `event.windowOpened`
Ein Dokumentfenster ist bereit. **Daten:** `window`.

### `event.windowClosed`
Ein Dokumentfenster wurde geschlossen. **Daten:** `window`.

### `event.windowFocused`
Ein Dokumentfenster hat den Fokus bekommen. **Daten:** `window`.

### `event.settingsChanged`
Die Einstellungen **dieses** Add-ons wurden in der Verwaltung geändert (nur an dieses Add-on). **Daten:** `settings`
(alle Einstellungen, Objekt).

---

## 5. Fehlercodes

Eingefroren für v1; neue Codes nur additiv (ab -32025). Programme werten `code` (und `data`) aus, nie `message`.

| Code | Name | Bedeutung und typische Reaktion |
|---|---|---|
| -32700 | `ParseError` | Zeile ist kein gültiges JSON. Beheben, der Strom bleibt benutzbar. |
| -32600 | `InvalidRequest` | Kein gültiges JSON-RPC-Objekt (Feld `jsonrpc`, Batch, Anfrage/Benachrichtigung verwechselt). |
| -32601 | `MethodNotFound` | Methode unbekannt oder in dieser Richtung nicht erlaubt. Bei neueren Methoden `app.info.apiVersion` prüfen. |
| -32602 | `InvalidParams` | Parameter fehlen, haben den falschen Typ oder verletzen eine Regel; `message` nennt das Feld. |
| -32603 | `InternalError` | Fehler in VisuTeX. Protokoll ansehen; erneut versuchen. |
| -32800 | `Cancelled` | Anfrage abgebrochen (Nutzer oder Gegenseite). Aufräumen, nicht wiederholen. |
| -32002 | `NotInitialized` | Host-API-Anfrage vor `initialized`. Auf `initialized` warten. |
| -32010 | `NoDocumentWindow` | Kein (passendes) Dokumentfenster; `data.retry` sagt, ob ein späterer Versuch sinnvoll ist. |
| -32011 | `WindowClosed` | Das Fenster wurde während der Anfrage geschlossen. |
| -32012 | `RevisionConflict` | `revision` stimmt nicht mehr; `data.revision` ist die aktuelle (bei geänderter Auswahl zusätzlich `data.selectionChanged`). Neu lesen, neu entscheiden. |
| -32013 | `WrongMode` | In dieser Ansicht nicht möglich (Blockbearbeitung in der Code-Ansicht); `data.mode`. `document.editLatex` oder `insertText` benutzen. |
| -32014 | `NotFound` | Block, Zeile, Datei, Ordner, Einstellung oder Befehl nicht gefunden (`data.blockCount` bei Blockbereichen, `data.unsaved` ohne Projektordner). |
| -32015 | `Ambiguous` | Suchtext kommt mehrfach vor (`document.editLatex`); `data.count`. Mehr Umgebung angeben. |
| -32016 | `SpansBlocks` | Die Änderung würde Blockgrenzen oder die Präambel überschreiten. In der Code-Ansicht ausführen oder aufteilen. |
| -32017 | `PathNotAllowed` | Pfad außerhalb des Projektordners, absolut, mit `..`, Verknüpfung nach außen, verstecktes Ziel beim Schreiben. |
| -32018 | `FileIsOpenDocument` | Die Datei ist das geöffnete Hauptdokument oder eine eingebundene Teildatei → `document.*` benutzen. |
| -32019 | `TooLarge` | Grenze überschritten (`data.limit`; bei Dateien `data.size`). |
| -32020 | `Busy` | Zu viele offene Anfragen, schon ein Dialog offen, Kompilieren läuft schon, Eintragsgrenze der Statuszeile. Später erneut. |
| -32021 | `Timeout` | Das Fenster hat nicht rechtzeitig geantwortet; es wurde nichts geändert. |
| -32022 | `UserDeclined` | Der Nutzer hat abgelehnt oder abgebrochen (`ui.input`, Vorschau von `document.replaceText`, „Speichern unter“). Kein Fehler des Add-ons; leise beenden. |
| -32023 | `Unsupported` | In dieser Lage nicht verfügbar (Folien-Editor offen, Projektdatei `.visutex`, Methode noch nicht gebaut). |
| -32024 | `ImportFailed` | Das LaTeX ließ sich nicht in Blöcke umsetzen (Dokumentgerüst im Fragment, Abschnittsumbruch-Markierungen); `data.warnings`. |

Eigene Fehlercodes darf ein Add-on in Antworten auf `command.execute` verwenden; VisuTeX zeigt die Meldung an.

---

## 6. Datenformate

### Blockliste (Format 1, eingefroren; neue Felder nur additiv)
Jeder Block: `index` (ab 0), `type`, `level` (nur Überschriften), `text` (Klartext), `latex` (LaTeX des Blocks), `lines`
(`[von, bis]`, 1-basiert, im LaTeX-Code, oder `null`), `exact` (`latex` ist der exakte Ausschnitt aus dem Code; sonst aus
dem Neu-Export, z. B. bei Fremddokumenten mit abweichender Formatierung).

| `type` | Bedeutung |
|---|---|
| `heading` | Überschrift (`level` = Ebene) |
| `paragraph` | Absatz |
| `list` | Aufzählung oder nummerierte Liste |
| `quote` | Zitat |
| `math` | Formelblock |
| `figure` | Bild oder Teilbilder |
| `table` | Tabelle |
| `code` | Codeblock |
| `tikz` | TikZ-/CircuiTikZ-Zeichnung |
| `latex` | Roh-LaTeX-Block |
| `directory` | Verzeichnis (Inhalts-, Literaturverzeichnis …) |
| `break` | Seitenumbruch, Trennlinie, vertikaler Abstand |
| `other` | alles Übrige (neue Arten fallen künftig hierunter) |

### Position
Visuell `{block, offset}`: Blockindex und Versatz im **Klartext** des Blocks (UTF-16-Einheiten; Objekte wie Formeln
zählen nicht als Text). Code-Ansicht `{line, column}`: 1-basiert (Spalte in UTF-16-Einheiten).

### Fensterinfo
`window` (Kennung), `title`, `path?`, `projectRoot?`, `mode` (`visual`/`code`), `dirty`, `active`, `slidesOpen`.

### Compile-Meldung
`severity` (`error`/`warning`), `kind`, `message`, `hint`, `file`, `line`, `column` – siehe `compile.messages`.

### Einstellungsfeld
`key` (1–64 Zeichen aus Buchstaben, Ziffern, `_`, `-`), `type` (`string`, `number`, `boolean`, `choice`, `secret`),
`label` (≤ 80), `default`, `min`/`max` (nur `number`), `choices` (nur `choice`, 1–50). Text- und Geheimnisfelder haben
höchstens 4096 Zeichen.

### Befehl
`id` (Kleinbuchstaben, Ziffern, `-`, `_`; 1–64), `title` (≤ 60), `group` (≤ 40), `icon` (Textsymbol ≤ 4 Zeichen; im
Manifest auch SVG-Datei), `places` (`ribbon`, `palette`), `mode` (`visual`, `code`, `any`), `shortcut` (nur Manifest,
Vorschlag).

---

## 7. Versionen und Änderungsprotokoll

- Die Version der Host-API steht in `app.info.apiVersion` und in `initialize` (`apiVersion`). Das Manifest nennt die
  genutzte Version (`apiVersion`, `"Haupt.Neben"`).
- Neue Methoden, Felder, Ereignisse und Fehlercodes erhöhen die **Nebenversion**; nichts wird innerhalb der Hauptversion
  umbenannt, entfernt oder in der Bedeutung geändert. Ein Add-on mit `apiVersion` 1.n startet nur, wenn VisuTeX
  mindestens 1.n bietet; sonst die Meldung „braucht eine neuere VisuTeX-Version“.
- Methoden mit höherer Nebenversion als vom Add-on verlangt sind trotzdem nutzbar; ein Add-on kann per
  `app.info.apiVersion` prüfen, was da ist.
- Eine neue Hauptversion kommt nur, wenn es unvermeidbar ist; VisuTeX unterstützt die vorige dann weiter. Abkündigungen
  stehen hier mit Datum.

| Version | Stand | Änderung |
|---|---|---|
| 1.0 | Vorabversion (2026-11) | erste Fassung: Lebenszyklus, `app.*`, `window.list`, `document.*`, `selection.*`, `compile.*`, `project.*`, `ui.*`, `settings.*`, `commands.*`, elf Ereignisse |
