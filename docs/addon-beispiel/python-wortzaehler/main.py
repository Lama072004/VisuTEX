# Beispiel-Add-on „Wörter zählen“ (Python 3, nur Standardbibliothek).
#
# Zeigt: Befehl, `document.get` (Blöcke), `ui.message`, Einstellungen, Ereignis `documentSaved`
# und einen Eintrag in der Statuszeile. Die Datei `visutex_addon.py` ist das SDK aus
# `docs/addon-beispiel/sdk/` (zum Kopieren gedacht; hier als Kopie neben dieser Datei).

import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from visutex_addon import Addon, Codes, RpcError  # noqa: E402

addon = Addon()

WORT = re.compile(r"\w+", re.UNICODE)


def mindestlaenge():
    try:
        return max(1, int(addon.settings.get("mindestlaenge", 1)))
    except (TypeError, ValueError):
        return 1


def zaehle(text, minimum):
    return sum(1 for wort in WORT.findall(text) if len(wort) >= minimum)


def tausender(zahl):
    """1234 -> „1 234“ (geschütztes Leerzeichen)."""
    return "{:,}".format(zahl).replace(",", " ")


def abschnitte(bloecke, minimum):
    """Wörter je Abschnitt: [(Überschrift, Wörter)], Text vor der ersten Überschrift = „(Anfang)“."""
    ergebnis = [["(Anfang)", 0]]
    for block in bloecke:
        if block.get("type") == "heading":
            ergebnis.append([block.get("text", "").strip() or "(ohne Titel)", 0])
        else:
            ergebnis[-1][1] += zaehle(block.get("text", ""), minimum)
    if ergebnis[0][1] == 0 and len(ergebnis) > 1:
        ergebnis.pop(0)  # nichts vor der ersten Überschrift
    return ergebnis


def lade_bloecke(window=None):
    params = {"format": "blocks"}
    if window:
        params["window"] = window
    antwort = addon.call("document.get", **params)
    return antwort.get("blocks", [])


def statuszeile(window=None):
    summe = sum(wort for _, wort in abschnitte(lade_bloecke(window), mindestlaenge()))
    addon.call("ui.statusItem", id="woerter", text="%s Wörter" % tausender(summe),
               tooltip="Wörter laut Wortzähler (Mindestlänge %d)" % mindestlaenge(), level="info",
               command="zaehlen")
    return summe


@addon.command("zaehlen")
def woerter_zaehlen(ctx):
    try:
        zeilen = abschnitte(lade_bloecke(ctx.window), mindestlaenge())
    except RpcError as fehler:
        if fehler.code == Codes.UNSUPPORTED:  # z. B. Folien-Editor offen
            addon.call("ui.notify", level="warning", text="Hier lassen sich keine Wörter zählen: %s" % fehler.message)
            return {}
        raise
    ctx.check_cancelled()
    breite = max(len(titel) for titel, _ in zeilen)
    tabelle = "\n".join("%s  %6s" % (titel.ljust(breite), tausender(wort)) for titel, wort in zeilen)
    summe = sum(wort for _, wort in zeilen)
    text = "%s\n%s\n%s  %6s" % (tabelle, "-" * (breite + 8), "Summe".ljust(breite), tausender(summe))
    addon.call("ui.message", title="Wörter je Abschnitt", text=text, buttons=["OK"], copyable=True)
    statuszeile(ctx.window)
    return {"words": summe}


@addon.on("documentSaved")
def nach_dem_speichern(params):
    try:
        statuszeile(params.get("window"))
    except RpcError as fehler:
        addon.log("warn", "Statuszeile nicht aktualisiert: %s" % fehler)


addon.run()
