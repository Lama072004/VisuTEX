// Beispiel-Add-on „Abkürzungen“ (Node >= 18, nur eingebaute Module).
//
// Zeigt: `document.get` mit Revision, `document.find`, `ui.confirm`, `document.editLatex` mit
// Rückfall auf `document.replaceBlocks` (bei mehrdeutigem Text), Umgang mit `RevisionConflict`
// und das Ereignis `compileFinished` mit `compile.messages`.
// `visutex-addon.mjs` ist das SDK aus `docs/addon-beispiel/sdk/` (hier als Kopie).

import { Addon, Codes, RpcError } from "./visutex-addon.mjs";

const addon = new Addon();

// Nur Fließtext-Blöcke anfassen (keine Formeln, Code, TikZ, Rohblöcke)
const TEXT_TYPES = new Set(["paragraph", "heading", "list", "quote"]);

// [Muster, Ersetzung]: nur Schreibweisen ohne schmales Leerzeichen werden ersetzt
const ABKUERZUNGEN = [
  [/\bz\.[ ~]?B\./g, "z.\\,B."],
  [/\bd\.[ ~]?h\./g, "d.\\,h."],
  [/\bu\.[ ~]?a\./g, "u.\\,a."],
  [/\bs\.[ ~]?o\./g, "s.\\,o."],
  [/\bs\.[ ~]?u\./g, "s.\\,u."],
  [/\bi\.[ ~]?d\.[ ~]?R\./g, "i.\\,d.\\,R."],
];

/** Neuer LaTeX-Text eines Blocks und Zahl der Ersetzungen. */
export function vereinheitliche(latex) {
  let anzahl = 0;
  let text = latex;
  for (const [muster, ersatz] of ABKUERZUNGEN) {
    text = text.replace(muster, () => {
      anzahl += 1;
      return ersatz;
    });
  }
  return { text, anzahl };
}

/** Blöcke mit Änderungen: [{index, alt, neu, anzahl}] samt aktueller Revision. */
async function plane(window) {
  const antwort = await addon.call("document.get", { window, format: "blocks" });
  const aenderungen = [];
  for (const block of antwort.blocks ?? []) {
    if (!TEXT_TYPES.has(block.type) || !block.latex) continue;
    const { text, anzahl } = vereinheitliche(block.latex);
    if (anzahl > 0) aenderungen.push({ index: block.index, alt: block.latex, neu: text, anzahl });
  }
  return { revision: antwort.revision, aenderungen };
}

async function ersetze(window, aenderung, revision) {
  try {
    // Bevorzugt: genau diese Stelle ändern. `oldText` muss im LaTeX einmalig sein.
    const antwort = await addon.call("document.editLatex", {
      window,
      revision,
      oldText: aenderung.alt.trimEnd(),
      newText: aenderung.neu.trimEnd(),
    });
    return antwort.revision;
  } catch (fehler) {
    if (!(fehler instanceof RpcError) || (fehler.code !== Codes.AMBIGUOUS && fehler.code !== Codes.SPANS_BLOCKS)) throw fehler;
    // Mehrdeutig (zwei gleiche Absätze): den Block über seinen Index ersetzen
    const antwort = await addon.call("document.replaceBlocks", {
      window,
      revision,
      fromBlock: aenderung.index,
      toBlock: aenderung.index,
      latex: aenderung.neu,
    });
    return antwort.revision;
  }
}

addon.command("vereinheitlichen", async (ctx) => {
  for (let versuch = 0; versuch < 2; versuch += 1) {
    const { revision, aenderungen } = await plane(ctx.window);
    if (aenderungen.length === 0) {
      await addon.call("ui.notify", { level: "info", text: "Keine Abkürzungen zum Vereinheitlichen gefunden." });
      return { changed: 0 };
    }
    const stellen = aenderungen.reduce((summe, a) => summe + a.anzahl, 0);
    const antwort = await addon.call("ui.confirm", {
      window: ctx.window,
      title: "Abkürzungen vereinheitlichen",
      text: `${stellen} Stelle(n) in ${aenderungen.length} Absatz/Absätzen erhalten ein schmales Leerzeichen („z.\\,B.“). Fortfahren?`,
      confirm: "Vereinheitlichen",
      cancel: "Abbrechen",
    });
    if (!antwort.confirmed) return { changed: 0 };
    let aktuell = revision;
    try {
      // Von hinten nach vorn: Blockindizes der noch offenen Änderungen bleiben gültig
      for (const aenderung of [...aenderungen].reverse()) {
        if (ctx.signal.aborted) throw new RpcError(Codes.CANCELLED, "Abgebrochen.");
        aktuell = await ersetze(ctx.window, aenderung, aktuell);
      }
    } catch (fehler) {
      if (fehler instanceof RpcError && fehler.code === Codes.REVISION_CONFLICT && versuch === 0) continue; // neu lesen
      throw fehler;
    }
    await addon.call("ui.notify", { level: "info", text: `${stellen} Abkürzung(en) vereinheitlicht.` });
    return { changed: stellen };
  }
  throw new RpcError(Codes.REVISION_CONFLICT, "Das Dokument hat sich während der Arbeit geändert. Bitte noch einmal versuchen.");
});

addon.on("compileFinished", async (params) => {
  const { messages = [] } = await addon.call("compile.messages", { window: params.window });
  const warnungen = messages.filter((meldung) => meldung.severity === "warning").length;
  await addon.call("ui.notify", {
    level: warnungen > 0 ? "warning" : "info",
    text: warnungen > 0 ? `Kompilieren fertig: ${warnungen} Warnung(en).` : "Kompilieren fertig: keine Warnungen.",
  });
});

await addon.run();
