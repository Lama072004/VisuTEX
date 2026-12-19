# Beispiel: Wortzähler (Python)

Ein Add-on mit Code in **Python 3.8 oder neuer** – ohne `pip`, nur die Standardbibliothek.

**Was es tut:** Der Befehl *Wörter zählen* (Reiter *Add-ons*, Befehlspalette) zeigt die Wörter je Abschnitt in einem
Dialog (mit Knopf *Kopieren*). Nach jedem Speichern aktualisiert das Add-on einen Eintrag in der Statuszeile
(„1 234 Wörter“). Die *Mindestlänge eines Worts* lässt sich in der Add-on-Verwaltung einstellen.

**Was es zeigt:** Befehl (`command.execute`), `document.get` (Blockliste), `ui.message`, `ui.statusItem`,
Einstellungen (`settings`), das Ereignis `documentSaved`, Fehlerbehandlung (`Unsupported`, wenn der Folien-Editor offen ist).

## Dateien
| Datei | Zweck |
|---|---|
| `addon.json` | Manifest: Start je Plattform (`py -3` unter Windows, `python3` unter Linux), `requires`, Befehl, Ereignis, Einstellung |
| `main.py` | das Add-on |
| `visutex_addon.py` | Kopie des SDK aus `../sdk/` (muss neben `main.py` liegen) |

## Ohne VisuTeX ausprobieren
Im Ordner `docs/addon-beispiel`:
```
python sdk/probehost.py python-wortzaehler --command zaehlen
python sdk/probehost.py python-wortzaehler --event documentSaved --setting mindestlaenge=4 --verbose
```
Der Probe-Host startet das Add-on wie VisuTeX, beantwortet die Host-Methoden mit Attrappen (kleines Beispieldokument,
oder mit `--doc meine.tex` ein eigenes) und zeigt Dialoge und Statuszeile als Text.

## In VisuTeX installieren
1. *Datei → Add-ons → Aus Ordner installieren …* und den Ordner `python-wortzaehler` wählen (alternativ die Dateien
   direkt im Stamm eines ZIP packen, Endung `.vtxaddon`, und *Aus Datei installieren …* benutzen).
2. Nach der Sicherheitsabfrage läuft der Code erst, wenn du ihn in der Verwaltung ausdrücklich einschaltest
   („Code aktiv“) – das Add-on läuft mit deinen Rechten, also vorher in `main.py` lesen, was es tut.

Fehlt Python, zeigt VisuTeX beim Einschalten „Python 3.8 oder neuer nicht gefunden“ statt eines kryptischen Fehlers.
