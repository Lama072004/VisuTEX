// Schritte der Fensterprüfung. Jeder Schritt läuft in der echten Oberfläche (`run`) und ruft dabei
// die echten Rust-Befehle auf; er wirft bei einem Fehler.
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/** Befehl der App aufrufen (Namen wie in `src/api.ts`, geprüft von `tests/command-contract.test.mjs`). */
const invoke = (command, args) => `await window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`;

function expect(condition, message) {
  if (!condition) throw new Error(message);
}

/** Editor-Hilfen in der Seite. */
const EDITOR = `const editor = document.querySelector(".ProseMirror").editor;
  const press = (text) => { const b = [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === text || b.title.startsWith(text) || b.getAttribute("aria-label") === text); b?.click(); return !!b; };
  const paragraph = (text) => editor.commands.setContent({ type: "doc", content: [{ type: "paragraph", content: [{ type: "text", text }] }] }, { emitUpdate: true });`;

const DOCUMENT = {
  type: "doc",
  content: [
    { type: "heading", attrs: { level: 1 }, content: [{ type: "text", text: "Fensterprüfung" }] },
    { type: "paragraph", content: [{ type: "text", text: "Hallo {{Name}}, dies ist ein Test mit " }, { type: "inlineMath", attrs: { latex: "\\ce{H2O}" } }] },
  ],
};
const SETTINGS = { language: "ngerman", metadata: { title: "Probe", author: "Test" } };

const fileSize = (path) => statSync(path).size;

export const steps = [
  {
    name: "Start: Oberfläche geladen",
    run: async ({ run, screenshot }) => {
      const state = await run(`for (let i = 0; i < 150 && !document.querySelector(".ProseMirror"); i++) await nap(200);
        return { editor: !!document.querySelector(".ProseMirror"), tauri: "__TAURI_INTERNALS__" in window };`);
      await screenshot("start");
      expect(state.editor && state.tauri, JSON.stringify(state));
    },
  },
  {
    name: "Startseite schließen, Dokument bearbeiten",
    run: async ({ run }) => {
      const state = await run(`${EDITOR}
        document.querySelector(".backstage-back")?.click(); await nap(500);
        paragraph("Dies ist ein Satz."); await nap(500);
        return { text: editor.state.doc.textContent, backstage: !!document.querySelector(".backstage") };`);
      expect(state.text === "Dies ist ein Satz.", JSON.stringify(state));
    },
  },
  {
    name: "Rechtschreibung unterstreicht mit System-Wörterbuch",
    run: async ({ run, screenshot }) => {
      const state = await run(`${EDITOR}
        paragraph("Die Vorrausetzung feht noch. Die Versuchsreihe läuft."); 
        editor.commands.setTextSelection(1);
        for (let i = 0; i < 40 && !document.querySelector(".spell-miss"); i++) await nap(250);
        return { misses: [...document.querySelectorAll(".spell-miss")].map((n) => n.textContent), spellcheck: document.querySelector(".ProseMirror").getAttribute("spellcheck") };`);
      await screenshot("rechtschreibung");
      expect(state.misses.includes("Vorrausetzung") && state.misses.includes("feht"), JSON.stringify(state));
      expect(!state.misses.includes("Versuchsreihe") && state.spellcheck === "false", JSON.stringify(state));
      return state.misses.join(", ");
    },
  },
  {
    name: "Abgabe-Check meldet Stil und Einheiten",
    run: async ({ run }) => {
      const state = await run(`${EDITOR}
        paragraph("Das ist eigentlich 5kg schwer."); await nap(800);
        const findings = ${invoke("review_document", { document: { type: "doc", content: [{ type: "paragraph", content: [{ type: "text", text: "Das ist eigentlich 5kg schwer." }] }] }, projectRoot: null, bibliography: "", compile: null, language: "ngerman" })};
        return findings.map((f) => f.code);`);
      expect(state.includes("style-filler") && state.includes("unit-no-space"), JSON.stringify(state));
    },
  },
  {
    name: "Kompilieren erzeugt eine PDF-Vorschau",
    run: async ({ run, screenshot }) => {
      const state = await run(`${EDITOR}
        paragraph("Kompilierprobe mit etwas Text."); await nap(300);
        press("Kompilieren (F5)");
        for (let i = 0; i < 300 && !document.querySelector(".pdf-page img"); i++) await nap(300);
        return { pages: document.querySelectorAll(".pdf-page").length, image: !!document.querySelector(".pdf-page img"), error: document.querySelector(".pdf-error")?.textContent ?? "" };`);
      await screenshot("pdf");
      expect(state.image && state.pages >= 1, JSON.stringify(state));
      return `${state.pages} Seite(n)`;
    },
  },
  {
    name: "Glossar: Begriff im Text, Verzeichnis, Setzen",
    run: async ({ run, screenshot, profile }) => {
      const state = await run(`${EDITOR}
        const term = (command) => ({ type: "glossaryTerm", attrs: { key: "kernel", name: "Kernel", description: "Teil des Systems, der die Hardware verwaltet", command } });
        editor.commands.setContent({ type: "doc", content: [
          { type: "paragraph", content: [{ type: "text", text: "Der " }, term("gls"), { type: "text", text: " und die " }, term("Glspl"), { type: "text", text: " im Text." }] },
          { type: "directoryBlock", attrs: { kind: "glossary" } },
        ] }, { emitUpdate: true });
        await nap(600);
        const chips = [...document.querySelectorAll(".glossary-chip")].map((n) => n.textContent);
        const directory = document.querySelector(".directory-glossary")?.textContent ?? "";
        const exported = ${invoke("export_document", { document: "__DOC__", settings: SETTINGS, customPreamble: null, exactCode: null, partial: false }).replace('"__DOC__"', "editor.getJSON()")};
        const compiled = ${invoke("compile_document", { latex: "__LATEX__", projectRoot: null, assets: [], allowOnline: false }).replace('"__LATEX__"', "exported.latex").replace('"assets":[]', '"assets":exported.assets')};
        return { chips, directory, latex: exported.latex, pdfId: compiled.pdfId, errors: compiled.messages.filter((m) => m.severity === "error").map((m) => m.message) };`);
      await screenshot("glossar");
      expect(state.chips.join("|") === "Kernel|Kernels", JSON.stringify(state));
      expect(state.directory.includes("Kernel") && state.directory.includes("Hardware"), JSON.stringify(state));
      expect(state.latex.includes("\\gls{kernel}") && state.errors.length === 0, JSON.stringify(state));
      // das gesetzte PDF enthält Begriff, Beschreibung und die Überschrift des Glossars
      const pdf = join(profile, "glossar.pdf");
      await run(`return ${invoke("save_pdf", { pdfId: "__ID__", path: pdf }).replace('"__ID__"', state.pdfId)};`);
      let text = "";
      try {
        text = execFileSync("pdftotext", ["-layout", pdf, "-"], { encoding: "utf8" });
      } catch {
        return "pdftotext fehlt – PDF-Text nicht geprüft";
      }
      expect(/Glossar/.test(text) && /Kernel/.test(text) && /Hardware verwaltet/.test(text), text);
    },
  },
  {
    name: "Export nach HTML, Markdown und EPUB",
    run: async ({ run, profile }) => {
      for (const format of ["html", "md", "epub"]) {
        const path = join(profile, `probe.${format}`);
        await run(`return ${invoke("export_web", { export: { path, format, document: DOCUMENT, settings: SETTINGS, customPreamble: null, projectRoot: null, math: {}, modified: "2026-12-14T00:00:00Z" } })};`);
        expect(fileSize(path) > 40, `${format} ist leer`);
      }
      expect(readFileSync(join(profile, "probe.html"), "utf8").includes("Fensterprüfung"), "HTML ohne Überschrift");
    },
  },
  {
    name: "Serienbrief: je Zeile ein PDF",
    run: async ({ run, profile }) => {
      const data = join(profile, "liste.csv");
      writeFileSync(data, "Name\nErika\nMax\n");
      const folder = join(profile, "serie");
      const result = await run(`return ${invoke("serial_export", { request: { document: DOCUMENT, settings: SETTINGS, customPreamble: null, projectRoot: null, data, folder, allowOnline: false } })};`);
      expect(result.written === 2 && result.failed.length === 0, JSON.stringify(result));
      expect(fileSize(join(folder, "001-Erika.pdf")) > 1000, "PDF leer");
    },
  },
  {
    name: "Handzettel zu einer Präsentation",
    run: async ({ run, profile }) => {
      const path = join(profile, "handzettel.pdf");
      const deck = { format: "visutex-slides", version: 2, aspect: "16:9", slides: [{ id: "s1", elements: [{ id: "e1", kind: "text", x: 10, y: 10, w: 100, h: 20, content: { type: "doc", content: [{ type: "paragraph", content: [{ type: "text", text: "Folie" }] }] } }] }] };
      await run(`return ${invoke("slides_handout", { deck, perPage: 4, notes: false, path, allowOnline: false })};`);
      expect(fileSize(path) > 1000, "PDF leer");
    },
  },
  {
    name: "Verknüpfte Daten: Datei übernehmen und auslesen",
    run: async ({ run, profile }) => {
      const project = join(profile, "projekt");
      mkdirSync(project, { recursive: true });
      const source = join(profile, "messung.csv");
      writeFileSync(source, "t;U\n0;1,5\n");
      const result = await run(`const file = ${invoke("data_link_file", { projectRoot: project, source })};
        const link = { file, header: true, format: { thousands: false, percent: false }, fingerprint: "" };
        const extract = await window.__TAURI_INTERNALS__.invoke("data_extract", { projectRoot: ${JSON.stringify(project)}, link, language: "ngerman" });
        return { file, rows: extract.rows };`);
      expect(result.file === "Daten/messung.csv" && result.rows[1][1] === "1,5", JSON.stringify(result));
    },
  },
  {
    name: "Literatur: Suche und Prüfung",
    run: async ({ run, profile }) => {
      const project = join(profile, "projekt");
      mkdirSync(project, { recursive: true });
      writeFileSync(join(project, "literatur.bib"), "@book{knuth1984, title={The TeXbook}, author={Donald Knuth}, year={1984}}\n");
      const result = await run(`const hits = ${invoke("bib_search", { projectRoot: project, file: "literatur.bib", query: "knu" })};
        const report = await window.__TAURI_INTERNALS__.invoke("bib_report", { projectRoot: ${JSON.stringify(project)}, file: "literatur.bib", cited: ["knuth1984", "fehlt"] });
        return { hits: hits.map((h) => h.key), unknown: report.unknown, missing: report.entries[0].missing };`);
      expect(result.hits[0] === "knuth1984" && result.unknown[0] === "fehlt" && result.missing.includes("publisher"), JSON.stringify(result));
    },
  },
  {
    name: "Folien als PDF vorführen, verknüpfte .ods lesen",
    run: async ({ run, screenshot, profile }) => {
      const state = await run(`${EDITOR}
        press("Folien-Editor: Präsentationen"); await nap(2500);
        // Text auf die erste Folie schreiben, sonst wäre die PDF-Seite leer
        const box = document.querySelector(".slide-canvas .slide-element.kind-text");
        const rect = box.getBoundingClientRect();
        box.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, clientX: rect.x + rect.width / 2, clientY: rect.y + rect.height / 2 })); await nap(600);
        document.querySelector(".slide-canvas .ProseMirror")?.editor?.commands.insertContent("Vorführprobe"); await nap(600);
        document.querySelector(".slide-canvas .ProseMirror")?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); await nap(600);
        [...document.querySelectorAll(".slide-ribbon [role=tab]")].find((b) => b.textContent.trim() === "Bildschirmpräsentation")?.click(); await nap(400);
        press("Die Folien mit LaTeX setzen");
        for (let i = 0; i < 300 && !document.querySelector(".slide-presenter-page"); i++) await nap(300);
        const image = document.querySelector(".slide-presenter-page");
        return { image: !!image, width: image?.getBoundingClientRect().width ?? 0, count: document.querySelector(".slide-presenter-bar span")?.textContent ?? "" };`);
      await screenshot("pdf-vorfuehren");
      await run(`${EDITOR} press("Beenden"); await nap(400); press("Zum Dokument"); await nap(600); return null;`);
      expect(state.image && state.width > 300 && state.count.startsWith("1 /"), JSON.stringify(state));
      const project = join(profile, "projekt");
      mkdirSync(project, { recursive: true });
      const source = join(profile, "werte.csv");
      writeFileSync(source, "a;b\n1;2\n");
      try {
        execFileSync("soffice", [`-env:UserInstallation=file://${profile}/office`, "--headless", "--convert-to", "ods", "--infilter=CSV:59,34,76,1", "--outdir", profile, source], { stdio: "ignore" });
      } catch (error) {
        if (error.code === "ENOENT") return "ohne LibreOffice: .ods nicht geprüft";
        throw error;
      }
      const result = await run(`const file = ${invoke("data_link_file", { projectRoot: project, source: join(profile, "werte.ods") })};
        const link = { file, header: true, format: { thousands: false, percent: false }, fingerprint: "" };
        const extract = await window.__TAURI_INTERNALS__.invoke("data_extract", { projectRoot: ${JSON.stringify(project)}, link, language: "ngerman" });
        return extract.rows;`);
      expect(result[1][1] === "2", JSON.stringify(result));
    },
  },
  {
    name: "Vorlage Laborprotokoll öffnet im neuen Fenster und wird gesetzt",
    run: async ({ run, screenshot, wait, windows, current, switchTo }) => {
      const before = await windows();
      const first = await current();
      const card = await run(`[...document.querySelectorAll("button")].find((b) => b.textContent.trim() === "Datei")?.click(); await nap(700);
        const card = [...document.querySelectorAll(".template-card")].find((b) => b.textContent.includes("Laborprotokoll"));
        setTimeout(() => card?.click(), 100);
        return !!card;`);
      expect(card, "Karte fehlt");
      let added;
      for (let i = 0; i < 40 && !added; i += 1) {
        await wait(500);
        added = (await windows()).find((handle) => !before.includes(handle));
      }
      expect(added, "kein neues Fenster");
      await switchTo(added);
      await wait(2500);
      const state = await run(`${EDITOR}
        const text = editor.state.doc.textContent;
        const tables = document.querySelectorAll(".ProseMirror table").length;
        press("Kompilieren (F5)") || press("PDF");
        for (let i = 0; i < 300 && document.querySelectorAll(".pdf-page img").length < 1; i++) await nap(300);
        await nap(1500);
        return { text: text.includes("Messaufbau"), tables, pages: document.querySelectorAll(".pdf-page").length };`);
      await screenshot("laborprotokoll");
      await switchTo(first);
      expect(state.text && state.tables === 2 && state.pages >= 2, JSON.stringify(state));
      return `${state.pages} Seiten`;
    },
  },
  {
    name: "Folien-Editor öffnet, Master erreichbar",
    run: async ({ run, screenshot }) => {
      const state = await run(`${EDITOR}
        press("Folien-Editor: Präsentationen"); await nap(2500);
        [...document.querySelectorAll(".slide-ribbon [role=tab]")].find((b) => b.textContent.trim() === "Entwurf")?.click(); await nap(400);
        press("Folienmaster"); await nap(800);
        const layouts = document.querySelectorAll(".slide-thumb-name").length;
        press("Master schließen"); await nap(400);
        press("Zum Dokument"); await nap(600);
        return { layouts };`);
      await screenshot("folien");
      expect(state.layouts === 6, JSON.stringify(state));
    },
  },
];
