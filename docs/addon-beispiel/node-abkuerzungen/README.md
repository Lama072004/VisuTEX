# Beispiel: Abkürzungen vereinheitlichen (Node.js)

Ein Add-on mit Code in **Node.js 18 oder neuer** – ohne `npm install`, nur eingebaute Module.

**Was es tut:** Der Befehl *Abkürzungen vereinheitlichen* (nur in der visuellen Ansicht) ersetzt „z.B.“, „d.h.“,
„u.a.“, „s.o.“, „s.u.“ und „i.d.R.“ durch die Schreibweise mit schmalem Leerzeichen („z.\,B.“). Vorher fragt es mit
einem Dialog nach. Nach jedem Kompilieren meldet es die Zahl der Warnungen.

**Was es zeigt:** `document.get` mit Revision, `document.editLatex` mit Rückfall auf `document.replaceBlocks`
(Fehler `Ambiguous`), Umgang mit `RevisionConflict` (neu lesen, einmal wiederholen), `ui.confirm`, das Ereignis
`compileFinished` mit `compile.messages`, Abbruch über `ctx.signal`. Jede Änderung ist **ein Undo-Schritt** in
VisuTeX (Strg+Z nimmt sie zurück).

Bewusst einfach: Es ersetzt nur in Fließtext-Blöcken (Absatz, Überschrift, Liste, Zitat), nicht in Formeln, Code oder TikZ.

## Dateien
| Datei | Zweck |
|---|---|
| `addon.json` | Manifest: Start `node main.mjs`, `requires` (Node), Befehl, Ereignis |
| `main.mjs` | das Add-on |
| `visutex-addon.mjs` | Kopie des SDK aus `../sdk/` (muss neben `main.mjs` liegen) |

## Ohne VisuTeX ausprobieren
Im Ordner `docs/addon-beispiel` (der Probe-Host ist ein Python-Skript, startet aber das Node-Add-on):
```
python sdk/probehost.py node-abkuerzungen --command vereinheitlichen
python sdk/probehost.py node-abkuerzungen --event compileFinished --verbose
```
Mit `--answer nein` lehnt die Attrappe die Rückfrage ab; `--doc meine.tex` nimmt ein eigenes Dokument.

## In VisuTeX installieren
*Datei → Add-ons → Aus Ordner installieren …* (oder die Dateien als ZIP mit der Endung `.vtxaddon` packen, direkt im
Stamm, und *Aus Datei installieren …*), danach in der Verwaltung den Code ausdrücklich einschalten („Code aktiv“).
Das Add-on läuft mit deinen Rechten – vorher `main.mjs` lesen.
