# SDK-Dateien und Probe-Host für Add-ons mit Code

Kleine Dateien **zum Kopieren** in dein eigenes Add-on (MIT-Lizenz, Kopfkommentar enthalten). Sie sprechen das
Protokoll der Host-API 1.0: JSON-RPC 2.0, **eine Nachricht je Zeile (NDJSON)** über stdin/stdout.

| Datei | Sprache | Voraussetzung |
|---|---|---|
| `visutex_addon.py` | Python | 3.8 oder neuer, nur Standardbibliothek |
| `visutex-addon.mjs` | Node.js (ES-Modul) | 18 oder neuer, nur eingebaute Module |
| `../../../addons/sdk-rust/visutex-addon` | Rust | Crate im Repository (Pfad-Abhängigkeit), nur `serde_json` |
| `probehost.py` | Python | Probe-Host zum Testen **ohne VisuTeX** |

Jedes SDK übernimmt: Zeilen lesen und schreiben (UTF-8), `initialize`/`initialized`/`shutdown`/`exit`/`ping`,
Anfragen an VisuTeX mit Zuordnung der Antworten, Befehle (nebenläufig, abbrechbar), Ereignisse (nacheinander) und
Fehler als `RpcError` mit den Codes der Host-API. **Wichtig:** stdout gehört dem Protokoll; `print()` bzw.
`console.log()` werden auf stderr umgeleitet, Meldungen für Menschen gehören nach stderr oder in `$/log`.

## Python
```python
from visutex_addon import Addon

addon = Addon()

@addon.command("hallo")
def hallo(ctx):                        # ctx.window, ctx.args, ctx.cancelled
    addon.call("ui.notify", text="Hallo!")

@addon.on("documentSaved")
def gespeichert(params):
    addon.log("info", params.get("path"))

addon.run()
```

## Node.js
```js
import { Addon } from "./visutex-addon.mjs";
const addon = new Addon();
addon.command("hallo", async (ctx) => { await addon.call("ui.notify", { text: "Hallo!" }); });
addon.on("documentSaved", (params) => addon.log("info", params.path));
await addon.run();
```

## Probe-Host (`probehost.py`)
Startet das Add-on aus dem Manifest, spricht `initialize`/`initialized`, beantwortet die Methoden `app.info`,
`window.list`, `document.*`, `selection.*`, `compile.*`, `project.*`, `ui.*`, `settings.*`, `commands.*` mit
**Attrappen** (kleines Beispieldokument oder `--doc datei.tex`; Projektordner `--project ordner`), löst Befehle
(`--command`) und Ereignisse (`--event`) aus und beendet das Add-on mit `shutdown`/`exit`.

```
python probehost.py <Add-on-Ordner> --command zaehlen
python probehost.py <Add-on-Ordner> --event documentSaved --setting mindestlaenge=3 --verbose
python probehost.py <Add-on-Ordner> --command datum --run target/debug/rust-hallo.exe
python probehost.py <Add-on-Ordner> --command zaehlen --json      # maschinenlesbare Zusammenfassung
```

| Option | Wirkung |
|---|---|
| `--command ID` | Befehl auslösen (mehrfach möglich); `--arg SCHLÜSSEL=WERT` gibt `args` mit |
| `--event NAME[:JSON]` | Ereignis senden – **nur wenn es im Manifest unter `events` steht**, wie im echten Host |
| `--answer ANTWORT` | Antwort auf den nächsten Dialog: Knopfnummer (`ui.message`) bzw. `ja`/`nein` (`ui.confirm`, Ersetzungsvorschau) |
| `--setting K=V` | Einstellung überschreiben (Vorgaben kommen aus dem Manifest) |
| `--run PROGRAMM …` | Startbefehl statt des Manifests (z. B. frisch gebautes Rust-Programm) |
| `--frist S`, `--warte S` | Wartezeit auf Antworten bzw. Pause nach Ereignissen |
| `--verbose` | alle Nachrichten in beide Richtungen zeigen |
| `--json` | nur eine JSON-Zusammenfassung ausgeben (Befehlsergebnisse, Aufrufe, Dialoge, Dokument, Probleme) |

Der Exit-Code ist 0, wenn alle Befehle gelungen sind und keine Protokollverletzung auffiel (Text auf stdout,
Host-API-Anfrage vor `initialized`, fehlendes `apiVersion`, `shutdown` ohne Antwort, Prozess beendet sich nicht).

**Grenzen der Attrappe:** Sie prüft die Form der Nachrichten, nicht alle Regeln des echten Hosts. Es gibt kein
Fenster, keine Fristen, keinen Undo-Verlauf, keinen Ansichtswechsel (immer visuell), keine echte Blockzerlegung
(einfache Absätze und `\section`-Überschriften) und kein Kompilieren (`compile.run` meldet immer Erfolg).
Dialoge werden als Text ausgegeben und mit Vorgaben beantwortet. Ein Add-on, das hier läuft, muss in VisuTeX trotzdem
einmal ausprobiert werden. Für Python wird immer der Interpreter genommen, der den Probe-Host gestartet hat.
