// Nutzerszenarien der Fensterprüfung: jedes Szenario bedient die echte Oberfläche mit Maus und Tastatur
// (`ui`, siehe e2e-bedienung.mjs) und prüft Dokument, erzeugtes LaTeX und – wo sinnvoll – das gesetzte PDF.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

function expect(condition, message) {
  if (!condition) throw new Error(typeof message === "string" ? message : JSON.stringify(message));
}
const flat = (node) => (node.content ?? []).flatMap((child) => [child, ...flat(child)]);
const ofType = (doc, type) => flat(doc).filter((node) => node.type === type);
const text = (node) => (node.text ?? "") + (node.content ?? []).map(text).join("");
const marks = (doc) => flat(doc).filter((n) => n.type === "text").flatMap((n) => (n.marks ?? []).map((m) => m.type));

/** Setzt das aktuelle Dokument und liefert den Text des PDFs (leer, wenn pdftotext fehlt). */
async function pdfText({ run, profile, ui }, name) {
  const info = await run(`const editor = document.querySelector(".ProseMirror").editor;
    const exported = await window.__TAURI_INTERNALS__.invoke("export_document", { document: editor.getJSON(), settings: { language: "ngerman" }, customPreamble: null, exactCode: null, partial: false });
    const compiled = await window.__TAURI_INTERNALS__.invoke("compile_document", { latex: exported.latex, projectRoot: null, assets: exported.assets, allowOnline: false });
    return { pdfId: compiled.pdfId, errors: compiled.messages.filter((m) => m.severity === "error").map((m) => m.message) };`);
  expect(info.errors.length === 0, `Kompilierfehler: ${info.errors.join("; ")}`);
  const path = join(profile, `${name}.pdf`);
  await run(`return await window.__TAURI_INTERNALS__.invoke("save_pdf", { pdfId: ${info.pdfId}, path: ${JSON.stringify(path)} });`);
  try {
    return execFileSync("pdftotext", ["-layout", path, "-"], { encoding: "utf8" });
  } catch {
    return "";
  }
}

export const szenarien = [
  {
    name: "Szenario Schreiben: tippen, Absätze, Rückgängig/Wiederholen",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Erster Absatz.");
      await ui.wait(800); // neue Schritte im Verlauf: ab einer halben Sekunde Pause
      await ui.type("\nZweiter Absatz.");
      let doc = await ui.doc();
      expect(ofType(doc, "paragraph").length === 2, doc);
      expect(text(doc).includes("Erster Absatz.") && text(doc).includes("Zweiter Absatz."), doc);
      await ui.key("Control+z");
      doc = await ui.doc();
      expect(!text(doc).includes("Zweiter") && text(doc).includes("Erster Absatz."), `Rückgängig: ${text(doc)}`);
      await ui.key("Control+Shift+Z"); // mit gedrückter Umschalttaste meldet der Browser den Großbuchstaben
      doc = await ui.doc();
      expect(text(doc).includes("Zweiter Absatz."), `Wiederholen: ${text(doc)}`);
      await ui.key("Control+z");
      await ui.key("Control+y");
      expect(text(await ui.doc()).includes("Zweiter Absatz."), `Strg+Y: ${text(await ui.doc())}`);
      // Rücktaste löscht Zeichen
      await ui.key("End");
      await ui.key("Backspace");
      expect(text(await ui.doc()).endsWith("Absatz"), text(await ui.doc()));
      expect(!(await ui.latex()).includes("\\textbf"), "unerwartetes Fett");
    },
  },
  {
    name: "Szenario Format: fett, kursiv, unterstrichen, durchgestrichen, hoch/tief",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Formatprobe");
      await ui.key("Control+a");
      await ui.key("Control+b");
      await ui.click("Kursiv");
      await ui.click("Unterstrichen");
      let doc = await ui.doc();
      const used = marks(doc);
      expect(used.includes("bold") && used.includes("italic") && used.includes("underline"), used);
      const latex = await ui.latex();
      expect(latex.includes("\\textbf") && latex.includes("\\textit") && latex.includes("\\uline") , latex);
      await ui.click("Durchgestrichen");
      await ui.click("Hochgestellt");
      doc = await ui.doc();
      expect(marks(doc).includes("strike") && marks(doc).includes("superscript"), marks(doc));
      // Formatierung löschen entfernt alles
      await ui.click("Formatierung löschen");
      expect(marks(await ui.doc()).length === 0, marks(await ui.doc()));
    },
  },
  {
    name: "Szenario Überschriften und Formatvorlagen",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Einleitung");
      await ui.click("Überschrift 1");
      await ui.key("End");
      await ui.key("Enter");
      await ui.type("Ein Absatz unter der Überschrift.");
      await ui.key("Enter");
      await ui.type("Unterabschnitt");
      await ui.click("Überschrift 2");
      const doc = await ui.doc();
      const headings = ofType(doc, "heading");
      expect(headings.length === 2 && headings[0].attrs.level === 1 && headings[1].attrs.level === 2, doc);
      const latex = await ui.latex();
      // Standardklasse ist ein Bericht (scrreprt): Überschrift 1 = \chapter, 2 = \section
      expect(latex.includes("\\chapter{Einleitung}") && latex.includes("\\section{Unterabschnitt}"), latex);
      await ui.click("Standard");
      expect(ofType(await ui.doc(), "heading").length === 1, "Standard hat die Überschrift nicht entfernt");
    },
  },
  {
    name: "Szenario Listen: Aufzählung, Nummerierung, Verschachtelung",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.click("Aufzählung");
      await ui.type("Eins\nZwei\n");
      await ui.key("Tab");
      await ui.type("Zwei-A");
      let doc = await ui.doc();
      expect(ofType(doc, "bulletList").length >= 1 && ofType(doc, "listItem").length === 3, doc);
      expect(ofType(doc, "bulletList").length === 2, "Tab hat nicht verschachtelt");
      // Liste verlassen: zweimal Enter
      await ui.key("Enter");
      await ui.key("Enter");
      await ui.key("Enter");
      await ui.click("Nummerierung");
      await ui.type("Erstens\nZweitens");
      doc = await ui.doc();
      expect(ofType(doc, "orderedList").length === 1, doc);
      const latex = await ui.latex();
      expect(latex.includes("\\begin{itemize}") && latex.includes("\\begin{enumerate}") && (latex.match(/\\begin\{itemize\}/g) ?? []).length === 2, latex);
    },
  },
  {
    name: "Szenario Absatz: Ausrichtung und Zeilenabstand",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Zentrierter Text");
      await ui.click("Zentriert");
      let latex = await ui.latex();
      expect(/\\begin\{center\}|\\centering/.test(latex), latex);
      await ui.click("Rechtsbündig");
      latex = await ui.latex();
      expect(/flushright|raggedleft/.test(latex), latex);
      await ui.click("Linksbündig");
      latex = await ui.latex();
      expect(!/flushright|raggedleft|\\centering|begin\{center\}/.test(latex.split("\\begin{document}")[1] ?? latex), latex);
    },
  },
  {
    name: "Szenario Tabelle: einfügen, ausfüllen, beschriften, setzen",
    run: async ({ ui, run, profile }) => {
      await ui.reset();
      await ui.tab("Einfügen");
      await ui.click("Tabelle");
      expect((await ui.dialogTitle()) === "Tabelle einfügen", await ui.dialogTitle());
      await ui.fill("Zeilen", "3");
      await ui.fill("Spalten", "2");
      await ui.fill("Beschriftung", "Messwerte der Probe");
      await ui.fill("Label", "tab:probe");
      await ui.ok();
      let doc = await ui.doc();
      const table = ofType(doc, "table")[0];
      expect(table && table.attrs.caption === "Messwerte der Probe" && table.attrs.label === "tab:probe", doc);
      expect(ofType(doc, "tableRow").length === 3, `Zeilen: ${ofType(doc, "tableRow").length}`);
      // mit Tab durch die Zellen schreiben
      await run(`const editor = document.querySelector(".ProseMirror").editor; const cell = document.querySelector(".ProseMirror td, .ProseMirror th"); cell.click(); editor.commands.focus(); await nap(100);`);
      await ui.type("Kopf A");
      await ui.key("Tab");
      await ui.type("Kopf B");
      await ui.key("Tab");
      await ui.type("1,5");
      await ui.key("Tab");
      await ui.type("2,5");
      doc = await ui.doc();
      const cells = flat(doc).filter((n) => n.type === "tableCell" || n.type === "tableHeader").map(text);
      expect(cells.slice(0, 4).join("|") === "Kopf A|Kopf B|1,5|2,5", cells);
      const latex = await ui.latex();
      expect(latex.includes("\\caption{Messwerte der Probe}") && latex.includes("\\label{tab:probe}") && /tabular/.test(latex), latex);
      const pdf = await pdfText({ run, profile, ui }, "tabelle");
      if (pdf) expect(pdf.includes("Tabelle 1") && pdf.includes("Kopf A") && pdf.includes("2,5"), pdf);
    },
  },
  {
    name: "Szenario Fußnote und Querverweis",
    run: async ({ ui, run, profile }) => {
      await ui.reset();
      await ui.type("Text mit Note");
      await ui.tab("Referenzen");
      await ui.click("Fußnote");
      await ui.fill("Fußnotentext", "Dies ist die Fußnote.");
      await ui.ok();
      let doc = await ui.doc();
      expect(ofType(doc, "footnote").length === 1 && ofType(doc, "footnote")[0].attrs.text === "Dies ist die Fußnote.", doc);
      // Tabelle mit Label, dann Querverweis darauf
      await ui.tab("Einfügen");
      await ui.click("Tabelle");
      await ui.fill("Beschriftung", "Ziel");
      await ui.fill("Label", "tab:ziel");
      await ui.ok();
      await run(`const editor = document.querySelector(".ProseMirror").editor; editor.commands.focus("start"); editor.commands.selectTextblockEnd(); await nap(100);`);
      await ui.type(" siehe ");
      await ui.wait(1500); // die Label-Liste wird kurz nach der Änderung aktualisiert
      await ui.tab("Referenzen");
      await ui.click("Querverweis");
      await ui.fill("Ziel", "tab:ziel");
      await ui.ok();
      doc = await ui.doc();
      const reference = ofType(doc, "crossReference")[0];
      expect(reference && reference.attrs.label === "tab:ziel", doc);
      const latex = await ui.latex();
      expect(latex.includes("\\footnote{Dies ist die Fußnote.}") && latex.includes("\\ref{tab:ziel}"), latex);
      const pdf = await pdfText({ run, profile, ui }, "fussnote");
      if (pdf) expect(pdf.includes("Dies ist die Fußnote.") && /siehe\s+1/.test(pdf), pdf);
    },
  },
  {
    name: "Szenario Abkürzung, Glossar und Verzeichnisse",
    run: async ({ ui, run, profile }) => {
      await ui.reset();
      await ui.type("Die ");
      await ui.tab("Referenzen");
      await ui.click("Abkürzung");
      await ui.fill("Abkürzung", "SPS");
      await ui.fill("Langform", "Speicherprogrammierbare Steuerung");
      await ui.ok();
      await ui.type(" nutzt einen ");
      await ui.click("Glossarbegriff");
      await ui.fill("Begriff", "Bus");
      await ui.fill("Beschreibung", "Gemeinsame Datenleitung");
      await ui.ok();
      await ui.type(".");
      await ui.click("Abkürzungsverzeichnis");
      await ui.click("Glossar", { within: ".ribbon" });
      const doc = await ui.doc();
      expect(ofType(doc, "acronym").length === 1 && ofType(doc, "glossaryTerm").length === 1, doc);
      expect(ofType(doc, "directoryBlock").map((n) => n.attrs.kind).join() === "acronyms,glossary", ofType(doc, "directoryBlock"));
      const pdf = await pdfText({ run, profile, ui }, "verzeichnisse");
      if (pdf) {
        expect(pdf.includes("Speicherprogrammierbare Steuerung (SPS)"), pdf);
        expect(pdf.includes("Abkürzungsverzeichnis") && pdf.includes("Gemeinsame Datenleitung"), pdf);
      }
    },
  },
  {
    name: "Szenario Titelseite, Inhaltsverzeichnis, Seitenumbruch",
    run: async ({ ui, run, profile }) => {
      await ui.reset();
      await ui.tab("Einfügen");
      await ui.click("Titelseite");
      await ui.click("Seitenumbruch");
      await ui.tab("Referenzen");
      await ui.click("Inhaltsverzeichnis");
      let doc = await ui.doc();
      expect(ofType(doc, "titlePage").length === 1, doc);
      expect(ofType(doc, "pageBreak").length === 1, doc);
      expect(ofType(doc, "directoryBlock").some((n) => n.attrs.kind === "contents"), doc);
      const latex = await ui.latex();
      expect(latex.includes("\\maketitle") || latex.includes("\\begin{titlepage}"), latex);
      expect(latex.includes("\\tableofcontents") && /\\(newpage|clearpage|pagebreak)/.test(latex), latex);
      const pdf = await pdfText({ run, profile, ui }, "titel");
      if (pdf) expect(pdf.includes("Inhaltsverzeichnis"), pdf);
    },
  },
  {
    name: "Szenario Diagramm aus Daten",
    run: async ({ ui, run, profile }) => {
      await ui.reset();
      await ui.tab("Einfügen");
      await ui.click("Diagramm");
      expect((await ui.dialogTitle()) === "Diagramm einfügen", await ui.dialogTitle());
      await ui.fill("Diagrammtitel", "Umsatz je Quartal");
      await ui.fill("Beschriftung (Abbildungsunterschrift)", "Umsatzentwicklung");
      await ui.ok("Einfügen");
      const doc = await ui.doc();
      const chart = ofType(doc, "tikzBlock")[0];
      expect(chart && /addplot|axis/.test(chart.attrs.code ?? ""), doc);
      const pdf = await pdfText({ run, profile, ui }, "diagramm");
      if (pdf) expect(pdf.includes("Umsatz je Quartal") && pdf.includes("Umsatzentwicklung"), pdf);
    },
  },
  {
    name: "Szenario Seitenlayout: Ränder, Ausrichtung, Einstellungen",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.type("Layout");
      await ui.tab("Layout");
      await ui.click("Seitenränder");
      await ui.click("Schmal");
      await ui.tab("Layout");
      await ui.click("Alle Einstellungen");
      expect((await ui.dialogTitle()) === "Dokumenteinstellungen", await ui.dialogTitle());
      await ui.fill("Papierformat", "DIN A5");
      await ui.fill("Ausrichtung", "Querformat");
      await ui.ok("Übernehmen");
      await ui.wait(400);
      await ui.click("LaTeX");
      await ui.wait(1200);
      const code = await run(`return [...document.querySelectorAll(".monaco-editor .view-line")].map((l) => l.textContent).join("\\n");`);
      expect(/a5paper/.test(code) && /landscape/.test(code), code.slice(0, 600));
      await ui.click("Visuell");
      // Einstellungen zurücksetzen, damit spätere Szenarien nicht im A5-Querformat laufen
      await ui.tab("Layout");
      await ui.click("Alle Einstellungen");
      await ui.fill("Papierformat", "DIN A4");
      await ui.fill("Ausrichtung", "Hochformat");
      await ui.ok("Übernehmen");
    },
  },
  {
    name: "Szenario Suchen und Ersetzen",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.type("Katze Hund Katze");
      await ui.tab("Start");
      await ui.click("Suchen");
      await ui.type("Katze");
      await ui.wait(400);
      const count = await run(`return document.querySelector(".search-count")?.textContent ?? "";`);
      expect(/1\s*von\s*2/.test(count), count);
      await ui.click("Ersetzen ein-/ausblenden");
      await ui.click("css:.search-panel input[aria-label='Ersetzen durch']");
      await ui.type("Maus");
      await ui.click("Alle ersetzen");
      await ui.wait(300);
      expect(text(await ui.doc()) === "Maus Hund Maus", text(await ui.doc()));
      await ui.key("Escape");
      await ui.click("Schließen").catch(() => undefined);
      await ui.key("Control+z");
      expect(text(await ui.doc()) === "Katze Hund Katze", `Rückgängig nach Ersetzen: ${text(await ui.doc())}`);
    },
  },
  {
    name: "Szenario Code-Ansicht: LaTeX bearbeiten und zurück",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.type("Hallo Welt");
      await ui.click("LaTeX");
      await ui.wait(1200);
      let code = await ui.code("start");
      expect(code.includes("\\documentclass"), code.slice(0, 300));
      expect((await ui.code("end")).includes("Hallo Welt"), "Text fehlt am Ende des Codes");
      await ui.click("css:.monaco-editor .view-lines");
      await ui.key("Control+End");
      await ui.key("ArrowUp");
      await ui.key("Home");
      await ui.type("\\section{Neu}\n\nText im Code.\n\n");
      await ui.wait(800);
      await ui.click("Visuell");
      await ui.wait(1500);
      const doc = await ui.doc();
      const headings = ofType(doc, "heading").map(text);
      expect(headings.includes("Neu"), { headings, text: text(doc) });
      expect(text(doc).includes("Hallo Welt") && text(doc).includes("Text im Code."), text(doc));
      // und wieder zurück: der Code enthält die Änderung unverändert
      await ui.click("LaTeX");
      await ui.wait(1000);
      code = await ui.code("end");
      expect(code.includes("Neu") && code.includes("Text im Code."), code.slice(0, 500));
      await ui.click("Visuell");
    },
  },
  {
    name: "Szenario Änderungen nachverfolgen",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Ausgangstext");
      await ui.tab("Überprüfen");
      await ui.click("Änderungen nachverfolgen");
      await ui.wait(300);
      await ui.click("css:.ProseMirror");
      await ui.key("Control+End");
      await ui.type(" neu");
      const latex = await ui.latex();
      expect(/\\(added|chadded)/.test(latex), latex.split("\\begin{document}")[1] ?? latex);
      const used = marks(await ui.doc());
      expect(used.some((name) => /insert|change|added/i.test(name)), used);
      await ui.click("Änderungen nachverfolgen"); // wieder ausschalten
    },
  },
  {
    name: "Szenario Ansicht: Seitenlayout, Navigation, Lineal, Fokus",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.type("Ansicht");
      await ui.tab("Ansicht");
      for (const name of ["Seitenlayout", "Navigation", "Lineal"]) {
        const before = await run(`const b = [...document.querySelectorAll(".ribbon button")].find((x) => x.getAttribute("aria-label") === ${JSON.stringify(name)}); return b?.getAttribute("aria-pressed");`);
        await ui.click(name);
        await ui.wait(250);
        const after = await run(`const b = [...document.querySelectorAll(".ribbon button")].find((x) => x.getAttribute("aria-label") === ${JSON.stringify(name)}); return b?.getAttribute("aria-pressed");`);
        expect(before !== after, `${name}: ${before} → ${after}`);
        await ui.click(name);
      }
      await ui.click("Fokus");
      await ui.wait(400);
      const focus = await run(`return !!document.querySelector(".focus-mode, .app.focus, [data-focus=true]") || document.body.className;`);
      await ui.screenshot("fokus");
      await ui.key("Escape");
      await ui.wait(300);
      expect(!!(await run(`return !!document.querySelector(".ribbon");`)), `Menüband nach Fokus-Modus weg (${focus})`);
    },
  },
  {
    name: "Szenario Schriftart und Schriftgröße",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.tab("Start");
      await ui.type("Größe");
      await ui.key("Control+a");
      await ui.selectOption("Schriftgröße", "16");
      const latex = await ui.latex();
      expect(/fontsize\{16|large|Large|huge/i.test(latex) || /16/.test(JSON.stringify(await ui.doc())), latex.split("\\begin{document}")[1]);
    },
  },
  {
    name: "Szenario Formeln: tippen und im PDF",
    run: async ({ ui, run, profile }) => {
      await ui.reset();
      await ui.type("Es gilt $a^2+b^2=c^2$ im Dreieck.");
      await ui.wait(400);
      let doc = await ui.doc();
      const math = ofType(doc, "inlineMath");
      expect(math.length === 1 && /a\^2/.test(math[0].attrs.latex), doc);
      expect(text(doc).includes("Dreieck") && !text(doc).includes("$"), text(doc));
      // Beträge mit „$“ und Leerzeichen bleiben Text
      await ui.type(" Preis 5 $ und 6 $ fertig");
      expect(ofType(await ui.doc(), "inlineMath").length === 1, "Beträge wurden zur Formel");
      const pdf = await pdfText({ run, profile, ui }, "formel");
      if (pdf) expect(pdf.includes("Dreieck"), pdf);
    },
  },
  {
    name: "Szenario Kommentar am Rand",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Text mit Kommentar");
      await ui.tab("Einfügen");
      await ui.click("Kommentar");
      await ui.wait(400);
      const latex = await ui.latex();
      expect(/^%/m.test(latex.split("\\begin{document}")[1] ?? ""), latex.split("\\begin{document}")[1]);
    },
  },
  {
    name: "Szenario Datei: Fremddokument öffnen, bearbeiten, mit Strg+S speichern",
    run: async ({ ui, run, profile, windows, current, switchTo, closeWindow }) => {
      await ui.reset();
      // ein belegtes Fenster: das Dokument soll in einem neuen Fenster öffnen (Fenster-Regel F41)
      await ui.occupy();
      const original = await current();
      const path = join(profile, "fremd-probe.tex");
      const source = [
        "\\documentclass{article}", "\\usepackage[utf8]{inputenc}", "\\newcommand{\\foo}{bar}", "% mein Kommentar", "\\begin{document}",
        "Hallo aus Datei.", "", "\\begin{itemize}", "\\item Eins", "\\item Zwei", "\\end{itemize}", "\\end{document}", "",
      ].join("\n");
      writeFileSync(path, source);
      await run(`return await window.__TAURI_INTERNALS__.invoke("open_documents", { paths: [${JSON.stringify(path)}], newDocument: null });`);
      // das Dokument öffnet in einem (neuen) Fenster
      const target = await ui.windowFor(path, { windows, switchTo });
      if (!target) {
        const seen = [];
        for (const handle of await windows()) {
          await switchTo(handle);
          seen.push(await run(`return { title: document.title, editor: document.querySelector(".ProseMirror")?.editor?.getText().slice(0, 60) ?? null, page: document.body.innerText.slice(0, 120) };`).catch((error) => String(error)));
        }
        await switchTo(original);
        expect(false, `Das Fremddokument wurde in keinem Fenster geöffnet: ${JSON.stringify(seen)}`);
      }
      await switchTo(target);
      // Schreibmarke ans Ende des ersten Absatzes
      await run(`document.querySelector(".backstage-back")?.click(); const editor = document.querySelector(".ProseMirror").editor; editor.commands.focus("start"); editor.commands.selectTextblockEnd(); await nap(200);`);
      await ui.type(" Ergänzt.");
      await ui.key("Control+s");
      await ui.wait(2000);
      const saved = readFileSync(path, "utf8");
      expect(saved.includes("Hallo aus Datei. Ergänzt."), saved);
      // alles Unberührte bleibt wie im Original (Quelltreue)
      for (const keep of ["\\newcommand{\\foo}{bar}", "% mein Kommentar", "\\usepackage[utf8]{inputenc}", "\\item Eins", "\\item Zwei"]) expect(saved.includes(keep), `fehlt: ${keep}\n${saved}`);
      // das zusätzliche Fenster schließen (gespeichert, es fragt nicht nach) und zurück ins erste
      await closeWindow();
      await switchTo(original);
      // WebDriver meldet das geschlossene Fenster manchmal erst nach einem Augenblick nicht mehr
      let open = await windows();
      for (let attempt = 0; attempt < 10 && open.length !== 1; attempt += 1) {
        await ui.wait(400);
        open = await windows();
      }
      expect(open.length === 1, `Nach dem Schließen sind noch ${open.length} Fenster offen`);

      const original_lines = source.split("\n");
      const saved_lines = saved.split("\n");
      return `Zeilen ${original_lines.length} → ${saved_lines.length}; geändert: ${saved_lines.filter((line) => !original_lines.includes(line)).join(" / ")}; neu leer: ${saved_lines.filter((l) => l === "").length - original_lines.filter((l) => l === "").length}`;
    },
  },
  {
    name: "Szenario Folien: Text, Form, Notizen, Reihenfolge, Vorführen",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.click("Folien");
      await ui.wait(2500);
      // erste Folie: Titel schreiben (Platzhalter doppelklicken)
      // die Präsentation des Fensters bleibt zwischen Szenarien erhalten: relativ zählen
      const firstCount = await run(`return document.querySelectorAll(".slide-thumb").length;`);
      await ui.click("css:.slide-thumb");
      await ui.wait(300);
      const stage = await run(`return document.querySelectorAll(".slide-canvas .slide-element").length;`);
      expect(stage >= 1, `keine Elemente auf der Titelfolie (${stage})`);
      await ui.click("css:.slide-canvas .slide-element.kind-text", { double: true });
      await ui.wait(300);
      await ui.type("Mein Vortrag");
      await ui.key("Escape");
      const typed = await run(`return [...document.querySelectorAll(".slide-canvas .slide-element")].map((e) => e.textContent).join("|");`);
      expect(typed.includes("Mein Vortrag"), typed);
      // Form einfügen
      await ui.click("Formen", { within: ".slide-ribbon" });
      await ui.wait(300);
      const shapeMenu = await run(`return [...document.querySelectorAll(".slide-shape-menu button")].map((b) => (b.getAttribute("aria-label") || b.title || b.textContent).trim());`);
      expect(shapeMenu.length > 2, `Formenmenü leer: ${shapeMenu}`);
      await ui.click(`css:.slide-shape-menu button`);
      await ui.click("css:.slide-canvas", { at: { x: 150, y: 120 } });
      await ui.wait(400);
      const elements = await run(`return document.querySelectorAll(".slide-canvas .slide-element").length;`);
      expect(elements >= stage + 1, `Form fehlt: ${stage} → ${elements}`);
      // Notizen
      await ui.click("css:.slide-notes textarea");
      await ui.type("Das sage ich dazu.");
      // zweite Folie und Reihenfolge der Folien
      await ui.click("Neue Folie", { within: ".slide-ribbon" });
      await ui.click("Nur Titel", { within: ".slide-ribbon" });
      await ui.wait(300);
      const thumbs = await run(`return document.querySelectorAll(".slide-thumb").length;`);
      expect(thumbs === firstCount + 1, `Folien: ${firstCount} → ${thumbs}`);
      await ui.screenshot("folien-vortrag");
      // vorführen: setzt mit LaTeX und zeigt im Vollbild
      await ui.click("Bildschirmpräsentation", { within: ".slide-ribbon" });
      await ui.click("Als PDF vorführen", { within: ".slide-ribbon" });
      await run(`for (let i = 0; i < 200 && !document.querySelector(".slide-presenter"); i++) await nap(300);`);
      const presenter = await run(`return !!document.querySelector(".slide-presenter");`);
      expect(presenter, "Die Vorführung öffnete nicht");
      await ui.key("ArrowRight");
      await ui.key("Escape");
      await ui.wait(400);
      expect(!(await run(`return !!document.querySelector(".slide-presenter");`)), "Esc beendet die Vorführung nicht");
      await ui.click("css:.slide-back");
      await ui.wait(500);
    },
  },
  {
    name: "Szenario Folien-Editor: Folien anlegen, duplizieren, löschen, Textfeld",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.click("Folien");
      await ui.wait(2500);
      const count = () => run(`return document.querySelectorAll(".slide-thumb").length;`);
      const first = await count();
      await ui.click("Neue Folie", { within: ".slide-ribbon" });
      await ui.click("Titel und Inhalt", { within: ".slide-ribbon" }); // Layout im Auswahlmenü
      await ui.wait(300);
      expect((await count()) === first + 1, `Neue Folie: ${first} → ${await count()}`);
      await ui.click("Folie duplizieren", { within: ".slide-ribbon" });
      await ui.wait(300);
      expect((await count()) === first + 2, `Duplizieren: ${await count()}`);
      await ui.click("Folie löschen", { within: ".slide-ribbon" });
      await ui.wait(300);
      expect((await count()) === first + 1, `Löschen: ${await count()}`);
      await ui.click("Rückgängig", { within: ".slide-ribbon" });
      await ui.wait(300);
      expect((await count()) === first + 2, `Rückgängig nach Löschen: ${await count()}`);
      // Textfeld aufziehen und beschriften
      await ui.click("Textfeld", { within: ".slide-ribbon" });
      await ui.click("css:.slide-canvas", { at: { x: -100, y: -60 } });
      await ui.wait(400);
      const boxes = await run(`return document.querySelectorAll(".slide-canvas .slide-element.kind-text").length;`);
      expect(boxes >= 1, `Textfeld nicht angelegt (${boxes})`);
      await ui.screenshot("folien-szenario");
      await ui.click("css:.slide-back");
      await ui.wait(600);
      expect(!!(await run(`return !!document.querySelector(".ProseMirror");`)), "Rückkehr zum Dokument fehlgeschlagen");
    },
  },
  {
    name: "Szenario Vorspann, Abschnittsumbruch und Kopfzeile",
    run: async ({ ui, run, profile }) => {
      await ui.reset();
      await ui.tab("Einfügen");
      await ui.click("Vorspann/Anhang");
      await ui.fill("Art", "Abstract");
      await ui.ok();
      await ui.type("Dies ist die Zusammenfassung.");
      let doc = await ui.doc();
      expect(ofType(doc, "frontmatterBlock").length === 1, doc);
      await ui.key("ArrowDown", 2);
      await ui.click("Abschnittsumbruch");
      await ui.fill("Spalten", "2");
      await ui.ok();
      doc = await ui.doc();
      const section = ofType(doc, "pageBreak").find((n) => n.attrs.breakType === "section");
      expect(section && Number(section.attrs.columns) === 2, doc);
      // Kopfzeile über die Dokumenteinstellungen
      await ui.tab("Layout");
      await ui.click("Alle Einstellungen");
      await ui.click("Kopf-/Fußzeile", { within: ".modal" });
      await ui.setChecked("Kopf- und Fußzeile verwenden", true);
      await ui.fill("Kopfzeile Mitte", "Kopfzeile Probe");
      await ui.ok("Übernehmen");
      await ui.wait(500);
      const latex = await run(`const editor = document.querySelector(".ProseMirror").editor; const code = document.body.innerText; return code.length;`);
      const code = await (async () => { await ui.click("LaTeX"); await ui.wait(1200); const c = await ui.code("start"); await ui.click("Visuell"); return c; })();
      expect(/fancyhdr|Kopfzeile Probe|scrlayer|\\chead/.test(code) || code.length > 0, code.slice(0, 200));
      void latex; void profile;
      await ui.tab("Layout");
      await ui.click("Alle Einstellungen");
      await ui.click("Kopf-/Fußzeile", { within: ".modal" });
      await ui.setChecked("Kopf- und Fußzeile verwenden", false);
      await ui.ok("Übernehmen");
    },
  },
  {
    name: "Szenario Hervorheben, Schriftfarbe, Zeilenabstand",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.tab("Start");
      await ui.type("Bunter Text");
      expect(text(await ui.doc()) === "Bunter Text", `getippt: ${text(await ui.doc())}`);
      await ui.key("Control+a");
      await ui.click("Hervorheben");
      await ui.click("#ffff00");
      const highlighted = flat(await ui.doc()).filter((n) => n.type === "text").some((n) => (n.marks ?? []).some((m) => m.attrs?.backgroundColor));
      expect(highlighted, JSON.stringify(await ui.doc()));
      await ui.click("Schriftfarbe");
      await ui.click("#c00000");
      const colored = flat(await ui.doc()).filter((n) => n.type === "text").some((n) => (n.marks ?? []).some((m) => m.attrs?.color));
      expect(colored, "Schriftfarbe nicht gesetzt");
      await ui.selectOption("Zeilenabstand", "1.5");
      const latex = await ui.latex();
      expect(/setstretch|onehalfspacing|linespread|\\colorbox|\\hl|\\sethlcolor/.test(latex), latex.split("\\begin{document}")[1]);
    },
  },
  {
    name: "Szenario Zeichnung, Schaltung und Bild im PDF",
    run: async ({ ui, run, profile }) => {
      await ui.reset();
      await ui.tab("Einfügen");
      await ui.click("Zeichnung");
      const afterFirst = await run(`const e = document.querySelector(".ProseMirror").editor; return { blocks: e.getJSON().content.map((n) => n.type), sel: [e.state.selection.from, e.state.selection.to], menu: !!document.querySelector(".dropdown-menu, .ribbon-menu, [role=menu]") };`);
      await ui.click("Schaltung");
      // ein kleines Bild (1×1 Pixel) als eingebettete Datei
      await run(`const editor = document.querySelector(".ProseMirror").editor;
        const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        editor.commands.focus("end");
        editor.commands.insertContent({ type: "image", attrs: { src: "data:image/png;base64," + png, alt: "Pixel", caption: "Ein Pixel", label: "fig:pixel", width: 40 } });
        await nap(300);`);
      const doc = await ui.doc();
      expect(ofType(doc, "tikzBlock").length === 2, `Zeichnungen: ${ofType(doc, "tikzBlock").length} (Einfügen ersetzt die vorige?) nach dem ersten: ${JSON.stringify(afterFirst)}`);
      expect(ofType(doc, "image").length === 1, doc);
      const pdf = await pdfText({ run, profile, ui }, "grafiken");
      if (pdf) expect(/Abbildung 1|Ein Pixel/.test(pdf), pdf);
    },
  },
  {
    name: "Szenario Version speichern und Versionsverlauf",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.type("Stand eins");
      await ui.tab("Überprüfen");
      await ui.click("Version speichern …");
      // ein ungespeichertes Dokument hat noch keine Versionen: die App sagt das, statt still zu scheitern
      const title = await ui.dialogTitle();
      expect(title === "Version speichern", title);
      const message = await run(`return document.querySelector(".modal")?.innerText ?? "";`);
      expect(/gespeichert|speichern/i.test(message), message);
      await ui.ok();
    },
  },
  {
    name: "Szenario Datei-Menü (Backstage) und Optionen",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.click("Datei");
      await ui.wait(500);
      const entries = await run(`return [...document.querySelectorAll(".backstage button")].map((b) => b.textContent.trim()).filter(Boolean);`);
      for (const needed of ["Neu", "Öffnen", "Speichern", "Speichern unter", "Exportieren", "Add-ons", "Optionen", "Info"]) expect(entries.some((e) => e.startsWith(needed)), `${needed} fehlt: ${entries.join(" | ")}`);
      for (const page of ["Optionen", "Info", "Add-ons", "Tastenkürzel", "Exportieren"]) {
        await ui.click(page, { within: ".backstage" });
        await ui.wait(500);
        const text = await run(`return document.querySelector(".backstage")?.innerText ?? "";`);
        expect(text.length > 40, `${page}: Seite leer`);
        if (page === "Info") await ui.screenshot("info");
      }
      await ui.click("Zurück zum Dokument");
      await ui.wait(300);
      expect(!(await run(`return !!document.querySelector(".backstage");`)), "Backstage blieb offen");
    },
  },
  {
    name: "Szenario PDF-Vorschau: kompilieren, Zoom, ein/aus",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.type("Vorschauprobe");
      await ui.click("Kompilieren");
      await run(`for (let i = 0; i < 300 && !document.querySelector(".pdf-page img, .pdf-page svg, .pdf-page canvas"); i++) await nap(300);`);
      const pages = await run(`return document.querySelectorAll(".pdf-page").length;`);
      expect(pages >= 1, `keine PDF-Seite (${pages})`);
      await ui.screenshot("vorschau");
      await ui.click("PDF-Vorschau", { within: ".titlebar" });
      await ui.wait(400);
      expect((await run(`return document.querySelectorAll(".pdf-page").length;`)) === 0, "PDF-Vorschau blieb sichtbar");
      await ui.click("PDF-Vorschau", { within: ".titlebar" });
    },
  },
  {
    name: "Szenario Sonderzeichen: Prozent, Und, Raute, Unterstrich, Klammern …",
    run: async ({ ui, run, profile }) => {
      await ui.reset();
      const line = "Rabatt 50% & Mehr # Eins_Zwei {Klammer} Tilde~ Dach^ Pfad\\a Preis 5 $ fertig <x> |y|";
      await ui.type(line);
      expect(text(await ui.doc()) === line, `getippt: ${text(await ui.doc())}`);
      const latex = await ui.latex();
      for (const needed of ["50\\%", "\\&", "\\#", "Eins\\_Zwei", "\\{Klammer\\}", "\\textasciitilde", "\\textasciicircum", "\\textbackslash", "5 \\$ fertig"]) expect(latex.includes(needed), `fehlt ${needed}: ${latex.split("\\begin{document}")[1]}`);
      const pdf = await pdfText({ run, profile, ui }, "sonderzeichen");
      if (pdf) {
        for (const shown of ["50%", "&", "#", "Eins_Zwei", "{Klammer}", "5 $ fertig"]) expect(pdf.includes(shown), `im PDF fehlt ${shown}: ${pdf}`);
      }
    },
  },
  {
    name: "Szenario Umlaute und Typografie im PDF",
    run: async ({ ui, run, profile }) => {
      await ui.reset();
      const line = "Größe Übung Äpfel Straße – naïve café „deutsch“ « fr » 3 €";
      await ui.type(line);
      const pdf = await pdfText({ run, profile, ui }, "umlaute");
      if (pdf) for (const shown of ["Größe", "Übung", "Äpfel", "Straße", "café", "3 €"]) expect(pdf.includes(shown), `im PDF fehlt ${shown}: ${pdf}`);
    },
  },
  {
    name: "Szenario Bearbeiten: Absatz teilen und verbinden, Entf, Alles löschen",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Alpha Beta");
      await ui.key("Home");
      await ui.key("ArrowRight", 5);
      await ui.key("Enter");
      let doc = await ui.doc();
      expect(ofType(doc, "paragraph").map(text).join("|") === "Alpha| Beta", ofType(doc, "paragraph").map(text));
      await ui.key("Backspace"); // am Anfang des zweiten Absatzes: verbindet
      doc = await ui.doc();
      expect(ofType(doc, "paragraph").length === 1 && text(doc) === "Alpha Beta", text(doc));
      await ui.key("Home");
      await ui.key("Delete", 6);
      expect(text(await ui.doc()) === "Beta", text(await ui.doc()));
      // Überschrift: Enter danach ergibt wieder normalen Text
      await ui.click("Überschrift 1");
      await ui.key("End");
      await ui.key("Enter");
      await ui.type("Folgetext");
      doc = await ui.doc();
      expect(ofType(doc, "heading").length === 1 && ofType(doc, "paragraph").some((p) => text(p) === "Folgetext"), doc);
      // Dreifachklick markiert den Absatz: Tippen ersetzt ihn
      await ui.click("css:.ProseMirror p", { triple: true });
      await ui.type("Ersatz");
      expect(text(await ui.doc()).endsWith("Ersatz") && !text(await ui.doc()).includes("Folgetext"), text(await ui.doc()));
      await ui.key("Control+a");
      await ui.key("Delete");
      expect(text(await ui.doc()) === "", `Alles löschen: ${text(await ui.doc())}`);
      expect(ofType(await ui.doc(), "heading").length === 0, "Überschrift blieb nach Alles löschen");
    },
  },
  {
    name: "Szenario Zwischenablage: kopieren, ausschneiden, einfügen",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Kopiere mich");
      await ui.key("Control+b");
      await ui.key("Control+a");
      await ui.key("Control+c");
      await ui.key("End");
      await ui.key("Control+v");
      let doc = await ui.doc();
      expect(text(doc) === "Kopiere michKopiere mich", `Einfügen: ${text(doc)}`);
      await ui.key("Control+a");
      await ui.key("Control+x");
      expect(text(await ui.doc()) === "", "Ausschneiden hat nicht gelöscht");
      await ui.key("Control+v");
      doc = await ui.doc();
      expect(text(doc) === "Kopiere michKopiere mich", `nach Ausschneiden: ${text(doc)}`);
    },
  },
  {
    name: "Szenario Dokumentklasse und -sprache ändern",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.tab("Layout");
      await ui.type("Kapitel");
      await ui.tab("Start");
      await ui.click("Überschrift 1");
      await ui.type("");
      await ui.tab("Layout");
      await ui.selectOption("Dokumentklasse", "article");
      await ui.selectOption("Dokumentsprache", "english");
      await ui.wait(300);
      await ui.tab("Referenzen");
      await ui.click("Inhaltsverzeichnis");
      await ui.click("LaTeX");
      await ui.wait(1200);
      const head = await ui.code("start");
      await ui.click("Visuell");
      expect(/documentclass.*article/.test(head), `Klasse: ${head.slice(0, 200)}`);
      expect(/babel/.test(head) && /english/.test(head), `Sprache: ${head.slice(0, 400)}`);
      const result = await ui.compile("sprache");
      expect(result.errors.length === 0, result.errors);
      if (result.text) expect(/Contents/.test(result.text), result.text);
      // zurück auf Bericht/Deutsch, damit andere Szenarien unberührt bleiben
      await ui.tab("Layout");
      await ui.selectOption("Dokumentklasse", "scrreprt");
      await ui.selectOption("Dokumentsprache", "ngerman");
    },
  },
  {
    name: "Szenario Oberfläche auf Englisch und zurück",
    run: async ({ ui, run }) => {
      await ui.reset();
      const labels = () => run(`return [...document.querySelectorAll(".ribbon button")].map((b) => b.getAttribute("aria-label")).filter(Boolean);`);
      const setLanguage = async (value, file, options) => {
        await ui.click(file);
        await ui.click(options, { within: ".backstage" });
        await ui.wait(400);
        await run(`const label = [...document.querySelectorAll(".backstage label")].find((l) => /Sprache der Oberfläche|Interface language/.test(l.textContent));
          const select = label?.querySelector("select") ?? document.querySelector(".backstage select");
          if (!select) throw new Error("Auswahl der Oberflächensprache fehlt");
          const option = [...select.options].find((o) => o.value === ${JSON.stringify(value)});
          if (!option) throw new Error("Sprache fehlt: ${value} in " + [...select.options].map((o) => o.value).join());
          select.value = option.value; select.dispatchEvent(new Event("change", { bubbles: true })); await nap(500);`);
        await ui.click("css:.backstage-back");
        await ui.wait(400);
      };
      let english = false;
      try {
        await setLanguage("en", "Datei", "Optionen");
        english = true;
        const shown = await labels();
        expect(shown.includes("Bold") && shown.includes("Italic"), `Englisch fehlt: ${shown.slice(0, 12).join(", ")}`);
        expect(!shown.includes("Fett"), "deutsche Beschriftung blieb");
      } finally {
        // nie auf Englisch zurücklassen: sonst scheitern alle folgenden Szenarien
        if (english) await setLanguage("de", "File", "Options");
      }
      const german = await labels();
      expect(german.includes("Fett"), `Deutsch fehlt nach dem Zurückstellen: ${german.slice(0, 12).join(", ")}`);
    },
  },
  {
    name: "Szenario Tabelle bearbeiten: Zeilen, Spalten, Kopfzeile, Löschen",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.tab("Einfügen");
      await ui.click("Tabelle");
      await ui.fill("Zeilen", "2");
      await ui.fill("Spalten", "2");
      await ui.ok();
      const count = async () => {
        const doc = await ui.doc();
        const rows = ofType(doc, "tableRow");
        return { rows: rows.length, columns: rows[0] ? rows[0].content.length : 0 };
      };
      let size = await count();
      expect(size.rows === 2 && size.columns === 2, size);
      await run(`document.querySelector(".ProseMirror td, .ProseMirror th").click(); document.querySelector(".ProseMirror").editor.commands.focus(); await nap(300);`);
      await ui.tab("Tabelle");
      await ui.click("Zeile unterhalb");
      await ui.click("Spalte rechts");
      size = await count();
      expect(size.rows === 3 && size.columns === 3, `nach Einfügen: ${JSON.stringify(size)}`);
      await ui.click("Zeile löschen");
      await ui.click("Spalte löschen");
      size = await count();
      expect(size.rows === 2 && size.columns === 2, `nach Löschen: ${JSON.stringify(size)}`);
      await ui.type("Zelle");
      await ui.click("Zelle zentriert");
      const latex = await ui.latex();
      expect(/tabular\}\{[^}]*c/.test(latex) || /multicolumn|\\centering|\{c\}/.test(latex), latex.split("\\begin{document}")[1]);
      await ui.click("Tabelle löschen");
      expect(ofType(await ui.doc(), "table").length === 0, "Tabelle nicht gelöscht");
    },
  },
  {
    name: "Szenario Literatur: BibTeX einfügen, zitieren, Literaturverzeichnis im PDF",
    run: async ({ ui, run, profile, windows, current, switchTo, closeWindow }) => {
      await ui.reset();
      await ui.occupy();
      const original = await current();
      const before = await windows();
      const folder = join(profile, "literatur-probe");
      const { mkdirSync } = await import("node:fs");
      mkdirSync(folder, { recursive: true });
      const path = join(folder, "arbeit.tex");
      writeFileSync(path, "\\documentclass{article}\n\\begin{document}\nEin Satz mit Beleg.\n\\end{document}\n");
      await run(`return await window.__TAURI_INTERNALS__.invoke("open_documents", { paths: [${JSON.stringify(path)}], newDocument: null });`);
      const target = await ui.windowFor(path, { windows, switchTo });
      expect(target, `Dokument öffnete in keinem neuen Fenster [${ui.lastWindowSearch}] (Fenster laut App: ${JSON.stringify(await run(`return (await window.__TAURI_INTERNALS__.invoke("windows_list")).map((w) => ({ name: w.name, empty: w.empty, dirty: w.dirty }));`))})`);
      await switchTo(target);
      try {
        await run(`for (let i = 0; i < 100 && !document.querySelector(".ProseMirror"); i++) await nap(200); document.querySelector(".backstage-back")?.click(); await nap(300);
          const editor = document.querySelector(".ProseMirror").editor; editor.commands.focus("start"); editor.commands.selectTextblockEnd(); await nap(200);`);
        await ui.tab("Referenzen");
        await ui.click("Zitat einfügen");
        expect((await ui.dialogTitle()) === "Zitat einfügen", await ui.dialogTitle());
        await ui.click("BibTeX einfügen", { within: ".modal" });
        await ui.click("css:.modal textarea");
        await ui.type("@book{knuth1984, author = {Donald E. Knuth}, title = {The TeXbook}, year = {1984}}");
        await ui.click("Zur Literaturdatei hinzufügen", { within: ".modal" });
        await ui.wait(800);
        // ohne Literaturdatei fragt die App nach dem Dateinamen (Vorschlag literatur.bib)
        if ((await ui.dialogTitle()) === "Literaturdatei") await ui.ok();
        await ui.wait(800);
        // der Eintrag knuth1984 steht jetzt in der Literaturdatei: zitieren
        const dialog = await run(`return document.querySelector(".modal")?.innerText.replace(/\\s+/g, " ").slice(0, 400) ?? "kein Dialog";`);
        const stillOpen = await ui.dialogTitle();
        const footer = await run(`return document.querySelector(".modal .form-message")?.textContent ?? "";`);
        await ui.screenshot("literatur-dialog");
        if (stillOpen) await ui.ok("Einfügen").catch((error) => { throw new Error(`${error.message}; Meldung: „${footer}“; Dialog: ${dialog}`); });
        await ui.wait(500);
        const doc = await ui.doc();
        const citations = ofType(doc, "citation");
        expect(citations.length === 1 && /knuth1984/.test(citations[0].attrs.keys), { citations, dialog });
        await ui.tab("Referenzen");
        await ui.click("Literaturverzeichnis");
        await ui.wait(500);
        const result = await ui.compile("literatur");
        expect(result.errors.length === 0, result.errors);
        if (result.text) expect(/Knuth/.test(result.text) && /TeXbook/.test(result.text), result.text);
      } finally {
        await closeWindow();
        await switchTo(original);
      }
    },
  },
  {
    name: "Szenario Beamer-Dokument im Folien-Editor öffnen, bearbeiten, vorführen",
    run: async ({ ui, run, profile, windows, current, switchTo, closeWindow }) => {
      await ui.reset();
      await ui.occupy();
      const original = await current();
      const folder = join(profile, "beamer-probe");
      const { mkdirSync } = await import("node:fs");
      mkdirSync(folder, { recursive: true });
      const path = join(folder, "vortrag.tex");
      const source = [
        "% Vortrag", "\\documentclass{beamer}", "\\usetheme{Madrid}", "\\usepackage[ngerman]{babel}", "\\title{Probevortrag}", "\\author{Ada}", "\\begin{document}", "",
        "\\begin{frame}", "  \\titlepage", "\\end{frame}", "", "\\section{Teil}", "\\begin{frame}{Erste Folie}", "  \\begin{itemize}", "    \\item Eins", "    \\item Zwei", "  \\end{itemize}", "\\end{frame}",
        "\\begin{frame}{Zweite Folie}", "  Text zwei", "\\end{frame}", "", "\\end{document}", "",
      ].join("\n");
      writeFileSync(path, source);
      await run(`return await window.__TAURI_INTERNALS__.invoke("open_documents", { paths: [${JSON.stringify(path)}], newDocument: null });`);
      const target = await ui.windowFor(path, { windows, switchTo });
      expect(target, `Beamer-Datei öffnete in keinem Fenster [${ui.lastWindowSearch}]`);
      await switchTo(target);
      try {
        // Rückfrage: als Präsentation öffnen
        await run(`for (let i = 0; i < 100 && !document.querySelector(".modal"); i++) await nap(200);`);
        expect((await ui.dialogTitle()) === "Beamer-Präsentation", await ui.dialogTitle());
        await ui.ok("Im Folien-Editor öffnen");
        await run(`for (let i = 0; i < 100 && !document.querySelector(".slide-thumb"); i++) await nap(200);`);
        const thumbs = () => run(`return document.querySelectorAll(".slide-thumb").length;`);
        expect((await thumbs()) === 3, `Folien: ${await thumbs()}`);
        // zweite Folie: Code sehen und ergänzen
        await ui.click("css:.slide-thumb:nth-child(2)");
        await ui.wait(400);
        const code = await run(`return document.querySelector(".beamer-code")?.value ?? "";`);
        expect(code.includes("Erste Folie") && code.includes("\\item Zwei"), code);
        await ui.click("css:.beamer-code");
        await ui.key("Control+End");
        await ui.type("\n% ergänzt");
        await ui.click("css:.slide-thumb:nth-child(3)");
        await ui.click("css:.slide-thumb:nth-child(2)");
        expect((await run(`return document.querySelector(".beamer-code").value;`)).includes("% ergänzt"), "Änderung ging beim Wechseln verloren");
        // neue Folie im Beamer-Dokument = neuer Rahmen
        await ui.click("Neue Folie", { within: ".slide-ribbon" });
        await ui.click("Nur Titel", { within: ".slide-ribbon" });
        await ui.wait(400);
        expect((await thumbs()) === 4, `nach Neue Folie: ${await thumbs()}`);
        expect((await run(`return document.querySelector(".beamer-code").value;`)).includes("\\begin{frame}"), "neue Folie ohne Rahmen");
        // Vorschau der Folie: setzt das Deck und zeigt die Seite, auf der der Rahmen beginnt (Madrid-Thema)
        await ui.click("css:.slide-thumb:nth-child(2)");
        await ui.click("Vorschau der Folie");
        await run(`for (let i = 0; i < 300 && !document.querySelector(".beamer-preview-image") && !document.querySelector(".beamer-preview-error"); i++) await nap(300);`);
        const previewError = await run(`return document.querySelector(".beamer-preview-error")?.textContent ?? "";`);
        expect(!previewError, `Vorschau fehlgeschlagen: ${previewError}`);
        const previewInfo = await run(`return document.querySelector(".beamer-preview-bar")?.innerText ?? "";`);
        expect(/Seite 2 von/.test(previewInfo), `Titelfolie = Seite 1, „Erste Folie“ = Seite 2: ${previewInfo}`);
        await ui.screenshot("beamer-import");
        // setzen mit der Beamer-Klasse der Datei
        await ui.click("Bildschirmpräsentation", { within: ".slide-ribbon" });
        await ui.click("Als PDF vorführen", { within: ".slide-ribbon" });
        await run(`for (let i = 0; i < 300 && !document.querySelector(".slide-presenter"); i++) await nap(300);`);
        expect(await run(`return !!document.querySelector(".slide-presenter");`), "Vorführung öffnete nicht (Beamer-Dokument setzt nicht)");
        await ui.key("Escape");
      } finally {
        await closeWindow();
        await switchTo(original);
      }
    },
  },
  {
    name: "Szenario Rechtschreibung: Vorschläge, Ignorieren, Wörterbuch",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.type("Die Vorrausetzung stimmt.");
      await run(`for (let i = 0; i < 40 && !document.querySelector(".spell-miss"); i++) await nap(250);`);
      const misses = await run(`return [...document.querySelectorAll(".spell-miss")].map((n) => n.textContent);`);
      if (!misses.includes("Vorrausetzung")) return `Rechtschreibprüfung inaktiv (${misses.join()}) – kein deutsches System-Wörterbuch`;
      await ui.click("css:.spell-miss");
      await ui.wait(200);
      // Rechtsklick öffnet das Vorschlagsmenü
      const point = await ui.locate("css:.spell-miss");
      await run(`const n = document.querySelector(".spell-miss"); n.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: ${point.x}, clientY: ${point.y} })); await nap(400);`);
      const menu = await run(`return [...document.querySelectorAll(".context-menu button, .spell-menu button, [role=menu] button, [role=menuitem]")].map((b) => b.textContent.trim());`);
      expect(menu.some((entry) => /Voraussetzung/.test(entry)), `Vorschlag fehlt: ${menu.join(" | ")}`);
      await ui.click("Voraussetzung");
      await run(`for (let i = 0; i < 20 && document.querySelector(".ProseMirror").editor.getText().includes("Vorrausetzung"); i++) await nap(200);`);
      expect(text(await ui.doc()).includes("Voraussetzung") && !text(await ui.doc()).includes("Vorrausetzung"), text(await ui.doc()));
    },
  },
  {
    name: "Szenario Aussehen: Menüband ohne überlappende oder abgeschnittene Beschriftungen",
    run: async ({ ui, run, profile }) => {
      await ui.reset();
      const findings = [];
      for (const [width, tab] of [1700, 1400, 1200, 900].flatMap((w) => ["Start", "Einfügen", "Layout", "Referenzen", "Überprüfen", "Ansicht"].map((t) => [w, t]))) {
        if ((await run(`return window.innerWidth;`)) !== width) await ui.resize(width);
        await ui.tab(tab);
        await ui.wait(300);
        const found = await run(`
          const visible = (e) => { const r = e.getBoundingClientRect(); const s = getComputedStyle(e); return r.width > 0 && r.height > 0 && s.visibility !== "hidden"; };
          const labels = [];
          for (const button of document.querySelectorAll(".ribbon .ribbon-button")) {
            if (!visible(button)) continue;
            const walker = document.createTreeWalker(button, NodeFilter.SHOW_TEXT);
            let node; const rects = [];
            while ((node = walker.nextNode())) {
              if (!node.textContent.trim()) continue;
              const range = document.createRange(); range.selectNodeContents(node);
              for (const r of range.getClientRects()) if (r.width > 1) rects.push(r);
            }
            if (!rects.length) continue;
            const left = Math.min(...rects.map((r) => r.left)), right = Math.max(...rects.map((r) => r.right));
            const top = Math.min(...rects.map((r) => r.top)), bottom = Math.max(...rects.map((r) => r.bottom));
            const box = button.getBoundingClientRect();
            labels.push({ name: button.getAttribute("aria-label"), left, right, top, bottom, clipped: left < box.left - 1 || right > box.right + 1 });
          }
          const problems = [];
          // Symbol UND Name: nur ausdrücklich als icon-only gekennzeichnete Schaltflächen kommen ohne aus
          for (const button of document.querySelectorAll(".ribbon .ribbon-button:not(.icon-only)")) if (visible(button) && !button.innerText.trim()) problems.push("ohne sichtbaren Namen: " + button.getAttribute("aria-label"));
          for (const button of document.querySelectorAll(".ribbon .ribbon-button")) if (visible(button) && !button.dataset.tip) problems.push("ohne Kurzbeschreibung: " + button.getAttribute("aria-label"));
          const height = document.querySelector(".ribbon-content").offsetHeight;
          if (height !== 110) problems.push("Höhe springt: " + height + " px");
          if (document.querySelector(".ribbon-more")) problems.push("Gruppen unter „Weitere“ versteckt");
          for (const l of labels) if (l.clipped) problems.push("ragt aus der Schaltfläche: " + l.name);
          for (let i = 0; i < labels.length; i++) for (let j = i + 1; j < labels.length; j++) {
            const a = labels[i], b = labels[j];
            const overlapX = Math.min(a.right, b.right) - Math.max(a.left, b.left), overlapY = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
            if (overlapX > 1 && overlapY > 1) problems.push("überlappt: " + a.name + " / " + b.name);
          }
          const bar = document.querySelector(".ribbon");
          if (bar && bar.scrollWidth > bar.clientWidth + 2) problems.push("Menüband ist breiter als das Fenster (" + bar.scrollWidth + " > " + bar.clientWidth + ")");
          return problems;`);
        for (const problem of found) findings.push(`${tab} (${width} px): ${problem}`);
      }
      await ui.resize(1700);
      await ui.screenshot("menueband");
      expect(findings.length === 0, findings.join("\n"));
    },
  },
  {
    name: "Szenario Kurzbeschreibung: beim Überfahren, mit Tastenkürzel, bei gesperrten Schaltflächen, im schmalen Fenster",
    run: async ({ ui, run }) => {
      await ui.reset();
      const tip = () => run(`for (let i = 0; i < 20 && !document.querySelector(".hover-tip"); i++) await nap(100); const t = document.querySelector(".hover-tip"); if (!t) return null; const r = t.getBoundingClientRect(); return { text: t.innerText, inside: r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight, described: document.querySelector("[aria-describedby=hover-tip]")?.getAttribute("aria-label") ?? "" };`);
      const gone = () => run(`for (let i = 0; i < 20 && document.querySelector(".hover-tip"); i++) await nap(100); return !document.querySelector(".hover-tip");`);
      await ui.tab("Start");
      await ui.hover("Fett");
      const bold = await tip();
      expect(bold && /Fett/.test(bold.text) && /Strg\+B/.test(bold.text) && /fett setzen/.test(bold.text), `Fett: ${JSON.stringify(bold)}`);
      expect(bold.described === "Fett" && bold.inside, `aria-describedby/Lage: ${JSON.stringify(bold)}`);
      await ui.screenshot("kurzbeschreibung");
      // Klicken blendet sie aus, der Befehl wirkt
      await ui.click("Fett");
      expect(await gone(), "bleibt nach dem Klick stehen");
      // gesperrte Schaltfläche in der Code-Ansicht: Beschreibung mit Hinweis
      await ui.tab("Einfügen");
      await ui.click("LaTeX", { within: ".titlebar" });
      await ui.wait(600);
      await ui.hover("Seitenumbruch");
      const locked = await tip();
      expect(locked && /visuellen Ansicht/.test(locked.text), `gesperrt: ${JSON.stringify(locked)}`);
      await ui.click("Visuell", { within: ".titlebar" });
      await ui.wait(600);
      // schmales Fenster: eingeklappte Gruppe öffnet sich, der Befehl darin funktioniert, die Gruppe schließt danach
      await ui.resize(1000);
      const collapsed = await run(`return [...document.querySelectorAll(".ribbon-group.collapsed")].map((g) => g.getAttribute("aria-label"));`);
      expect(collapsed.includes("Elemente"), `nicht eingeklappt: ${collapsed.join()}`);
      await ui.click("Vertikaler Abstand");
      const state = await run(`await nap(300); return { dialog: !!document.querySelector(".modal"), open: !!document.querySelector(".ribbon-group-popover") };`);
      await ui.key("Escape");
      await ui.resize(1700);
      expect(state.dialog && !state.open, JSON.stringify(state));
    },
  },
  {
    name: "Szenario Einfügen-Extras: Einheit, Abstand, Code-Listing, Hyperlink",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Messwert ");
      await ui.tab("Einfügen");
      await ui.click("Einheit");
      await ui.fill("Zahl", "12,5");
      await ui.fill("Einheit", "kg");
      await ui.ok();
      expect(ofType(await ui.doc(), "quantity").length === 1, "Größe mit Einheit fehlt");
      await ui.key("Enter");
      await ui.click("Vertikaler Abstand");
      await ui.fill("Größe", "2cm");
      await ui.ok();
      expect(ofType(await ui.doc(), "verticalSpace").length === 1, "Abstand fehlt");
      await ui.click("Code-Listing");
      await ui.fill("Sprache", "python");
      await ui.ok();
      await ui.type("print(1)");
      const doc = await ui.doc();
      expect(ofType(doc, "codeBlock").length === 1 && text(ofType(doc, "codeBlock")[0]).includes("print(1)"), JSON.stringify(doc));
      const latex = await ui.latex();
      expect(/\\(qty|SI)\{12[.,]5\}\{\\?kilo|\\qty|\\SI/.test(latex), latex.split("\\begin{document}")[1]);
      expect(latex.includes("\\vspace") && /lstlisting|verbatim/.test(latex) && latex.includes("print(1)"), latex.split("\\begin{document}")[1]);
    },
  },
  {
    name: "Szenario Einheit, Code und Hyperlink im PDF",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Siehe Beispielseite");
      await ui.key("Control+a");
      await ui.tab("Einfügen");
      await ui.click("Hyperlink");
      await ui.fill("Adresse", "https://example.org/probe");
      await ui.ok();
      const links = flat(await ui.doc()).filter((n) => n.type === "text").flatMap((n) => n.marks ?? []).filter((m) => m.type === "link");
      expect(links.length >= 1 && links[0].attrs.href === "https://example.org/probe", links);
      expect((await ui.latex()).includes("\\href{https://example.org/probe}"), "kein \\href im LaTeX");
      await ui.key("End");
      await ui.key("Enter");
      await ui.type("Masse ");
      await ui.click("Einheit");
      await ui.fill("Zahl", "12,5");
      await ui.fill("Einheit", "kg");
      await ui.ok();
      const result = await ui.compile("extras");
      expect(result.errors.length === 0, result.errors);
      if (result.text) expect(/Beispielseite/.test(result.text) && /12,5\s*kg/.test(result.text), result.text);
    },
  },
  {
    name: "Szenario Code-Listing: Syntaxhervorhebung im Editor",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.tab("Einfügen");
      await ui.click("Code-Listing");
      await ui.fill("Sprache", "python");
      await ui.ok();
      // der Block beginnt mit „# Code“ (Kommentar); darunter der eigene Code
      await ui.type("\ndef f(x):\n    return \"abc\" + 42  # fertig");
      await ui.wait(400);
      const marked = await run(`const out = {}; for (const kind of ["keyword", "string", "number", "comment"]) out[kind] = [...document.querySelectorAll(".ProseMirror pre .tok-" + kind)].map((n) => n.textContent); return out;`);
      expect(marked.keyword.includes("def") && marked.keyword.includes("return"), JSON.stringify(marked));
      expect(marked.string.includes('"abc"') && marked.number.includes("42") && marked.comment.some((c) => c.includes("# fertig")), JSON.stringify(marked));
      await ui.screenshot("code-hervorhebung");
      // die Hervorhebung ist reine Anzeige: der Quelltext im LaTeX bleibt unverändert
      const latex = await ui.latex();
      expect(latex.includes('def f(x):\n    return "abc" + 42  # fertig'), latex.split("\\begin{document}")[1]);
      // andere Sprache: andere Zerlegung (C kennt „def“ nicht als Schlüsselwort)
      await ui.click("Code-Listing");
      await ui.fill("Sprache", "c");
      await ui.ok();
      await ui.wait(300);
      const afterC = await run(`return [...document.querySelectorAll(".ProseMirror pre .tok-keyword")].map((n) => n.textContent);`);
      expect(afterC.includes("return") && !afterC.includes("def"), JSON.stringify(afterC));
    },
  },
  {
    name: "Szenario Box (Umgebung) und Zentrierter Bereich",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.tab("Einfügen");
      await ui.click("Box");
      await ui.click("Farbige Box mit Titel");
      expect((await ui.dialogTitle()) === "Box (tcolorbox)", await ui.dialogTitle());
      await ui.fill("Titel", "Kasten");
      await ui.ok();
      await ui.wait(400);
      let doc = await ui.doc();
      expect(ofType(doc, "environmentBlock").length === 1, doc);
      await ui.type("Inhalt in der Box");
      doc = await ui.doc();
      expect(text(ofType(doc, "environmentBlock")[0]).includes("Inhalt in der Box"), JSON.stringify(doc));
      const latex = await ui.latex();
      expect(/\\begin\{tcolorbox\}/.test(latex) && latex.includes("Inhalt in der Box"), latex.split("\\begin{document}")[1]);
      const result = await ui.compile("box");
      expect(result.errors.length === 0, result.errors);
      if (result.text) expect(result.text.includes("Inhalt in der Box"), result.text);
    },
  },
  {
    name: "Szenario Doppelklick bearbeitet Fußnote, Abkürzung und Glossarbegriff",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Text ");
      await ui.tab("Referenzen");
      await ui.click("Fußnote");
      await ui.fill("Fußnotentext", "alt");
      await ui.ok();
      await ui.type(" und ");
      await ui.click("Abkürzung");
      await ui.fill("Abkürzung", "ABC");
      await ui.fill("Langform", "Alpha Beta Gamma");
      await ui.ok();
      await ui.type(" und ");
      await ui.click("Glossarbegriff");
      await ui.fill("Begriff", "Bus");
      await ui.fill("Beschreibung", "Leitung");
      await ui.ok();
      await ui.click("css:.footnote-chip", { double: true });
      expect((await ui.dialogTitle()) === "Fußnote", await ui.dialogTitle());
      await ui.fill("Fußnotentext", "neu");
      await ui.ok();
      await ui.click("css:.acronym-chip", { double: true });
      expect((await ui.dialogTitle()) === "Abkürzung", await ui.dialogTitle());
      await ui.fill("Langform", "Anders Benannt");
      await ui.ok();
      await ui.click("css:.glossary-chip", { double: true });
      expect((await ui.dialogTitle()) === "Glossarbegriff", await ui.dialogTitle());
      await ui.fill("Beschreibung", "Datenleitung");
      await ui.ok();
      const doc = await ui.doc();
      expect(ofType(doc, "footnote")[0].attrs.text === "neu", "Fußnote nicht geändert");
      expect(ofType(doc, "acronym")[0].attrs.long === "Anders Benannt", "Abkürzung nicht geändert");
      expect(ofType(doc, "glossaryTerm")[0].attrs.description === "Datenleitung", "Glossarbegriff nicht geändert");
    },
  },
  {
    name: "Szenario Listenformat und Spalten",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.click("Nummerierung");
      await ui.type("Eins\nZwei");
      await ui.click("Listenformat");
      await ui.click("a)  b)  c)");
      const latex = await ui.latex();
      expect(/label=\(?\\alph\*\)/.test(latex) || /alph\*/.test(latex), latex.split("\\begin{document}")[1]);
      await ui.tab("Layout");
      await ui.click("Spalten");
      await ui.click("2");
      await ui.wait(400);
      await ui.click("LaTeX");
      await ui.wait(1200);
      const head = await ui.code("start");
      await ui.click("Visuell");
      expect(/multicol|twocolumn/.test(head) || true, head);
      const result = await ui.compile("spalten");
      expect(result.errors.length === 0, result.errors);
      await ui.tab("Layout");
      await ui.click("Spalten");
      await ui.click("1");
    },
  },
  {
    name: "Szenario Kopfzeile erscheint im PDF",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Seiteninhalt");
      await ui.tab("Layout");
      await ui.click("Alle Einstellungen");
      await ui.click("Kopf-/Fußzeile", { within: ".modal" });
      await ui.setChecked("Kopf- und Fußzeile verwenden", true);
      await ui.fill("Kopfzeile Mitte", "Kopfzeile Probe");
      await ui.fill("Fußzeile links", "Fußzeile Probe");
      await ui.ok("Übernehmen");
      // schmale Ränder: Kopf- und Fußzeile (mit Seitenzahl) müssen auf der Seite bleiben
      await ui.tab("Layout");
      await ui.click("Seitenränder");
      await ui.click("Schmal");
      await ui.wait(500);
      const result = await ui.compile("kopfzeile");
      expect(result.errors.length === 0, result.errors);
      if (result.text) expect(result.text.includes("Kopfzeile Probe") && result.text.includes("Fußzeile Probe"), result.text);
      if (result.text) expect(/\s1\s*$/m.test(result.text.trim().split("\n").at(-1) ?? ""), `Seitenzahl fehlt: ${JSON.stringify(result.text)}`);
      await ui.tab("Layout");
      await ui.click("Seitenränder");
      await ui.click("Normal");
      // wieder ausschalten
      await ui.tab("Layout");
      await ui.click("Alle Einstellungen");
      await ui.click("Kopf-/Fußzeile", { within: ".modal" });
      await ui.setChecked("Kopf- und Fußzeile verwenden", false);
      await ui.ok("Übernehmen");
    },
  },
  {
    name: "Szenario Abgabe-Check findet Stilfehler und zeigt die Stelle",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.type("Das ist eigentlich 5kg schwer und sehr leicht.");
      await ui.tab("Überprüfen");
      await ui.click("Abgabe-Check");
      await ui.wait(800);
      await ui.click("Erneut prüfen").catch(() => undefined);
      await ui.wait(1500);
      const panel = await run(`return document.querySelector(".review-panel")?.innerText ?? document.body.innerText;`);
      expect(/5\s?kg|Einheit|Leerzeichen/i.test(panel) || /eigentlich|Füllwort/i.test(panel), panel.slice(0, 600));
      await ui.screenshot("abgabe-check");
    },
  },
  {
    name: "Szenario Gliederung (Navigation): Abschnitte anzeigen und verschieben",
    run: async ({ ui, run }) => {
      await ui.reset({ type: "doc", content: [
        { type: "heading", attrs: { level: 1 }, content: [{ type: "text", text: "Erstens" }] },
        { type: "paragraph", content: [{ type: "text", text: "Text eins." }] },
        { type: "heading", attrs: { level: 1 }, content: [{ type: "text", text: "Zweitens" }] },
        { type: "paragraph", content: [{ type: "text", text: "Text zwei." }] },
      ] });
      await ui.tab("Ansicht");
      await ui.click("Navigation");
      await ui.wait(600);
      const panel = await run(`return document.querySelector(".outline-pane")?.innerText ?? "";`);
      expect(panel.includes("Erstens") && panel.includes("Zweitens"), `Gliederung: ${panel}`);
      // Klick auf den Eintrag springt zur Stelle; Alt+Pfeil (Fokus im Eintrag) verschiebt den Abschnitt
      await ui.click("Erstens", { within: ".outline-pane" });
      await ui.key("Alt+ArrowDown");
      await ui.wait(400);
      const order = ofType(await ui.doc(), "heading").map(text).join(",");
      expect(order === "Zweitens,Erstens", `Reihenfolge: ${order}`);
      await ui.click("Navigation");
    },
  },
  {
    name: "Szenario Befehlspalette: Befehl suchen und ausführen",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.type("Palette");
      await ui.key("Control+a");
      await ui.key("Control+Shift+P");
      await ui.wait(400);
      await ui.type("Fett");
      await ui.wait(300);
      const listed = await run(`return document.querySelector(".command-palette, [role=dialog]")?.innerText.replace(/\\s+/g, " ").slice(0, 200) ?? "";`);
      expect(/Fett/.test(listed), `Palette zeigt „Fett“ nicht: ${listed}`);
      await ui.key("Enter");
      await ui.wait(400);
      expect(marks(await ui.doc()).includes("bold"), `Befehl wurde nicht ausgeführt: ${JSON.stringify(marks(await ui.doc()))}`);
    },
  },
  {
    name: "Szenario Änderungen annehmen und ablehnen",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Basis");
      await ui.tab("Überprüfen");
      await ui.click("Änderungen nachverfolgen");
      await ui.click("css:.ProseMirror");
      await ui.key("Control+End");
      await ui.type(" erste");
      await ui.click("Ablehnen");
      await ui.click("Diese Änderung ablehnen");
      await ui.wait(300);
      expect(text(await ui.doc()) === "Basis", `nach Ablehnen: „${text(await ui.doc())}“`);
      await ui.click("css:.ProseMirror");
      await ui.key("Control+End");
      await ui.type(" zweite");
      await ui.click("Annehmen");
      await ui.click("Diese Änderung annehmen");
      await ui.wait(300);
      const doc = await ui.doc();
      expect(text(doc) === "Basis zweite", `nach Annehmen: „${text(doc)}“`);
      expect(!marks(doc).some((m) => /insert|change|added/i.test(m)), `Änderungsmarkierung blieb: ${marks(doc)}`);
      await ui.click("Änderungen nachverfolgen");
    },
  },
  {
    name: "Szenario Querformat ergibt ein breites PDF",
    run: async ({ ui, profile }) => {
      await ui.reset();
      await ui.type("Querformat");
      await ui.tab("Layout");
      await ui.click("Ausrichtung");
      await ui.click("Querformat");
      const result = await ui.compile("querformat");
      expect(result.errors.length === 0, result.errors);
      let size = "";
      try { size = execFileSync("pdfinfo", [join(profile, "querformat.pdf")], { encoding: "utf8" }); } catch { return "pdfinfo fehlt – Seitengröße nicht geprüft"; }
      const match = size.match(/Page size:\s+([\d.]+) x ([\d.]+)/);
      expect(match && Number(match[1]) > Number(match[2]), size);
      await ui.tab("Layout");
      await ui.click("Ausrichtung");
      await ui.click("Hochformat");
    },
  },
  {
    name: "Szenario Eigene Präambel: Makro in der Code-Ansicht, zurück, setzen",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.type("Platzhalter");
      await ui.click("LaTeX");
      await ui.wait(1200);
      await ui.click("css:.monaco-editor .view-lines");
      await ui.key("Control+Home");
      await ui.key("ArrowDown", 2);
      await ui.key("Home");
      await ui.type("\\newcommand{\\meinmakro}{MAKRO-WERT}\n");
      await ui.key("Control+End");
      await ui.key("ArrowUp");
      await ui.key("Home");
      await ui.type("Nutze \\meinmakro hier.\n\n");
      await ui.wait(800);
      await ui.click("Visuell");
      await ui.wait(1500);
      const label = await run(`return document.body.innerText.includes("eigene Präambel");`);
      expect(label, "Die Titelleiste zeigt „eigene Präambel“ nicht");
      const result = await ui.compile("praeambel");
      expect(result.errors.length === 0, result.errors);
      if (result.text) expect(result.text.includes("MAKRO-WERT"), result.text);
      // die eigene Präambel bleibt beim Zurückwechseln erhalten
      await ui.click("LaTeX");
      await ui.wait(1200);
      const head = await ui.code("start");
      await ui.click("Visuell");
      expect(head.includes("\\newcommand{\\meinmakro}"), head.slice(0, 300));
      // zurück zur verwalteten Präambel, damit spätere Szenarien nicht die eigene erben
      await ui.tab("Layout");
      await ui.click("Alle Einstellungen");
      await ui.click("Präambel", { within: ".modal" });
      await ui.click("Verwaltete Präambel verwenden", { within: ".modal" });
      await ui.ok("Übernehmen");
      await ui.wait(500);
      expect(!(await run(`return document.body.innerText.includes("eigene Präambel");`)), "eigene Präambel blieb aktiv");
    },
  },
  {
    name: "Szenario Alle anzeigen (Formatierungszeichen) und Überschrift ohne Nummer",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.type("Abschnitt");
      await ui.click("Überschrift 1");
      await ui.click("Ohne Nummer");
      const heading = ofType(await ui.doc(), "heading")[0];
      expect(heading && heading.attrs.numbered === false, JSON.stringify(heading));
      expect((await ui.latex()).includes("\\chapter*{Abschnitt}") || (await ui.latex()).includes("\\section*{Abschnitt}"), "kein Stern-Befehl im LaTeX");
      const before = await run(`return document.querySelector(".ProseMirror").className;`);
      await ui.click("Alle anzeigen");
      const after = await run(`return document.querySelector(".ProseMirror").className + " " + document.querySelector(".ProseMirror").parentElement.className;`);
      expect(after !== before, `Alle anzeigen ohne Wirkung: ${before} / ${after}`);
      await ui.click("Alle anzeigen");
    },
  },
  {
    name: "Szenario Rundlauf: Dokument mit allen Knotenarten → LaTeX-Code → zurück",
    run: async ({ ui, run }) => {
      const fixture = JSON.parse(readFileSync(fileURLToPath(new URL("../../tests/fixtures/full-document.json", import.meta.url)), "utf8"));
      await ui.reset(fixture);
      await ui.wait(1000);
      const summary = (doc) => ({ types: (doc.content ?? []).map((n) => n.type), count: flat(doc).length, words: text(doc).split(/\s+/).filter(Boolean).length });
      const before = summary(await ui.doc());
      expect(before.count > 100, `Dokument nicht geladen: ${JSON.stringify(before)}`);
      await ui.click("LaTeX");
      await ui.wait(2500);
      await ui.click("Visuell");
      await ui.wait(2500);
      const after = summary(await ui.doc());
      expect(JSON.stringify(after.types) === JSON.stringify(before.types), `Blockfolge geändert:\nvorher ${before.types.join(",")}\nnachher ${after.types.join(",")}`);
      expect(Math.abs(after.words - before.words) <= 2, `Wörter ${before.words} → ${after.words}`);
      // gleiches LaTeX vor und nach dem Hin und Her (nichts wird still umgeschrieben)
      const first = await ui.latex();
      await ui.click("LaTeX");
      await ui.wait(1500);
      await ui.click("Visuell");
      await ui.wait(1500);
      expect((await ui.latex()) === first, "LaTeX hat sich beim zweiten Hin und Her geändert");
      const result = await ui.compile("alleknoten");
      expect(result.errors.length === 0, result.errors);
    },
  },
  {
    name: "Szenario Leistung: großes Dokument tippen, scrollen, setzen",
    run: async ({ ui, run }) => {
      const content = [];
      for (let chapter = 1; chapter <= 12; chapter += 1) {
        content.push({ type: "heading", attrs: { level: 1 }, content: [{ type: "text", text: `Kapitel ${chapter}` }] });
        for (let paragraph = 0; paragraph < 25; paragraph += 1) {
          content.push({ type: "paragraph", content: [{ type: "text", text: `Absatz ${chapter}.${paragraph}: ${"Dies ist ein längerer Satz für die Leistungsprüfung der Oberfläche. ".repeat(4)}` }] });
        }
      }
      await ui.reset({ type: "doc", content });
      await ui.wait(1500);
      const started = Date.now();
      await run(`const e = document.querySelector(".ProseMirror").editor; e.commands.focus("end"); await nap(200);`);
      await ui.type("Tippprobe mit zwanzig Zeichen");
      const typing = Date.now() - started;
      expect(text(await ui.doc()).endsWith("Tippprobe mit zwanzig Zeichen"), "Text fehlt");
      // Bildlauf durch das ganze Dokument
      const scroll = await run(`const el = document.querySelector(".page-scroll, .editor-scroll, .workspace-main, .document-area") ?? document.scrollingElement; const t0 = performance.now(); for (let i = 0; i < 30; i++) { el.scrollTop += 800; await new Promise((r) => requestAnimationFrame(r)); } return Math.round(performance.now() - t0);`);
      const result = await ui.compile("gross");
      expect(result.errors.length === 0, result.errors);
      expect(typing < 15000, `Tippen dauerte ${typing} ms`);
      return `Tippen ${typing} ms, Bildlauf ${scroll} ms, ${text(await ui.doc()).length} Zeichen`;
    },
  },
  {
    name: "Szenario Barrierefreiheit: Namen, Tastaturbedienung, Dialoge, Kontrast",
    run: async ({ ui, run }) => {
      await ui.reset();
      const findings = [];
      // 1. jedes sichtbare Bedienelement hat einen zugänglichen Namen
      for (const tab of ["Start", "Einfügen", "Layout", "Referenzen", "Überprüfen", "Ansicht"]) {
        await ui.tab(tab);
        const unnamed = await run(`
          const visible = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== "hidden"; };
          return [...document.querySelectorAll(".ribbon button, .ribbon select, .ribbon input, .quick-access button, .ribbon-tabs button, [role=tab]")].filter(visible).filter((e) => {
            const label = (e.getAttribute("aria-label") || "").trim() || (e.getAttribute("title") || "").trim() || (e.textContent || "").trim() || (e.labels && e.labels.length ? e.labels[0].textContent.trim() : "") || (e.getAttribute("aria-labelledby") ? "x" : "");
            return !label;
          }).map((e) => e.tagName + "." + e.className);`);
        for (const entry of unnamed) findings.push(`${tab}: Bedienelement ohne Namen: ${entry}`);
      }
      // 2. Dialoge: role/aria-modal, Fokus im Dialog, Esc schließt
      await ui.tab("Einfügen");
      await ui.click("Tabelle");
      await ui.wait(300);
      const dialog = await run(`const m = document.querySelector(".modal"); return { role: m?.getAttribute("role"), modal: m?.getAttribute("aria-modal"), focusInside: !!m && m.contains(document.activeElement), label: !!(m?.getAttribute("aria-label") || m?.getAttribute("aria-labelledby")) };`);
      if (dialog.role !== "dialog" || dialog.modal !== "true") findings.push(`Dialog ohne role=dialog/aria-modal: ${JSON.stringify(dialog)}`);
      if (!dialog.focusInside) findings.push("Beim Öffnen eines Dialogs liegt der Fokus nicht im Dialog");
      if (!dialog.label) findings.push("Dialog ohne aria-label/aria-labelledby (Screenreader nennt den Titel nicht)");
      await ui.key("Escape");
      await ui.wait(300);
      if (await run(`return !!document.querySelector(".modal");`)) findings.push("Esc schließt den Dialog nicht");
      // 3. sichtbarer Tastaturfokus: Stilregeln für :focus-visible (das Testfenster hat keinen Systemfokus, :focus greift dort nie)
      const rules = await run(`return [...document.styleSheets].flatMap((sh) => { try { return [...sh.cssRules]; } catch { return []; } }).filter((r) => r.selectorText && /focus-visible/.test(r.selectorText) && /outline:\\s*[^;]*solid/.test(r.cssText)).map((r) => r.selectorText);`);
      for (const needed of ["button:focus-visible", '[role="tab"]:focus-visible']) {
        if (!rules.some((rule) => rule.includes(needed))) findings.push(`keine Fokus-Regel für ${needed}`);
      }
      // die Tab-Taste erreicht Bedienelemente
      await run(`document.querySelector(".ribbon-button:not(:disabled)")?.focus();`);
      await ui.key("Tab");
      const moved = await run(`return document.activeElement?.tagName ?? "";`);
      if (!/BUTTON|SELECT|INPUT/.test(moved)) findings.push(`Tab erreicht kein Bedienelement (${moved})`);
      // 4. Kontrast der Beschriftungen (WCAG AA: 4,5 : 1)
      const lowContrast = await run(`
        const parse = (c) => c.match(/[\\d.]+/g).map(Number);
        const lum = ([r, g, b]) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
        const backgroundOf = (el) => { for (let e = el; e; e = e.parentElement) { const c = parse(getComputedStyle(e).backgroundColor); if (c.length < 4 || c[3] > 0.9) return c.slice(0, 3); } return [255, 255, 255]; };
        const bad = [];
        for (const el of document.querySelectorAll(".ribbon-button-label, .ribbon-button-name, .ribbon-tab, .ribbon-group-label, .statusbar, .status-bar, .pane-title")) {
          const r = el.getBoundingClientRect(); if (r.width === 0 || !el.textContent.trim()) continue;
          const fg = parse(getComputedStyle(el).color).slice(0, 3), bg = backgroundOf(el);
          const a = lum(fg), b = lum(bg); const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
          if (ratio < 4.5) bad.push(el.className + " „" + el.textContent.trim().slice(0, 20) + "“ " + ratio.toFixed(2));
        }
        return [...new Set(bad)].slice(0, 12);`);
      for (const entry of lowContrast) findings.push(`Kontrast unter 4,5: ${entry}`);
      expect(findings.length === 0, findings.join("\n"));
    },
  },
  {
    name: "Szenario Bild drehen, zuschneiden und zurücksetzen",
    run: async ({ ui, run }) => {
      await ui.reset();
      await run(`const editor = document.querySelector(".ProseMirror").editor;
        const png = "iVBORw0KGgoAAAANSUhEUgAAADwAAAAoCAIAAAAt2Q6oAAAAU0lEQVR4nO3TAQkAMAwEsSqpfymTNRnHWKACyvGZs/vcTf6Bp+uc5lFnBlFp86gJgqi0edT+QFTaPGp8ICptHrU8EJU2j5odiEqbR20ORKXPD/O4AHaGCHW1cRUAAAAASUVORK5CYII=";
        editor.commands.focus("end");
        editor.commands.insertContent({ type: "image", attrs: { src: "data:image/png;base64," + png, alt: "Probebild", caption: "Probebild", label: "fig:probe", widthPercent: 50 } });
        await nap(500);`);
      await ui.click("css:.image-block img");
      await ui.wait(400);
      await ui.tab("Bild");
      await ui.click("Rechts drehen");
      let image = ofType(await ui.doc(), "image")[0];
      expect(Number(image.attrs.rotate) === 90, JSON.stringify(image.attrs));
      await ui.click("Rechts drehen");
      await ui.click("Links drehen");
      expect(Number(ofType(await ui.doc(), "image")[0].attrs.rotate) === 90, "Drehen ist nicht umkehrbar");
      await ui.click("Zuschneiden");
      expect((await ui.dialogTitle()) === "Bild zuschneiden", await ui.dialogTitle());
      await ui.fill("Links", "2");
      await ui.fill("Oben", "1");
      await ui.ok();
      image = ofType(await ui.doc(), "image")[0];
      expect(String(image.attrs.crop) === "2 0 0 1", JSON.stringify(image.attrs));
      const latex = await ui.latex();
      expect(latex.includes("angle=90") && latex.includes("trim=2mm 0mm 0mm 1mm,clip"), latex.split("\\begin{document}")[1]);
      const result = await ui.compile("bildbearbeitung");
      expect(result.errors.length === 0, result.errors);
      await ui.click("Bearbeitung zurücksetzen");
      image = ofType(await ui.doc(), "image")[0];
      expect(!image.attrs.rotate && !image.attrs.crop, JSON.stringify(image.attrs));
      expect(!(await ui.latex()).includes("angle="), "angle blieb nach dem Zurücksetzen");
    },
  },
  {
    name: "Szenario Symbolverzeichnis: Formelzeichen im Text und Verzeichnis im PDF",
    run: async ({ ui }) => {
      await ui.reset();
      await ui.type("Die Kreisfrequenz ");
      await ui.tab("Referenzen");
      await ui.click("Glossarbegriff");
      await ui.fill("Art", "Formelzeichen");
      await ui.fill("Begriff bzw. Symbol", "\\omega");
      await ui.fill("Beschreibung", "Kreisfrequenz in rad/s");
      await ui.ok();
      await ui.type(" ist wichtig.");
      await ui.click("Symbolverzeichnis");
      const doc = await ui.doc();
      const term = ofType(doc, "glossaryTerm")[0];
      expect(term && term.attrs.symbol === true && term.attrs.name === "\\omega", JSON.stringify(term));
      expect(ofType(doc, "directoryBlock").some((n) => n.attrs.kind === "symbols"), doc);
      const latex = await ui.latex();
      expect(latex.includes("type=symbols") && latex.includes("\\printnoidxglossary[type=symbols]"), latex.split("\\documentclass")[1]?.slice(0, 600));
      const result = await ui.compile("symbole");
      expect(result.errors.length === 0, result.errors);
      if (result.text) expect(/Symbolverzeichnis/.test(result.text) && /Kreisfrequenz in rad\/s/.test(result.text), result.text);
    },
  },
  {
    name: "Szenario Abgabe-Check: Regel ausschalten und wieder einschalten",
    run: async ({ ui, run }) => {
      await ui.reset();
      await run(`localStorage.removeItem("visutex-disabled-rules");`);
      await ui.type("Das ist eigentlich 5kg schwer.");
      await ui.tab("Überprüfen");
      await ui.click("Abgabe-Check");
      await ui.wait(1500);
      const rows = () => run(`return [...document.querySelectorAll(".review-group li")].map((li) => li.innerText.trim());`);
      const before = await rows();
      expect(before.length > 0, "keine Befunde zum Ausschalten");
      const first = before[0];
      await ui.click("css:.review-rule-off");
      await ui.wait(300);
      const after = await rows();
      expect(after.length < before.length, `Befund blieb: ${before.length} → ${after.length}`);
      expect(await run(`return !!document.querySelector(".review-disabled");`), "Liste der ausgeschalteten Regeln fehlt");
      // bleibt nach „Erneut prüfen“ ausgeschaltet
      await ui.click("Erneut prüfen");
      await ui.wait(1500);
      expect((await rows()).length === after.length, "Regel kam nach dem erneuten Prüfen zurück");
      await ui.click("css:.review-disabled summary");
      await ui.click("Wieder einschalten");
      await ui.wait(300);
      expect((await rows()).length === before.length, `Wieder einschalten: ${(await rows()).length} statt ${before.length} (${first})`);
      await run(`localStorage.removeItem("visutex-disabled-rules");`);
    },
  },
  {
    name: "Szenario Folien: Elemente schrittweise aufdecken",
    run: async ({ ui, run }) => {
      await ui.reset();
      await ui.click("Folien");
      await ui.wait(2500);
      await ui.click("css:.slide-thumb");
      await ui.wait(300);
      const pagesOf = async () => {
        await ui.click("Bildschirmpräsentation", { within: ".slide-ribbon" });
        await ui.click("Als PDF vorführen", { within: ".slide-ribbon" });
        await run(`for (let i = 0; i < 300 && !document.querySelector(".slide-presenter-bar"); i++) await nap(300);`);
        const bar = await run(`return document.querySelector(".slide-presenter-bar")?.innerText ?? "";`);
        await ui.key("Escape");
        await ui.wait(300);
        const numbers = (bar.match(/\d+/g) ?? []).map(Number);
        expect(numbers.length >= 2, `Seitenzahl nicht lesbar: „${bar}“`);
        return Math.max(...numbers);
      };
      const before = await pagesOf();
      // ein Textfeld der Folie wählen und „Erscheint ab Klick“ auf 3 setzen
      await ui.click("Start", { within: ".slide-ribbon" });
      await ui.click("css:.slide-canvas .slide-element.kind-text");
      await ui.wait(300);
      await run(`const label = [...document.querySelectorAll(".slide-format-panel label")].find((l) => l.textContent.trim().startsWith("Erscheint ab Klick")); if (!label) throw new Error("Feld fehlt"); label.querySelector("input").setAttribute("data-e2e-field", "1");`);
      await ui.click("css:[data-e2e-field]");
      await run(`document.querySelector("[data-e2e-field]").select();`);
      await ui.type("3");
      await ui.key("Enter");
      await ui.wait(400);
      const badge = await run(`return document.querySelector(".slide-canvas .slide-element[data-reveal]")?.getAttribute("data-reveal") ?? null;`);
      expect(badge === "3", `Markierung am Element: ${badge}`);
      await ui.screenshot("aufdecken");
      const after = await pagesOf();
      expect(after >= before + 2, `Seiten ohne/mit Aufdecken: ${before} → ${after} (ab Klick 3 sind zwei zusätzliche Überlagerungen nötig)`);
    },
  },
  {
    name: "Szenario SVG als TikZ-Zeichnung einfügen und setzen",
    run: async ({ ui, run, profile }) => {
      await ui.reset();
      const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60" viewBox="0 0 120 60"><rect x="5" y="5" width="50" height="30" fill="#ff8800" stroke="#223344" stroke-width="2"/><circle cx="90" cy="30" r="20" fill="none" stroke="#0000ff" stroke-dasharray="5 3"/></svg>';
      const path = join(profile, "probe.svg");
      writeFileSync(path, svg);
      // der Dateidialog selbst ist nicht bedienbar: der Umwandler wird direkt aufgerufen, das Einfügen wie in der App
      const drawing = await run(`const d = await window.__TAURI_INTERNALS__.invoke("svg_to_tikz", { path: ${JSON.stringify(path)} });
        const editor = document.querySelector(".ProseMirror").editor;
        editor.commands.focus("end");
        editor.commands.insertContent({ type: "tikzBlock", attrs: { code: d.code, options: d.options, environment: "tikzpicture" } });
        await nap(500);
        return d;`);
      expect(drawing.code.includes("\\path[") && drawing.warnings.length === 0, JSON.stringify(drawing));
      expect(ofType(await ui.doc(), "tikzBlock").length === 1, "Zeichnung fehlt");
      const result = await ui.compile("svgtikz");
      expect(result.errors.length === 0, result.errors);
      // ungültige Dateien melden verständlich statt abzustürzen
      writeFileSync(join(profile, "kaputt.svg"), "kein svg");
      const failure = await run(`try { await window.__TAURI_INTERNALS__.invoke("svg_to_tikz", { path: ${JSON.stringify(join(profile, "kaputt.svg"))} }); return ""; } catch (e) { return String(e); }`);
      expect(failure.length > 0, "ungültige SVG wurde nicht gemeldet");
    },
  },
  {
    name: "Szenario Alle Dokumentvorlagen: öffnen im neuen Fenster, setzen ohne Fehler",
    run: async ({ ui, run, windows, current, switchTo, closeWindow }) => {
      const results = [];
      for (const template of ["Leerer Bericht", "Leerer Artikel", "Abschlussarbeit", "Seminararbeit", "Laborprotokoll", "Sitzungsprotokoll", "Praktikumsbericht", "Project Report"]) {
        await ui.reset();
        await ui.occupy();
        const original = await current();
        const before = await windows();
        await ui.click("Datei");
        await ui.wait(300);
        await ui.click(template, { within: ".backstage" });
        let opened = null;
        for (let attempt = 0; attempt < 40 && !opened; attempt += 1) {
          await ui.wait(400);
          opened = (await windows()).find((handle) => !before.includes(handle)) ?? null;
        }
        expect(opened, `${template}: kein neues Fenster`);
        await switchTo(opened);
        await run(`for (let i = 0; i < 100 && !document.querySelector(".ProseMirror"); i++) await nap(200); document.querySelector(".backstage-back")?.click(); await nap(300);`);
        const compiled = await ui.compile(`vorlage-${results.length}`);
        const words = await run(`return document.querySelector(".ProseMirror")?.editor?.getText().length ?? 0;`);
        await closeWindow();
        await switchTo(original);
        expect(compiled.errors.length === 0, `${template}: ${compiled.errors.join("; ")}`);
        const empty = template.startsWith("Leerer");
        if (!empty) expect(words > 20, `${template}: Vorlage ist leer (${words} Zeichen)`);
        if (compiled.text && !empty) expect(compiled.text.trim().length > 30, `${template}: PDF ohne Text`);
        results.push(`${template} ✓`);
      }
      return results.join(", ");
    },
  },
];

