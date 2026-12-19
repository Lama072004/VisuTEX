# Add-ons mit Code entwickeln

Dieser Leitfaden führt Schritt für Schritt von „noch nie ein Add-on gebaut“ zum fertigen, weitergebbaren Add-on **mit
Programmcode**. Ein solches Add-on kann das geöffnete Dokument lesen und ändern, eigene Befehle im Menüband und in der
Befehlspalette anbieten, Dialoge zeigen, Dateien im Projektordner bearbeiten und auf Ereignisse reagieren – in Python,
Node.js, Rust oder jeder anderen Sprache, die Text über stdin/stdout lesen und schreiben kann.

- **Ohne Programmieren** (Bausteine, Vorlagen, Präambelzeilen, TeX-Pakete): [ADDONS.md](ADDONS.md).
- **Nachschlagen** (jede Methode, jedes Ereignis, jeder Fehlercode): [ADDONS-PROTOKOLL.md](ADDONS-PROTOKOLL.md).
- **Kopiervorlagen und Test ohne VisuTeX:** [`docs/addon-beispiel/sdk/`](addon-beispiel/sdk/README.md).
- **Drei fertige Beispiele:** [`python-wortzaehler`](addon-beispiel/python-wortzaehler/README.md),
  [`node-abkuerzungen`](addon-beispiel/node-abkuerzungen/README.md), [`rust-hallo`](addon-beispiel/rust-hallo/README.md).

> **Vorabversion.** Die Host-API trägt die Version 1.0 und gilt noch nicht als eingefroren; Einzelheiten können sich
> ändern (Abschnitt 14).

## Inhalt

1. [Was ein Code-Add-on ist](#1-was-ein-code-add-on-ist)
2. [Verantwortung und Sicherheit](#2-verantwortung-und-sicherheit)
3. [In 10 Minuten: das erste Add-on (Python)](#3-in-10-minuten-das-erste-add-on-python)
4. [Dasselbe in Node.js und in Rust](#4-dasselbe-in-nodejs-und-in-rust)
5. [Manifest-Referenz (Code-Teil)](#5-manifest-referenz-code-teil)
6. [Das Protokoll in Kürze](#6-das-protokoll-in-kürze)
7. [Mit dem Dokument arbeiten](#7-mit-dem-dokument-arbeiten)
8. [Befehle, Ereignisse, Dialoge, Statuszeile, Einstellungen](#8-befehle-ereignisse-dialoge-statuszeile-einstellungen)
9. [Kompilieren und Projektdateien](#9-kompilieren-und-projektdateien)
10. [Mehrere Fenster](#10-mehrere-fenster)
11. [Testen und Fehler suchen](#11-testen-und-fehler-suchen)
12. [Fehlerbehandlung und Robustheit](#12-fehlerbehandlung-und-robustheit)
13. [Paketieren als `.vtxaddon`](#13-paketieren-als-vtxaddon)
14. [Versionen und Kompatibilität](#14-versionen-und-kompatibilität)
15. [Plattformhinweise: Windows und Linux](#15-plattformhinweise-windows-und-linux)
16. [Checkliste vor dem Weitergeben](#16-checkliste-vor-dem-weitergeben)

---

## 1. Was ein Code-Add-on ist

Ein Add-on mit Code ist ein ganz normales Add-on ([ADDONS.md](ADDONS.md)) mit einem zusätzlichen Eintrag **`run`** in
der `addon.json`. Dieser sagt VisuTeX, **welches Programm** es starten soll. Das Programm ist ein **eigener Prozess**:

```
VisuTeX                                    dein Add-on
   │ ── startet das Programm (ohne Shell) ───▶│
   │ ── initialize ──────────────────────────▶│   „Hallo, ich bin VisuTeX 0.2, das sind deine Einstellungen“
   │ ◀── Antwort ────────────────────────────│
   │ ── initialized ─────────────────────────▶│   ab jetzt darf das Add-on VisuTeX fragen
   │ ◀── „gib mir das Dokument“ ─────────────│
   │ ── „hier sind die Blöcke“ ──────────────▶│
   │ ── „Befehl ‚statistik‘ wurde geklickt“ ─▶│
   │ ── shutdown / exit ─────────────────────▶│   beim Ausschalten oder Beenden von VisuTeX
```

Gesprochen wird **JSON-RPC 2.0, eine Nachricht je Zeile** über stdin und stdout. Wer eine der mitgelieferten
SDK-Dateien kopiert (Python oder Node.js), muss davon fast nichts sehen: Er schreibt Funktionen und ruft `addon.call("…")`
auf.

**Was VisuTeX garantiert:**
- Jede Änderung am Dokument ist **ein Undo-Schritt** (Strg+Z nimmt sie zurück, das Tippen davor bleibt).
- **Quelltreue:** Blöcke, die dein Add-on nicht anfasst, bleiben Zeichen für Zeichen, wie sie waren.
- **Revisionen:** Ändert der Nutzer das Dokument, während dein Add-on arbeitet, bekommst du einen Konflikt statt
  eines halben Ergebnisses.
- **Fristen:** Fenster-Anfragen laufen höchstens 15 s; hängende oder abgestürzte Add-ons werden behandelt
  (Abschnitt 12), ohne dass VisuTeX stehen bleibt.
- Dialoge deines Add-ons zeigen immer **deinen Namen und dein Symbol**; sie lassen sich nicht als VisuTeX-Dialog tarnen.

**Was VisuTeX nicht tut:** Es gibt **keinen Sandkasten**. Dein Programm läuft mit allen Rechten des Nutzers
(Abschnitt 2).

---

## 2. Verantwortung und Sicherheit

> **Ein Code-Add-on läuft mit den Rechten des Nutzers, der es einschaltet.** Es kann Dateien lesen und schreiben,
> Programme starten und das Netzwerk benutzen – nicht, weil die Host-API das erlaubt, sondern weil es ein normales
> Programm ist. VisuTeX kann das nicht verhindern. Deshalb gelten Regeln für beide Seiten.

**Für Autoren:**
- Schicke **keine Daten ungefragt** irgendwohin (Dokumentinhalt, Pfade, Einstellungen). Wenn dein Add-on das Netz
  braucht, sage es in der Beschreibung und frage vorher (`ui.confirm`).
- Speichere **Geheimnisse** (Schlüssel, Kennwörter) nur in Einstellungen vom Typ `secret`. Sie werden in der
  Verwaltung maskiert angezeigt und im Protokoll durch `***` ersetzt – gespeichert werden sie trotzdem im Klartext in
  der Datei `settings.json` im Daten-Ordner des Add-ons (unter Linux nur für den Nutzer lesbar).
- Schreibe **nichts außerhalb des Projektordners und deines Daten-Ordners** ohne Rückfrage. Die Host-Methoden
  `project.*` erzwingen das; dein eigener Code müsste sich selbst zurückhalten.
- Lösche keine Dateien des Nutzers. (Es gibt deshalb auch kein `project.delete`.)
- Lies nichts Überflüssiges. Fordere nur das Dokument an, das du brauchst (`fromBlock`/`toBlock`).
- Liefere nur Quelltext oder Programme mit, die du selbst geprüft hast und deren Herkunft du erklären kannst.

**Für Nutzer, bevor sie ein Add-on einschalten:**
- Installieren Sie Code-Add-ons nur aus Quellen, denen Sie vertrauen. Lesen Sie den Quelltext (bei Skriptsprachen
  liegt er offen im Paket) oder fragen Sie die Autorin bzw. den Autor.
- Beim Installieren zeigt VisuTeX einen roten Warnblock, eine Liste dessen, was ausgeführt wird (Startbefehl je
  Plattform, Dateien mit Ausführungsrecht, Befehle, Ereignisse), und verlangt ein Häkchen
  „Ich verstehe das und vertraue dem Autor“.
- Nach der Installation ist das Add-on **ausgeschaltet** und führt keinen Code aus, bis Sie in der Add-on-Verwaltung
  den Schalter **Code aktiv** ausdrücklich einschalten.

---

## 3. In 10 Minuten: das erste Add-on (Python)

Voraussetzung: **Python 3.8 oder neuer** (Windows: der Start über `py` aus der Python-Installation von python.org;
Linux: Paket `python3`). Sonst nichts – keine Pakete, kein Internet.

### Schritt 1 – Ordner und SDK
Lege einen Ordner `mein-erstes` an und kopiere die Datei
[`docs/addon-beispiel/sdk/visutex_addon.py`](addon-beispiel/sdk/visutex_addon.py) hinein. Sie übernimmt den ganzen
Protokoll-Rahmen.

### Schritt 2 – `addon.json`
```json
{
  "id": "mein-erstes",
  "name": "Mein erstes Add-on",
  "version": "1.0.0",
  "author": "Ich",
  "description": "Zeigt Wortzahl und Blockzahl und fügt eine Signatur ein.",
  "apiVersion": "1.0",
  "run": {
    "windows": { "command": "py", "args": ["-3", "-u", "${addonDir}/main.py"] },
    "linux":   { "command": "python3", "args": ["-u", "${addonDir}/main.py"] },
    "start": "onCommand"
  },
  "requires": [
    { "command": "python3", "windowsCommand": "py", "name": "Python 3.8 oder neuer", "hint": "https://www.python.org" }
  ],
  "commands": [
    { "id": "statistik", "title": "Statistik", "group": "Mein Add-on", "icon": "Σ", "places": ["ribbon", "palette"], "mode": "any" },
    { "id": "signatur", "title": "Signatur einfügen", "group": "Mein Add-on", "icon": "Sig" }
  ]
}
```
`-u` schaltet bei Python das Puffern aus – wichtig, damit Antworten sofort bei VisuTeX ankommen. `${addonDir}` ist der
Ordner des Add-ons, `"start": "onCommand"` startet das Programm erst beim ersten Klick.

### Schritt 3 – `main.py`
```python
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from visutex_addon import Addon

addon = Addon()


@addon.command("statistik")
def statistik(ctx):                      # ctx.window = Fenster, in dem geklickt wurde
    info = addon.call("document.info", window=ctx.window)
    text = "%d Wörter in %d Blöcken" % (info["wordCount"], info["blockCount"])
    addon.call("ui.message", title="Statistik", text=text, buttons=["OK"])
    return {}


@addon.command("signatur")
def signatur(ctx):
    addon.call("document.insertText", window=ctx.window, text="– Erstellt mit meinem Add-on")
    return {}


addon.run()
```

### Schritt 4 – ohne VisuTeX ausprobieren (empfohlen)
```
python docs/addon-beispiel/sdk/probehost.py mein-erstes --command statistik
```
Der Probe-Host startet das Add-on wie VisuTeX, beantwortet die Host-Methoden mit Attrappen und meldet Fehler im
Protokoll (Abschnitt 11). Unter Windows heißt der Aufruf je nach Installation `py docs\addon-beispiel\sdk\probehost.py …`.

### Schritt 5 – in VisuTeX installieren und einschalten
1. *Datei → Add-ons → Aus Ordner installieren …* und den Ordner `mein-erstes` wählen.
2. Die Sicherheitsabfrage lesen, das Häkchen „Ich verstehe das und vertraue dem Autor“ setzen, **Installieren**.
3. Auf die Frage „Dieses Add-on ist ausgeschaltet und führt noch keinen Code aus. Jetzt aktivieren?“ **Aktivieren**
   (oder später in der Verwaltung den Schalter **Code aktiv** setzen).
4. Im Menüband erscheint der Reiter **Add-ons** mit deinen beiden Schaltflächen; dieselben Befehle stehen in der
   Befehlspalette als „Mein erstes Add-on: Statistik“. Klicke **Statistik**.
5. Klappt etwas nicht: in der Verwaltung beim Add-on **Protokoll anzeigen** (Abschnitt 11).

Änderst du danach `main.py`, drücke in der Verwaltung **Neu starten**. (Liegt dein Ordner schon im Add-on-Ordner –
*Add-on-Ordner öffnen* –, brauchst du nichts neu zu installieren.)

---

## 4. Dasselbe in Node.js und in Rust

**Node.js** (18 oder neuer, ohne `npm install`): Kopiere
[`visutex-addon.mjs`](addon-beispiel/sdk/visutex-addon.mjs) neben dein `main.mjs`.
```js
import { Addon } from "./visutex-addon.mjs";
const addon = new Addon();

addon.command("statistik", async (ctx) => {
  const info = await addon.call("document.info", { window: ctx.window });
  await addon.call("ui.message", { title: "Statistik", text: `${info.wordCount} Wörter`, buttons: ["OK"] });
  return {};
});

await addon.run();
```
Manifest: `"run": { "default": { "command": "node", "args": ["${addonDir}/main.mjs"] } }` und `requires` mit `"command": "node"`.
Befehle bekommen `ctx.signal` (ein `AbortSignal`), das bei `$/cancelRequest` ausgelöst wird.
Vollständiges Beispiel: [`node-abkuerzungen`](addon-beispiel/node-abkuerzungen/README.md).

**Rust** (oder jede übersetzte Sprache): Das Add-on ist ein fertiges Programm je Plattform; das Manifest verweist je
Plattform auf die Datei im Paket:
```json
"run": {
  "windows-x64": { "command": "bin/mein-addon-windows-x64.exe" },
  "linux-x64":   { "command": "bin/mein-addon-linux-x64" },
  "linux-arm64": { "command": "bin/mein-addon-linux-arm64" },
  "start": "onCommand"
}
```
Das Repository enthält ein Mini-SDK (`addons/sdk-rust/visutex-addon`, nur `serde_json` als Abhängigkeit). Das Beispiel
[`rust-hallo`](addon-beispiel/rust-hallo/README.md) zeigt Bauen, saubere Reaktion auf `shutdown` und das Paketieren.
Wer in einer anderen Sprache arbeitet, braucht nur das Protokoll ([ADDONS-PROTOKOLL.md](ADDONS-PROTOKOLL.md)): Zeilen
lesen, Zeilen schreiben, `initialize` beantworten.

---

## 5. Manifest-Referenz (Code-Teil)

Die Felder für Bausteine, Vorlagen, TeX-Dateien und Präambelzeilen stehen in [ADDONS.md](ADDONS.md). **Die folgenden
Felder machen aus dem Add-on ein Add-on mit Code.** Alle gemeinsam mit `run`:

| Feld | Typ | Pflicht | Regeln |
|---|---|---|---|
| `apiVersion` | Text `"Haupt.Neben"` | **ja**, sobald `run` da ist; ohne `run` verboten | Version der Host-API, die du nutzt (derzeit `"1.0"`). Die Hauptversion muss VisuTeX kennen, die Nebenversion darf nicht höher sein als die von VisuTeX, sonst: „Dieses Add-on braucht eine neuere VisuTeX-Version“. |
| `minAppVersion` | Text, z. B. `"0.3.0"` | nein | Kleinste VisuTeX-Version (SemVer). Ist die laufende kleiner → dieselbe Ablehnung. |
| `run` | Objekt | ja für Code | Startbeschreibung (unten). |
| `requires` | Liste (≤ 20) | nein | Hinweise auf nötige Laufzeiten (unten). |
| `commands` | Liste (≤ 100) | nein | Befehle für Menüband und Befehlspalette (unten). |
| `events` | Liste | nein | Abonnierte Ereignisse (unten). |
| `settings` | Liste (≤ 50) | nein | Einstellungen für die Verwaltung (unten). |

`commands`, `events`, `requires` und `settings` ohne `run` sind ein Fehler (damit man es merkt). Unbekannte Felder auf
der obersten Ebene werden abgelehnt („braucht eine neuere VisuTeX-Version“); Felder, die mit `$` oder `_` beginnen
(`$schema`, `_kommentar`), sind als Notizen erlaubt. Zusätzlich gelten weiterhin: `id` (1–64 Zeichen: Kleinbuchstaben,
Ziffern, `-`, `_`), `name` (≤ 80), `version` (≤ 20, Vorgabe `1.0.0`), `author` (≤ 80), `description` (≤ 500), `icon`
(SVG-Datei im Add-on).

### `run` – wie das Programm gestartet wird
```json
"run": {
  "windows": { "command": "py", "args": ["-3", "-u", "${addonDir}/main.py"] },
  "linux":   { "command": "python3", "args": ["-u", "${addonDir}/main.py"] },
  "cwd": "data",
  "env": { "PYTHONIOENCODING": "utf-8" },
  "start": "onActivate"
}
```

| Eintrag | Bedeutung und Regeln |
|---|---|
| **Plattformschlüssel** | `windows`, `linux`, `macos`, `default`, jeweils auch mit Architektur: `windows-x64`, `linux-arm64`, … (`x64`, `arm64`, `x86`, `arm`). Es wird der **genaueste passende** gewählt: `<os>-<arch>` → `<os>` → `default`. Mindestens ein Eintrag ist Pflicht. Passt keiner, zeigt die Verwaltung das Add-on mit „Nicht für diese Plattform verfügbar“ an; der Schalter bleibt gesperrt. |
| `command` | **Entweder** ein Programmname (`python3`, `node`, `py`) – VisuTeX sucht ihn im `PATH` (Windows: nur `.exe`/`.com`) – **oder** ein relativer Pfad im Add-on (enthält `/`, z. B. `bin/mein-addon.exe`; die Datei muss existieren). **Absolute Pfade, `..` und `.bat`/`.cmd`-Dateien sind verboten.** In `command` ist nur `${exe}` als Ersetzung erlaubt (`.exe` unter Windows, sonst leer). Höchstens 200 Zeichen. |
| `args` | Liste von Texten, **keine Shell** (keine Anführungszeichen-Spiele, keine Globs, kein `$HOME`). Höchstens 100 Einträge à 4096 Zeichen. |
| Ersetzungen | in `args` und `env` (und `${exe}` in `command`): `${addonDir}` (Ordner des Add-ons), `${dataDir}` (beschreibbarer Daten-Ordner), `${os}` (`windows`/`linux`/`macos`), `${arch}` (`x64`/`arm64`/…), `${exe}`. Alles andere bleibt unverändert; ein unbekanntes `${…}` ist ein Fehler. |
| `cwd` | Arbeitsordner: `"addon"` (Vorgabe, Ordner des Add-ons) oder `"data"` (Daten-Ordner, wird angelegt). |
| `env` | zusätzliche Umgebungsvariablen (höchstens 50, Name `[A-Z_][A-Z0-9_]*`, Wert ≤ 4 KB). Namen mit `VISUTEX_` sind reserviert. |
| `start` | `"onActivate"` (Vorgabe): Start beim Einschalten und ca. 2 s nach dem Start von VisuTeX. `"onCommand"`: erst beim ersten Befehl; **Ereignisse kommen dann erst nach diesem ersten Start**. |

**Umgebung des Programms.** Dein Programm erbt **nicht** die ganze Umgebung von VisuTeX, sondern eine feste
Auswahl: `PATH`, Heimordner/Benutzername, Temp-Ordner, Sprache (`LANG`, unter Linux auch `LC_*`, `XDG_*`),
Anzeige-Variablen (Linux), Proxy- und Zertifikat-Variablen. Variablen wie `PYTHONPATH`, `NODE_OPTIONS`, `*_TOKEN` kommen
**nicht** an; brauchst du etwas, trage es unter `env` ein. VisuTeX setzt immer `VISUTEX_ADDON_ID`,
`VISUTEX_API_VERSION`, `VISUTEX_DATA_DIR`, `VISUTEX_APP_VERSION` und `VISUTEX_LOCALE`. Unter Linux im AppImage werden
`PATH`, `LD_LIBRARY_PATH` und die `XDG_*`-Listen um Einträge des AppImage bereinigt, damit ein System-Python nicht die
Bibliotheken des AppImage lädt.

### `requires` – nötige Laufzeiten
```json
"requires": [ { "command": "python3", "windowsCommand": "py", "linuxCommand": "python3", "name": "Python 3.8 oder neuer", "hint": "https://www.python.org" } ]
```
`command` ist ein Programmname (Buchstaben, Ziffern, `.`, `_`, `+`, `-`), `windowsCommand`/`linuxCommand` ersetzen ihn
auf der jeweiligen Plattform, `name` ist der Anzeigename, `hint` ein Text oder eine Adresse, die **nur angezeigt** wird.
VisuTeX prüft das beim Einschalten und zeigt eine klare Meldung („… nicht gefunden“) statt eines kryptischen Startfehlers.
Es wird **nie** etwas installiert.

### `commands` – Befehle
```json
"commands": [
  { "id": "zaehlen", "title": "Wörter zählen", "group": "Text", "icon": "Σ", "places": ["ribbon", "palette"], "mode": "any", "shortcut": "Strg+Alt+W" }
]
```
| Feld | Regeln |
|---|---|
| `id` | wie die Add-on-ID (Kleinbuchstaben, Ziffern, `-`, `_`; 1–64), eindeutig im Add-on |
| `title` | Beschriftung, ≤ 60 Zeichen (leer → die ID) |
| `group` | Gruppe im Reiter **Add-ons**, ≤ 40 Zeichen (Vorgabe: Name des Add-ons) |
| `icon` | Textsymbol (höchstens 4 Zeichen, z. B. `Σ`) **oder** Pfad zu einer SVG-Datei im Add-on (Regeln: [ADDONS.md](ADDONS.md#symbole-als-svg)) |
| `places` | `["ribbon", "palette"]` – Menüband und/oder Befehlspalette; leer = beide |
| `mode` | `visual`, `code` oder `any` (Vorgabe): in welcher Ansicht der Befehl verfügbar ist; sonst ist er ausgegraut mit Hinweis („Nur in der Code-Ansicht verfügbar“ bzw. „Nur in der visuellen Ansicht verfügbar“) |
| `shortcut` | optionaler **Vorschlag** für ein Tastenkürzel; der Nutzer kann umbelegen; feste Kürzel von VisuTeX gewinnen bei Konflikten |

Die Befehle stehen im Manifest, damit Menüband und Befehlspalette sie **ohne laufenden Prozess** zeigen; ein Klick startet
das Add-on bei `"start": "onCommand"`. Zusätzlich kann das Add-on zur Laufzeit Befehle anmelden (`commands.register`).

### `events` – Ereignisse
Liste der Namen, die dein Add-on bekommen will: `documentOpened`, `documentSaved`, `documentChanged`,
`selectionChanged`, `modeChanged`, `compileStarted`, `compileFinished`, `windowOpened`, `windowClosed`,
`windowFocused`, `settingsChanged`. Unbekannte Namen sind ein Fehler. Nur abonnierte Ereignisse werden gesendet
(spart Last).

### `settings` – Einstellungen
```json
"settings": [
  { "key": "mindestlaenge", "type": "number", "label": "Mindestlänge eines Worts", "default": 1, "min": 1, "max": 50 },
  { "key": "modus", "type": "choice", "label": "Modus", "choices": ["kurz", "lang"], "default": "kurz" },
  { "key": "schluessel", "type": "secret", "label": "Zugangsschlüssel" }
]
```
`key` (1–64 Zeichen: Buchstaben, Ziffern, `_`, `-`, eindeutig), `type` = `string`, `number`, `boolean`, `choice` oder
`secret`, `label` (≤ 80), `default` (muss zum Typ passen), bei `number` optional `min`/`max`, bei `choice` `choices`
(1–50). Die Verwaltung zeigt daraus ein **Formular** („Einstellungen“) – `secret` als Passwortfeld.

### Häufige Fehlermeldungen beim Installieren
| Meldung (gekürzt) | Ursache |
|---|---|
| „Mit „run“ ist „apiVersion“ … Pflicht“ | `apiVersion` fehlt |
| „… braucht eine neuere VisuTeX-Version (API 1.3 …)“ | `apiVersion` höher als VisuTeX bietet, oder `minAppVersion` zu hoch, oder unbekanntes Feld |
| „run braucht mindestens einen Start“ | kein `windows`/`linux`/`default` |
| „run.windows: .bat/.cmd-Dateien sind als Startbefehl nicht erlaubt“ | `py`, `node` oder eine EXE verwenden |
| „„command“ muss ein relativer Pfad im Add-on sein (kein „..“, kein absoluter Pfad)“ | absoluter Pfad im Paket |
| „im „command“ ist nur ${exe} als Ersetzung erlaubt“ | `${os}`/`${arch}` im `command` – je Plattform ein eigener Eintrag nötig |
| „Unbekannte Ersetzung ${…} in den Argumenten“ | Tippfehler bei `${addonDir}` u. Ä. |
| „… gehören zu Add-ons mit „run““ | `commands`/`events`/`requires`/`settings` ohne `run` |
| „Unbekanntes Ereignis … (bekannt: …)“ | Ereignisname falsch geschrieben |

---

## 6. Das Protokoll in Kürze

Alles Genaue steht in [ADDONS-PROTOKOLL.md](ADDONS-PROTOKOLL.md). Die wichtigsten Regeln:

- **Eine Nachricht je Zeile**, UTF-8, JSON-RPC 2.0. Keine Zeilenumbrüche im JSON.
- **stdout gehört dem Protokoll.** Schreibe Meldungen nach **stderr** (landet im Protokoll) oder sende `$/log`. Ein
  verirrtes `print()` stört nicht (die Zeile wird protokolliert und ignoriert), aber die SDK-Dateien leiten es ohnehin
  auf stderr um. **Vergiss nicht zu leeren** (`flush`; bei Python `-u`).
- **Ablauf:** VisuTeX sendet `initialize` → du antwortest mit `{"apiVersion":"1.0"}` → VisuTeX sendet `initialized`.
  **Vorher darfst du die Host-API nicht aufrufen.** Beim Beenden: `shutdown` beantworten (Frist 3 s), dann `exit`.
- **Beide Seiten senden Anfragen.** Eine Anfrage hat eine `id`; die Antwort trägt dieselbe `id` und enthält `result`
  **oder** `error`. IDs müssen nur unter deinen offenen Anfragen eindeutig sein.
- **Fehler** haben einen `code` (eine feste Liste, z. B. `-32012` `RevisionConflict`) und `data`. Werte nur `code`/`data`
  aus, nie den Text.
- **Abbrechen:** `$/cancelRequest {id}` bricht eine offene Anfrage ab; sie endet mit `-32800`. Der Nutzer löst es aus,
  wenn er bei einem langen Befehl auf „Abbrechen“ klickt – prüfe `ctx.cancelled` bzw. `ctx.signal`.
- **Ereignisse** (`event.…`) sind Benachrichtigungen ohne Antwort und tragen **keinen Inhalt**, nur Revision und
  Kennungen.
- **Unbekannte Felder ignorieren.** Neuere VisuTeX-Versionen dürfen Felder hinzufügen.

Die SDK-Dateien übernehmen all das. Eigene Implementierung in einer anderen Sprache: [ADDONS-PROTOKOLL.md](ADDONS-PROTOKOLL.md).

---

## 7. Mit dem Dokument arbeiten

### Drei Sichten auf das Dokument
`document.get` liefert das Dokument in einer von vier Formen:

| `format` | Inhalt | Wann |
|---|---|---|
| `blocks` (Vorgabe) | Liste der **Blöcke** (Überschrift, Absatz, Liste, Formel, Bild, Tabelle, …) mit `type`, Klartext `text`, `latex` und Zeilen `lines` | die meisten Add-ons: Struktur erkennen, Text zählen, gezielt ändern |
| `latex` | der vollständige **LaTeX-Code** wie in der Code-Ansicht | Suchen/Ersetzen im Quelltext, Präambel lesen |
| `text` | der **Klartext** der Blöcke | Wortzahl, Rechtschreibung |
| `internal` | internes Editor-JSON | nur zum Ansehen, **ohne Kompatibilitätszusage** – nicht verwenden |

`document.info` liefert Kennzahlen (Revision, Ansicht, Blockzahl, Wortzahl, Gliederung). Bei großen Dokumenten
reicht oft `fromBlock`/`toBlock`.

### Ändern: das Standardmuster
```python
# from visutex_addon import Addon, Codes, RpcError
doc = addon.call("document.get", format="blocks")          # 1. lesen (mit revision)
ziel = next(b for b in doc["blocks"] if b["type"] == "heading")
try:
    addon.call("document.replaceBlocks",                   # 2. ändern, mit der gelesenen Revision
               revision=doc["revision"],
               fromBlock=ziel["index"], toBlock=ziel["index"],
               latex="\\section{Neuer Titel}\n")
except RpcError as fehler:
    if fehler.code == Codes.REVISION_CONFLICT:             # 3. Nutzer hat inzwischen getippt:
        ...                                                #    neu lesen, neu entscheiden, höchstens einmal wiederholen
    else:
        raise
```
**Warum `revision`?** Ohne sie gilt „letzter gewinnt“: Dein Add-on überschreibt, was der Nutzer gerade getippt hat.
Mit `revision` bekommst du bei Abweichung `RevisionConflict` (und `data.revision` = die aktuelle) und **nichts
wird verändert**. Die Revision steigt bei jeder Änderung, jedem Ansichtswechsel und jedem Laden – nicht bei bloßer
Auswahländerung.

### Welche Änderungsmethode?
| Methode | Ansicht | Wann |
|---|---|---|
| `document.editLatex` (`oldText` → `newText`) | beide | kleine, gezielte Änderung an einer **eindeutigen** Stelle. `oldText` muss im LaTeX genau einmal vorkommen: sonst `NotFound`/`Ambiguous` (`data.count`) – gib mehr Umgebung an. Visuell muss die Stelle in **einem** Block liegen (`SpansBlocks` sonst). |
| `document.replaceBlocks` / `insertBlocks` / `deleteBlocks` | nur visuell (`WrongMode` in der Code-Ansicht) | ganze Blöcke ersetzen, einfügen, löschen. Das neue LaTeX ist ein **Fragment** (kein `\documentclass`, kein `\begin{document}`). |
| `document.replaceText` | beide | Suchen und Ersetzen wie die Suchleiste; bei vielen Treffern mit Vorschau „Übernehmen/Verwerfen“ |
| `document.insertText` / `selection.replace` | beide | an der Schreibmarke einfügen bzw. die Markierung ersetzen (`text` unverändert oder `latex` mit `kind`) |
| `selection.get` / `selection.set` | beide | Markierung lesen bzw. setzen (ändert nichts) |

### Visuell und Code-Ansicht
Der Nutzer kann zwischen *Visuell* und *Code* umschalten. In der Code-Ansicht gibt es keine Blockbearbeitung
(`WrongMode`, `data.mode`); `document.editLatex`, `insertText` und `replaceText` arbeiten dort zeichengenau im
Quelltext. Befehle, die nur in einer Ansicht sinnvoll sind, markierst du mit `"mode": "visual"` bzw. `"code"` im
Manifest.

### Was VisuTeX für dich erledigt
- Jeder Aufruf, der etwas ändert, ist **ein Undo-Schritt** – auch `replaceText` mit zehn Treffern. Der Nutzer sieht
  den geänderten Block kurz aufleuchten und die Zeile „*Dein Name* hat das Dokument geändert – Strg+Z macht es
  rückgängig“.
- **Quelltreue:** Neue Blöcke tragen ihren Quelltext, wie nach dem Öffnen einer Datei; Blöcke, die du nicht anfasst,
  bleiben unverändert. Ein Block, den du durch sein eigenes LaTeX ersetzt, bleibt byte-gleich.
- **Abschnittsumbrüche und Layoutbereiche** (Spalten, Querformat) lassen sich nicht als einzelnes Fragment einfügen: Ein
  solches LaTeX wird mit `ImportFailed` abgelehnt. Dafür die Code-Ansicht und `document.editLatex` nutzen.
- **Nicht in v1:** das ganze Dokument auf einmal ersetzen, Präambel oder Dokumenteinstellungen ändern, Dokumente öffnen,
  schließen oder neu anlegen, Folien. (Ist der Folien-Editor offen, antworten die Dokument-Methoden mit `Unsupported`.)

---

## 8. Befehle, Ereignisse, Dialoge, Statuszeile, Einstellungen

**Befehl behandeln** (Python-SDK):
```python
@addon.command("zaehlen")
def zaehlen(ctx):
    for block in addon.call("document.get", format="blocks")["blocks"]:
        ctx.check_cancelled()          # wirft RpcError(Cancelled), wenn der Nutzer „Abbrechen“ klickt
        ...
    return {}
```
Dauert ein Befehl länger als 0,5 s, zeigt VisuTeX „*Titel* läuft … [Abbrechen]“. Zusätzlich kannst du mit `ui.progress`
einen eigenen Text in die Statuszeile schreiben und am Ende mit `done: true` wieder entfernen.

**Ereignis behandeln:**
```python
@addon.on("documentSaved")           # muss im Manifest unter "events" stehen
def gespeichert(params):             # {"window": "main", "path": "…", "kind": "tex"}
    addon.log("info", "gespeichert: %s" % params.get("path"))
```
`documentChanged` kommt entprellt (500 ms) und ohne Inhalt: hole bei Bedarf selbst per `document.get`, und prüfe
`revision`, damit du nicht auf eigene Änderungen reagierst.

**Dialoge** (alle zeigen deinen Namen und dein Symbol, nur Text):
```python
antwort = addon.call("ui.confirm", title="Ersetzen?", text="Alle 12 Stellen ersetzen?", confirm="Ersetzen", cancel="Abbrechen")
if antwort["confirmed"]: ...

werte = addon.call("ui.input", title="Suchen", fields=[{"key": "wort", "type": "string", "label": "Wort"}])["values"]
# bricht der Nutzer ab → RpcError mit Code UserDeclined (-32022); leise beenden

addon.call("ui.message", title="Ergebnis", text=tabelle, buttons=["OK"], copyable=True)   # {"button": 0}
addon.call("ui.notify", level="info", text="Fertig.")                                       # Hinweiszeile
```
Höchstens **ein** Dialog je Add-on gleichzeitig (sonst `Busy`). Dialoge haben keine Frist und enden mit dem Prozess.

**Statuszeile:**
```python
addon.call("ui.statusItem", id="woerter", text="1 234 Wörter", tooltip="Laut Wortzähler", level="info", command="zaehlen")
```
Höchstens drei Einträge, Text ≤ 40 Zeichen; ein Klick führt den Befehl `command` aus. Mit `ui.removeStatusItem` entfernbar;
beim Prozessende verschwinden sie.

**Einstellungen:** Das Formular in der Verwaltung (*Einstellungen*) schreibt in `settings.json` im Daten-Ordner.
Beim Start stehen die aktuellen Werte in `initialize.params.settings` (im Python-SDK `addon.settings`); zur Laufzeit
liest `settings.get`, speichert `settings.set`. Ändert der Nutzer sie in der Verwaltung, bekommt ein Add-on, das
`settingsChanged` abonniert hat, `event.settingsChanged` mit allen Werten.

---

## 9. Kompilieren und Projektdateien

**Kompilieren:** `compile.run` löst denselben Lauf aus wie der Knopf (die PDF-Vorschau aktualisiert sich). Mit
`wait: true` (Vorgabe) bekommst du `ok`, `durationMs` und die Meldungen; `compile.messages` liefert die Meldungen des
letzten Laufs samt Alltagstext (`hint`). Läuft schon ein Lauf: `Busy`. Shell-Escape und Online-Nachladen kann ein
Add-on nicht verändern.

**Projektdateien** (`project.root/list/read/write/rename`) arbeiten im Ordner des geöffneten Dokuments. Regeln, die du
kennen solltest – sie gelten unter Windows und Linux gleich:
- Pfade sind **immer relativ** und werden mit `/` geschrieben (auch `\` wird angenommen). Absolute Pfade, Laufwerke, UNC,
  `..` und Verknüpfungen nach außen → `PathNotAllowed`.
- Unter **Windows** wird Groß/Klein in Pfaden und Mustern (`glob`) nicht unterschieden, unter Linux schon. Schreibe dein
  Add-on so, dass es mit beidem klarkommt (halte dich an die Schreibweise aus `project.list`).
- **Versteckte** Pfadteile (Name beginnt mit `.`) sind nie schreibbar und fehlen in `project.list`.
- Das **Hauptdokument und eingebundene Teildateien** (`\input`/`\include`) sind nur über `document.*` änderbar – sonst
  `FileIsOpenDocument` (Lesen ist erlaubt).
- Bei einer **Projektdatei (`.visutex`)** gibt es keinen Projektordner nach außen: `project.root` liefert `null`,
  `write`/`rename` sind `Unsupported`.
- `project.write` schreibt **atomar**, höchstens 16 MB je Aufruf; fehlende Ordner nur mit `createDirs: true`.
  `project.rename` überschreibt nie.
- Ein **ungespeichertes** Dokument hat keinen Projektordner (`NotFound`, `data.unsaved`).
- Es gibt kein `project.delete`: Dateien des Nutzers löscht nur der Nutzer.

---

## 10. Mehrere Fenster

Der Nutzer kann mehrere Dokumente in mehreren Fenstern öffnen (Kennung `main`, `dok-1`, …). **Dein Add-on läuft nur
einmal** und bedient alle Fenster. Jede Methode mit Fenster nimmt `window`; ohne Angabe gilt das **aktive** (zuletzt
fokussierte) Fenster. Bei einem Befehl steht das auslösende Fenster in `ctx.window` – gib es an die Host-Methoden weiter,
sonst arbeitest du womöglich im falschen Dokument. `window.list` zeigt alle Fenster; die Ereignisse `windowOpened`,
`windowClosed` und `windowFocused` melden Änderungen. Wird ein Fenster mitten in einer Anfrage geschlossen, endet
sie mit `WindowClosed`; ist ein Fenster noch nicht bereit (Start, Neuladen), kommt `NoDocumentWindow` mit
`data.retry: true` – dann kurz warten und erneut versuchen.

---

## 11. Testen und Fehler suchen

### Ohne VisuTeX: der Probe-Host
[`docs/addon-beispiel/sdk/probehost.py`](addon-beispiel/sdk/README.md#probe-host-probehostpy) ist ein kleiner Python-Ersatz
für VisuTeX (nur Standardbibliothek): Er startet dein Add-on **wie VisuTeX es täte** (Startbefehl aus dem Manifest,
Ersetzungen, Fristen), spricht `initialize`/`initialized`/`shutdown`/`exit`, löst Befehle und Ereignisse aus, beantwortet
die Host-Methoden mit einem Beispieldokument und meldet **Protokollverletzungen** (Text auf stdout, Anfrage vor
`initialized`, fehlendes `apiVersion`, keine Antwort auf `shutdown`, Prozess beendet sich nicht).
```
python probehost.py <Add-on-Ordner> --command zaehlen --verbose
python probehost.py <Add-on-Ordner> --event documentSaved --setting mindestlaenge=3
python probehost.py <Add-on-Ordner> --command datum --run target/debug/rust-hallo.exe   # frisch gebautes Programm
python probehost.py <Add-on-Ordner> --command zaehlen --json                            # für automatische Tests
```
Grenzen: Es gibt keine echten Fenster, Fristen, keinen Undo-Verlauf, keine Code-Ansicht und kein Kompilieren; die
Blockzerlegung ist einfach. **Probiere dein Add-on trotzdem einmal in VisuTeX aus.** Alle Optionen: `sdk/README.md`.

### In VisuTeX: Verwaltung, Protokoll, Entwicklermodus
*Datei → Add-ons* zeigt je Add-on einen **Status** (läuft / startet … / beendet sich … / Fehler / gestoppt) mit Grund,
Laufzeit und PID, offene Anfragen („antwortet nicht“ nach 5 s), automatischem Neustart („Automatischer Neustart in …“)
und folgenden Knöpfen:

- **Neu starten** – liest das Manifest neu und startet den Prozess neu (nach jeder Code- oder Manifest-Änderung).
- **Protokoll anzeigen** – die letzten 1000 Zeilen mit **Kopieren** und **Ordner öffnen**. Das Protokoll enthält Start,
  Ende, Neustarts, Hinweise von VisuTeX, alles, was dein Programm auf **stderr** schreibt, `$/log`-Zeilen und Text auf
  stdout, der kein Protokoll war. Geheimnisse (`secret`) sind durch `***` ersetzt. Es rotiert bei 1 MB bzw. 14 Tagen.
- **Einstellungen** – das Formular aus `settings`.
- **Daten-Ordner öffnen** – dein `dataDir`.
- **Entwicklermodus** (Schalter) – schneidet **alle Nachrichten in beide Richtungen** mit
  (`<id>.trace.jsonl` im Protokoll-Ordner: eine JSON-Zeile je Nachricht, auf 4 KB gekürzt, Geheimnisse
  geschwärzt) und startet das Add-on **nach einem Absturz nicht automatisch neu**. Ideal, um zu sehen, was
  tatsächlich über die Leitung ging. (Der Entwicklermodus erlaubt nach Code-Stand auch absolute Startpfade; das Manifest
  selbst lehnt sie weiter ab [zu prüfen] – für ein frisch gebautes Programm ist `--run` im Probe-Host der bequemere Weg.)
- **Add-on-Ordner öffnen** und **Neu laden** – für Ordner direkt im Add-on-Ordner (Entwicklung); ob *Neu laden* für
  neue Befehle im Manifest nötig ist oder *Neu starten* genügt, siehe [zu prüfen] am Ende dieser Datei.

**Aus deinem Arbeitsordner laden:** Starte VisuTeX mit der Umgebungsvariablen `VISUTEX_ADDON_DEV=<Ordner>` (der Ordner
mit `addon.json`). Das Add-on wird zusätzlich geladen, läuft im Entwicklermodus, hat Vorrang vor einem installierten
mit gleicher ID und ist in der Verwaltung gekennzeichnet. VisuTeX verändert und löscht diesen Ordner nie.

**Debugger:** Python (`debugpy`), Node (`--inspect`) und Rust (PID aus der Verwaltung) lassen sich wie bei jedem anderen
Programm anhängen. Beachte: Hältst du dein Add-on im Debugger an, liest es stdin nicht mehr – nach 10 Sekunden gilt es als hängend und
wird beendet (im Entwicklermodus immerhin ohne automatischen Neustart). Halte Haltepunkte also kurz.

### Typische Probleme
| Symptom | Ursache und Abhilfe |
|---|---|
| „Python 3.8 oder neuer nicht gefunden“ | `requires` greift: Programm installieren oder `command` anpassen (Windows: `py` + `-3`) |
| Status **Fehler**, Grund „startet nicht“ | Startbefehl falsch (Pfad, Datei fehlt, `.bat`); Protokoll lesen |
| Status **Fehler**, Grund „antwortet nicht auf initialize“ | Programm beantwortet `initialize` nicht binnen 10 s: Lese-Schleife fehlt, stdout gepuffert (`python -u` / `flush`) |
| Hinweis „Das Add-on schreibt Text auf die Standardausgabe“ | `print()`/`console.log` auf stdout: nach stderr umleiten oder die SDK-Dateien benutzen |
| Befehl fehlt im Menüband | Add-on nicht eingeschaltet („Code aktiv“), Befehl nicht im Manifest, oder Reiter **Add-ons** erscheint erst, wenn mindestens ein aktives Add-on Bausteine oder Befehle hat |
| Befehl ausgegraut | `mode` passt nicht zur aktuellen Ansicht |
| `RevisionConflict` | Nutzer hat inzwischen geändert: neu lesen (Abschnitt 7) |
| `WrongMode` | Blockbearbeitung in der Code-Ansicht: `document.editLatex` nehmen |
| `Ambiguous` / `SpansBlocks` | `oldText` mehrfach vorhanden / über Blockgrenzen: Umgebung ergänzen oder `replaceBlocks` |
| `Unsupported` | Folien-Editor offen, Projektdatei `.visutex`, oder Methode noch nicht gebaut |
| `PathNotAllowed` | Pfad absolut, mit `..`, versteckt oder außerhalb des Projekts |
| `ImportFailed` | Fragment enthält Dokumentgerüst oder Abschnittsumbruch-Markierungen |
| Umlaute kaputt unter Windows | UTF-8 erzwingen (`PYTHONIOENCODING=utf-8` unter `env`; die SDK-Dateien schreiben Bytes) |
| Das Add-on startet nicht, obwohl der Befehl stimmt | Unter Linux: Datei braucht Ausführungsrecht (VisuTeX setzt es für Startdateien aus `run` beim Installieren) |

---

## 12. Fehlerbehandlung und Robustheit

| Situation | Was VisuTeX tut |
|---|---|
| Add-on startet nicht / `initialize` bleibt unbeantwortet (10 s) / lehnt ab / braucht neuere API | Zustand **Fehler** mit Grund; **kein** automatischer Neustart |
| Prozess stürzt ab | automatischer Neustart nach 1 s, dann 5 s, dann 30 s; höchstens 3 in 10 Minuten, dann **Fehler** (Entwicklermodus: nie automatisch) |
| Prozess beendet sich von selbst mit Code 0 | gilt als gewollt: **gestoppt**, kein Neustart |
| Add-on liest stdin 10 s lang nicht | gilt als hängend, wird beendet (mit Neustart-Regel) |
| Add-on sendet mehr als 10 000 Nachrichten je Sekunde über 5 s oder eine Zeile > 32 MB | gilt als „flutend“, wird beendet (mit Neustart-Regel) |
| Befehl antwortet nicht | Fortschrittszeile ab 0,5 s mit **Abbrechen** → `$/cancelRequest`; nach 5 s „antwortet nicht“ mit **Warten / Add-on beenden** |
| Fenster wird geschlossen / Prozess endet | offene Anfragen und Dialoge werden abgebrochen (`WindowClosed`, Dialog schließt sich), Statuszeile und dynamische Befehle verschwinden |

**So reagierst du richtig:**
- Beantworte `shutdown` **sofort** und räume danach auf; zwischen `shutdown` und `exit` hast du 3 s, danach wird der
  Prozessbaum beendet. Rufe in `shutdown` die Host-API nicht auf.
- Behandle `Cancelled` und `UserDeclined` als normales Ende, nicht als Fehler.
- Plane `Timeout` und `NoDocumentWindow` (`retry`) ein; sie sind selten, aber normal.
- Fange Ausnahmen in Befehlen ab; ein nicht behandelter Fehler wird als Fehlerantwort an VisuTeX gemeldet und
  erscheint als „*Add-on-Name*: …“. Die SDK-Dateien tun das.
- Bearbeite lange Aufgaben in Schritten und prüfe zwischendurch den Abbruch.
- Halte dich an die Grenzen (höchstens 64 gleichzeitige Anfragen; Dateien ≤ 16 MB; Treffer ≤ 1000; LaTeX je Änderung ≤ 4 MB).
- Die vollständige Tabelle der Fehlercodes: [ADDONS-PROTOKOLL.md](ADDONS-PROTOKOLL.md#5-fehlercodes).

---

## 13. Paketieren als `.vtxaddon`

Ein Add-on ist eine **ZIP-Datei mit der Endung `.vtxaddon`**, in deren Stamm `addon.json` liegt (nicht in einem
Unterordner).

**Aufbau eines Pakets:**
```
mein-erstes/                  (Inhalt direkt im Stamm der ZIP-Datei)
├── addon.json
├── main.py
├── visutex_addon.py
└── icons/…                   (optional)
```
Für übersetzte Programme je Plattform eine Datei, z. B. `bin/mein-addon-windows-x64.exe`,
`bin/mein-addon-linux-x64`, `bin/mein-addon-linux-arm64`, und ein `run` mit einem Eintrag je Plattform (Abschnitt 4).
Auf jeder Zielplattform bauen; nur Plattformen eintragen, für die du ein Programm mitlieferst (für alle anderen zeigt
VisuTeX „Nicht für diese Plattform verfügbar“). Wer nur eine Plattform bedient: `"default": { "command": "bin/mein-addon${exe}" }`.

**Erzeugen – in VisuTeX (empfohlen):** *Datei → Add-ons* → beim Add-on **Als Add-on-Datei exportieren …**. Das ergibt
`<id>-<version>.vtxaddon`, speichert die Ausführungsrechte mit und lässt versteckte Dateien aus.

**Von Hand:**
```powershell
# Windows (PowerShell), aus dem Ordner mein-erstes\ heraus: erst als .zip packen, dann umbenennen
Compress-Archive -Path .\mein-erstes\* -DestinationPath mein-erstes-1.0.0.zip -Force
Rename-Item mein-erstes-1.0.0.zip mein-erstes-1.0.0.vtxaddon
```
```bash
# Linux: aus dem Ordner heraus, der addon.json enthält (-X lässt Zusatzattribute weg, die Rechte bleiben erhalten)
cd mein-erstes && zip -r -X ../mein-erstes-1.0.0.vtxaddon . -x '.*' && cd ..
```
VisuTeX lehnt beim Installieren Pakete ab, die Pfade mit `..`, absolute Pfade, Backslashes in Dateinamen, Verknüpfungen
(Symlinks) oder Setuid-/Setgid-Rechte enthalten, sowie Pakete über 200 MB. Dateien mit Ausführungsrecht bekommen unter
Linux Rechte `755`, alle anderen `644`; die Startdateien aus `run` werden automatisch ausführbar gemacht. Entstehen beim
Packen mit PowerShell Backslashes in den Namen, nimm den Export aus der Verwaltung **[zu prüfen: Verhalten von
`Compress-Archive` je PowerShell-Version]**.

**Prüfliste vor dem Weitergeben:** siehe Abschnitt 16.

**Aktualisieren:** Dieselbe `id`, höhere `version`. Beim Installieren zeigt VisuTeX, was sich geändert hat (neue Befehle,
Ereignisse, geänderter Startbefehl), beendet den laufenden Prozess **vor** dem Ersetzen der Dateien und startet ihn danach
neu, wenn „Code aktiv“ an war.

**Entfernen:** Die Verwaltung fragt „Einstellungen und Daten des Add-ons ebenfalls löschen?“ (Vorgabe **Behalten**).

---

## 14. Versionen und Kompatibilität

- `apiVersion` im Manifest = die Host-API, die du nutzt (`"1.0"`). **Neue** Methoden, Felder, Ereignisse und Fehlercodes
  bringen nur die Nebenversion (`1.1`); **nichts** wird innerhalb der Hauptversion umbenannt, entfernt oder
  umgedeutet. Ein Add-on mit `apiVersion` 1.n startet nur, wenn VisuTeX mindestens 1.n bietet. Mit `app.info.apiVersion`
  kannst du zur Laufzeit prüfen, was verfügbar ist.
- `minAppVersion` sperrt zu alte VisuTeX-Versionen (SemVer); `version` ist deine eigene Versionsnummer.
- **Unbekannte Felder in Nachrichten musst du ignorieren**, damit spätere Nebenversionen dein Add-on nicht stören.
- Eine neue Hauptversion kommt nur, wenn sie unvermeidbar ist; die alte wird dann weiter unterstützt. Abkündigungen stehen
  mit Datum in [ADDONS-PROTOKOLL.md](ADDONS-PROTOKOLL.md#7-versionen-und-änderungsprotokoll).
- **Ältere VisuTeX-Versionen** (vor der Unterstützung von Add-ons mit Code) kennen `run` nicht: Sie installieren ein
  Code-Add-on höchstens als „leeres“ Add-on und führen **nie** Code aus – harmlos, aber ohne Funktion. Neuere Versionen
  lehnen Manifeste mit unbekannten Feldern verständlich ab, statt sie halb zu laden.
- Bis zum Einfrieren der Host-API 1.0 gilt „Vorabversion – kann sich noch ändern“.

---

## 15. Plattformhinweise: Windows und Linux

**Windows**
- Python: Start über `py -3` (der Python-Starter aus der Installation von python.org) – das ist der Weg, der in den
  Beispielen steht. `.bat`/`.cmd` sind als Startbefehl verboten; nimm `py`, `node` oder eine `.exe`.
- Das Add-on startet **ohne Konsolenfenster**; Ausgaben gehören in stderr oder `$/log`.
- Pfade mit Leerzeichen sind unproblematisch, weil `args` keine Shell durchläuft; baue Pfade im Code mit den
  Pfad-Funktionen deiner Sprache zusammen. Unter Windows wird Groß/Klein in Projektpfaden nicht unterschieden.
- Unsignierte selbst gebaute `.exe`-Dateien können einen Virenscanner auslösen; signiere sie oder liefere Quelltext mit.
- Konsolenkodierung: Schreibe Bytes in UTF-8 (die SDK-Dateien tun das) bzw. setze `PYTHONIOENCODING=utf-8`.

**Linux** (alle Distributionen)
- Python heißt meist `python3`, Node kommt aus der Paketquelle der Distribution; beides wird über `PATH` gefunden
  (`requires` meldet, wenn es fehlt).
- Selbst gebaute Programme brauchen Ausführungsrecht (`chmod +x` vor dem Packen; VisuTeX setzt es für Startdateien aus
  `run` beim Installieren zusätzlich). Baue für jede Architektur, die du anbietest (`linux-x64`, `linux-arm64`).
- Im **AppImage** bereinigt VisuTeX `LD_LIBRARY_PATH` & Co. vor dem Start deines Add-ons; setze selbst keine
  Bibliothekspfade auf AppImage-Ordner. **Flatpak/Snap**-Versionen von Python oder Node erreichen Dateien u. U. nur
  eingeschränkt **[zu prüfen]**.
- `settings.json` im Daten-Ordner ist nur für den Nutzer lesbar (`0600`).
- Dateisysteme unterscheiden Groß/Klein: `Bild.png` ≠ `bild.png`.

**Beides:** Keine absoluten, rechnerspezifischen Pfade im Paket (kein `C:\Users\…`, kein `/home/…`); benutze `${addonDir}`,
`${dataDir}` und `project.*`. macOS ist noch nicht unterstützt.

---

## 16. Checkliste vor dem Weitergeben

- [ ] `addon.json` enthält `apiVersion`, `run` für alle Plattformen, die du unterstützt, und `requires` für Python/Node.
- [ ] Keine absoluten Pfade, keine `.bat`/`.cmd`, kein `${os}`/`${arch}` im `command`.
- [ ] Läuft mit dem Probe-Host (`probehost.py`) ohne Meldung – und einmal in VisuTeX, in **beiden Ansichten** (Visuell
  und Code) und mit zwei Fenstern.
- [ ] Alle Änderungen mit `revision`; `RevisionConflict`, `WrongMode`, `UserDeclined`, `Cancelled` und `Unsupported` sind
  behandelt.
- [ ] Reagiert sauber auf `shutdown`; hängt sich nie in einer Endlosschleife auf.
- [ ] Schreibt nichts auf stdout außer Protokoll; Meldungen gehen nach stderr oder `$/log`.
- [ ] Keine Daten ungefragt versendet; Geheimnisse nur als `secret`; nichts außerhalb von Projekt- und Daten-Ordner geschrieben.
- [ ] Beschreibung nennt klar, was das Add-on tut und ob es das Netz oder externe Programme benutzt.
- [ ] Als `.vtxaddon` exportiert, auf einem zweiten Rechner (und unter Linux, wenn du es zusagst) installiert,
  eingeschaltet und ausprobiert.
- [ ] Quelltext liegt offen im Paket (bei Programmen: wo der Quelltext zu finden ist).

---

### Offene Stellen dieser Anleitung ([zu prüfen])
- Wirkung des Entwicklermodus auf absolute Startpfade im Manifest (Abschnitt 11).
- Ob für neue Befehle im Manifest *Neu starten* genügt oder *Neu laden* nötig ist (Abschnitt 11).
- `Compress-Archive` und Backslashes je PowerShell-Version (Abschnitt 13).
- Zugriff von Flatpak-/Snap-Interpretern auf Projektdateien (Abschnitt 15).
- Alle Aussagen zu Linux sind ohne Linux-Testlauf aus dem Code abgeleitet.
