// Fensterprüfung des Add-ons „MCP-Dienst“ an der echten App: installieren, einschalten, einrichten, freigeben und
// dann als MCP-Client (stdio-Brücke, genau mit der angezeigten Konfiguration) alle Werkzeuge benutzen.
//
//   node scripts/build-addon-mcp.mjs --aus <Datei.vtxaddon>
//   E2E_MCP=<Datei.vtxaddon> node scripts/test/e2e-linux.mjs --nur MCP
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { join } from "node:path";

function expect(condition, message) {
  if (!condition) throw new Error(typeof message === "string" ? message : JSON.stringify(message));
}
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Kleiner MCP-Client über stdio. */
function connect({ command, args }, name) {
  // die Umgebung eines fremden Programms: ohne die Ordner des Testprofils
  const child = spawn(command, args, { stdio: ["pipe", "pipe", "pipe"] });
  const waiting = new Map();
  let next = 0;
  let errors = "";
  child.stderr.on("data", (chunk) => (errors += chunk));
  createInterface({ input: child.stdout }).on("line", (line) => {
    const message = JSON.parse(line);
    waiting.get(message.id)?.(message);
    waiting.delete(message.id);
  });
  const send = (message) => child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
  const request = (method, params = {}, limit = 90000) =>
    new Promise((resolve, reject) => {
      const id = ++next;
      const timer = setTimeout(() => reject(new Error(`keine Antwort auf ${method} ${JSON.stringify(params).slice(0, 120)} ${errors}`)), limit);
      waiting.set(id, (message) => { clearTimeout(timer); resolve(message); });
      send({ id, method, params });
    });
  return {
    child,
    request,
    async initialize() {
      const answer = await request("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name, version: "1" } });
      send({ method: "notifications/initialized" });
      return answer.result;
    },
    /** Werkzeug aufrufen: `{ code, data }`, `code` ist „ok“ oder die Fehlerkennung. */
    async tool(tool, args = {}) {
      const { result, error } = await request("tools/call", { name: `visutex_${tool}`, arguments: args });
      if (error) return { code: `RPC ${error.code}`, data: error };
      // lange Texte (LaTeX, Klartext) stehen nur im Textteil der Antwort, Kennzahlen in `structuredContent`
      const text = (result.content ?? []).map((part) => part.text ?? "").join("\n");
      return { code: result.isError ? (result.structuredContent?.error?.code ?? "Fehler") : "ok", data: result.structuredContent ?? {}, text };
    },
    close: () => new Promise((resolve) => { if (child.exitCode !== null) return resolve(child.exitCode); child.on("exit", resolve); child.stdin.end(); setTimeout(() => child.kill(), 4000).unref(); }),
  };
}

const state = { config: null, client: null, folder: "", path: "", window: "" };
const statusText = (run) => run(`return [...document.querySelectorAll(".addon-status-item")].map((e) => e.textContent.trim()).join(" | ");`);
async function waitStatus(run, pattern) {
  let text = "";
  for (let i = 0; i < 50; i += 1) {
    text = await statusText(run);
    if (pattern.test(text)) return text;
    await wait(200);
  }
  throw new Error(`Statuszeile zeigt „${text}“ statt ${pattern}`);
}
/** Kasten des Add-ons in Datei → Add-ons (als Ziel für Klicks markiert). */
async function openManager({ ui, run }) {
  await ui.click("Datei");
  await ui.click("Add-ons", { within: ".backstage" });
  await run(`for (let i = 0; i < 30 && !document.querySelector(".addon-list"); i++) await nap(200);
    [...document.querySelectorAll(".addon-list > li")].find((li) => li.textContent.includes("MCP-Dienst"))?.setAttribute("data-e2e-mcp", "1");`);
}
export const mcpSchritte = [
  {
    name: "MCP: installieren, einschalten, Konfiguration anzeigen",
    run: async (context) => {
      const { ui, run } = context;
      await ui.reset();
      await run(`return await window.__TAURI_INTERNALS__.invoke("addons_install", { path: ${JSON.stringify(process.env.E2E_MCP)} });`);
      await openManager(context);
      const box = await run(`const li = document.querySelector("[data-e2e-mcp]"); return { found: !!li, code: li?.querySelector(".addon-code-ack input").checked, badge: li?.querySelector(".addon-code-badge")?.textContent };`);
      expect(box.found && box.code === false && box.badge, box);
      await ui.click("css:[data-e2e-mcp] .addon-code-ack input");
      await run(`const s = document.querySelector("[data-e2e-mcp] .switch input"); if (!s.checked) s.click(); await nap(1200);`);
      const chip = await run(`for (let i = 0; i < 40 && !/Läuft/i.test(document.querySelector("[data-e2e-mcp] .addon-state-chip")?.textContent ?? ""); i++) await nap(250); return document.querySelector("[data-e2e-mcp]").innerText.replace(/\\s+/g, " ").slice(0, 700);`);
      expect(/Läuft/i.test(chip), chip);
      await ui.screenshot("mcp-verwaltung");
      await run(`document.querySelector(".backstage-back")?.click(); await nap(400);`);
      await waitStatus(run, /MCP: wartet/);
      await ui.tab("Add-ons");
      await ui.hover("MCP einrichten …");
      await ui.wait(800);
      const tip = await run(`return document.getElementById("hover-tip")?.textContent ?? "";`);
      expect(tip.includes("MCP einrichten"), { tip });
      await ui.screenshot("mcp-menueband");
      await ui.click("MCP einrichten …");
      expect((await ui.dialogTitle())?.startsWith("MCP einrichten"), await ui.dialogTitle());
      await ui.click("Konfiguration anzeigen", { within: ".modal-footer" });
      const text = await run(`for (let i = 0; i < 30 && !document.querySelector(".addon-dialog-copy"); i++) await nap(150); return document.querySelector(".addon-dialog-copy").textContent;`);
      await ui.screenshot("mcp-konfiguration");
      state.config = JSON.parse(text).mcpServers.visutex;
      expect(existsSync(state.config.command) && state.config.args[0] === "bridge", state.config);
      await ui.click("Schließen", { within: ".modal-footer" });
      return `${chip.match(/Läuft[^·]*/i)?.[0].trim().slice(0, 40)}; ${state.config.args.join(" ").replace(/\/\S+/, "<Ordner>")}`;
    },
  },
  {
    name: "MCP: Dokument in eigenem Fenster, Freigabe „Erlauben“, lesen",
    run: async (context) => {
      const { ui, run, profile, windows, switchTo } = context;
      expect(state.config, "keine Konfiguration (voriger Schritt)");
      await ui.reset();
      await ui.occupy();
      state.folder = join(profile, "mcp-projekt");
      mkdirSync(join(state.folder, "kapitel"), { recursive: true });
      state.path = join(state.folder, "arbeit.tex");
      writeFileSync(state.path, "\\documentclass{article}\n\\begin{document}\n\\section{Einleitung}\nDer erste Absatz mit einer Formel $a^2+b^2=c^2$.\n\nEin zweiter Absatz über Spannung und Strom.\n\\end{document}\n");
      writeFileSync(join(state.folder, "kapitel/notiz.tex"), "Eine Notiz mit Umlauten: äöü.\n");
      writeFileSync(join(profile, "geheim.txt"), "darf niemand lesen\n");
      await run(`return await window.__TAURI_INTERNALS__.invoke("open_documents", { paths: [${JSON.stringify(state.path)}], newDocument: null });`);
      const target = await ui.windowFor(state.path, { windows, switchTo });
      expect(target, `kein Fenster: ${ui.lastWindowSearch}`);
      await switchTo(target);
      await run(`for (let i = 0; i < 100 && !document.querySelector(".ProseMirror"); i++) await nap(200); document.querySelector(".backstage-back")?.click(); await nap(500);`);
      await ui.click("css:.ProseMirror");

      const client = connect(state.config, "Prüf-Client");
      const info = await client.initialize();
      const { result } = await client.request("tools/list");
      expect(result.tools.length === 16, result.tools.map((t) => t.name));
      const locked = await client.tool("get_document");
      expect(locked.code === "NotApproved", locked);
      // der Dialog erscheint im aktiven Fenster: dort suchen
      let dialogWindow = null;
      for (let i = 0; i < 20 && !dialogWindow; i += 1) {
        for (const handle of await windows()) {
          await switchTo(handle);
          if (await run(`return [...document.querySelectorAll(".modal")].some((m) => m.textContent.includes("Prüf-Client"));`)) { dialogWindow = handle; break; }
        }
        await wait(200);
      }
      expect(dialogWindow, "kein Freigabedialog");
      await ui.screenshot("mcp-freigabe");
      await ui.click("Erlauben", { within: ".modal-footer" });
      await wait(500);
      await switchTo(target);
      state.client = client;
      await waitStatus(run, /MCP: verbunden \(Prüf-Client\)/);

      const list = await client.tool("list_windows");
      expect(list.code === "ok", list);
      const mine = (list.data.windows ?? []).find((w) => (w.path ?? "").endsWith("arbeit.tex"));
      expect(mine, list.data);
      state.window = mine.id ?? mine.window;
      const window = state.window;
      const outline = await client.tool("get_document", { window });
      expect(outline.code === "ok" && Number.isInteger(outline.data.revision) && JSON.stringify(outline.data).includes("Einleitung"), outline);
      const blocks = await client.tool("get_document", { window, format: "blocks" });
      expect(blocks.code === "ok" && blocks.data.blocks.length === 3 && blocks.data.blocks[1].latex.includes("$a^2+b^2=c^2$"), blocks);
      const latex = await client.tool("get_document", { window, format: "latex" });
      expect(latex.code === "ok" && latex.text.includes("\\documentclass{article}"), latex);
      const plain = await client.tool("get_document", { window, format: "text" });
      expect(plain.code === "ok" && plain.text.includes("Spannung und Strom"), plain);
      const selection = await client.tool("get_selection", { window });
      expect(selection.code === "ok", selection);
      const hits = await client.tool("find", { window, query: "absatz" });
      expect(hits.code === "ok" && (hits.data.matches ?? hits.data.hits).length === 2, hits);
      return `${info.serverInfo.name} ${info.serverInfo.version}, 16 Werkzeuge, ${list.data.windows.length} Fenster`;
    },
  },
  {
    name: "MCP: ändern, Strg+Z, Revisionskonflikt",
    run: async ({ ui, run }) => {
      const { client, window } = state;
      expect(client, "keine Verbindung (voriger Schritt)");
      const revision = async () => (await client.tool("get_document", { window })).data.revision;
      const good = async (tool, args) => { const r = await client.tool(tool, { window, revision: await revision(), ...args }); expect(r.code === "ok", { tool, r }); return r.data; };
      const text = () => run(`return document.querySelector(".ProseMirror").editor.state.doc.textContent;`);

      await good("insert_blocks", { before: "end", latex: "\\section{Messung}\n\nWerte in \\textbf{fett}.\n\n\\begin{tabular}{ll}\nU & 5 \\\\\nI & 2 \\\\\n\\end{tabular}" });
      const kinds = (await ui.doc()).content.map((n) => n.type);
      expect(kinds.filter((k) => k === "heading").length === 2 && kinds.some((k) => /table/i.test(k)), kinds);
      await good("edit_latex", { oldText: "a^2+b^2=c^2", newText: "E = m c^2" });
      expect(JSON.stringify(await ui.doc()).includes("E = m c^2"), await ui.doc());
      // ein Undo-Schritt je Änderung, wie für die Person am Rechner
      await run(`document.querySelector(".ProseMirror").editor.commands.focus(); await nap(100);`);
      await ui.key("Control+z");
      await ui.wait(300);
      const undone = JSON.stringify(await ui.doc());
      expect(undone.includes("a^2+b^2=c^2") && undone.includes("Messung"), undone);
      await good("replace_text", { query: "Spannung", replacement: "Leistung" });
      expect((await text()).includes("Leistung und Strom"), await text());
      await good("replace_blocks", { fromBlock: 0, toBlock: 0, latex: "\\section{Überblick}" });
      expect((await text()).startsWith("Überblick"), await text());
      const before = (await ui.doc()).content.length;
      await good("delete_blocks", { fromBlock: 2, toBlock: 2 });
      expect((await ui.doc()).content.length === before - 1 && !(await text()).includes("Leistung"), await text());
      const shown = await client.tool("select", { window, block: 1, offset: 4 });
      expect(shown.code === "ok", shown);

      // die Person tippt dazwischen: die alte Revision gilt nicht mehr, nichts wird überschrieben
      const old = await revision();
      await ui.key("End");
      await ui.type(" Getippt.");
      await ui.wait(400);
      const conflict = await client.tool("replace_text", { window, revision: old, query: "Getippt", replacement: "Weg" });
      expect(conflict.code === "RevisionConflict" && (await text()).includes("Getippt."), { conflict, text: await text() });
      const wrong = await client.tool("edit_latex", { window, revision: await revision(), oldText: "gibt es nicht", newText: "x" });
      expect(wrong.code === "NotFound", wrong);
      const invalid = await client.tool("replace_blocks", { window, latex: "x" });
      expect(invalid.code !== "ok", invalid);
      await ui.screenshot("mcp-geaendert");
    },
  },
  {
    name: "MCP: kompilieren, speichern, Projektdateien und ihre Grenzen",
    run: async (context) => {
      const { ui, run } = context;
      const { client, window } = state;
      expect(client, "keine Verbindung (voriger Schritt)");
      if (!(await run(`return !!document.querySelector(".with-pdf");`))) await ui.click("PDF-Vorschau", { within: ".titlebar" });
      const compiled = await client.tool("compile", { window });
      expect(compiled.code === "ok" && compiled.data.ok === true, compiled);
      await run(`for (let i = 0; i < 50 && !document.querySelector(".pdf-page img"); i++) await nap(200); if (!document.querySelector(".pdf-page img")) throw new Error("PDF-Vorschau bleibt leer");`);
      const messages = await client.tool("get_compile_messages", { window });
      expect(messages.code === "ok", messages);
      const saved = await client.tool("save_document", { window });
      expect(saved.code === "ok" && /Überblick/.test(readFileSync(state.path, "utf8")) && /Getippt/.test(readFileSync(state.path, "utf8")), { saved, file: readFileSync(state.path, "utf8") });

      const files = await client.tool("list_project_files", { window, glob: "**/*.tex" });
      expect(files.code === "ok" && JSON.stringify(files.data).includes("kapitel/notiz.tex"), files);
      const note = await client.tool("read_project_file", { window, path: "kapitel/notiz.tex" });
      expect(note.code === "ok" && `${note.text}${JSON.stringify(note.data)}`.includes("äöü"), note);
      for (const path of ["../geheim.txt", join(state.folder, "../geheim.txt"), "/etc/hostname", "kapitel/../../geheim.txt"]) {
        const outside = await client.tool("read_project_file", { window, path });
        expect(outside.code === "PathNotAllowed", { path, outside });
      }
      const off = await client.tool("write_project_file", { window, path: "kapitel/neu.tex", content: "Neu\n" });
      expect(off.code === "Disabled" && !existsSync(join(state.folder, "kapitel/neu.tex")), off);

      // Schreiben in den Einstellungen des Add-ons einschalten
      await openManager(context);
      await ui.click("Einstellungen", { within: "[data-e2e-mcp] .addon-runtime-buttons" });
      await run(`for (let i = 0; i < 30 && !document.querySelector("[data-e2e-mcp] .addon-settings"); i++) await nap(150);
        [...document.querySelectorAll("[data-e2e-mcp] .addon-settings label")].find((l) => l.textContent.includes("Projektdateien schreiben")).querySelector("input").click(); await nap(150);
        document.querySelector("[data-e2e-mcp] .addon-settings").requestSubmit(); await nap(800);
        document.querySelector(".backstage-back")?.click(); await nap(400);`);
      const on = await client.tool("write_project_file", { window, path: "kapitel/neu.tex", content: "Neu geschrieben: ß\n" });
      expect(on.code === "ok" && readFileSync(join(state.folder, "kapitel/neu.tex"), "utf8") === "Neu geschrieben: ß\n", on);
      const main = await client.tool("write_project_file", { window, path: "arbeit.tex", content: "kaputt" });
      expect(main.code !== "ok" && readFileSync(state.path, "utf8").includes("Überblick"), main);
      const outside = await client.tool("write_project_file", { window, path: "../neu.tex", content: "x" });
      expect(outside.code === "PathNotAllowed" && !existsSync(join(state.folder, "../neu.tex")), outside);
      return `gesetzt, ${main.code} für das offene Hauptdokument`;
    },
  },
  {
    name: "MCP: Code-Ansicht",
    run: async ({ ui, run }) => {
      const { client, window } = state;
      expect(client, "keine Verbindung (voriger Schritt)");
      await ui.click("LaTeX", { within: ".titlebar" });
      await run(`for (let i = 0; i < 60 && !document.querySelector(".monaco-editor .view-line"); i++) await nap(200); await nap(600);`);
      const read = await client.tool("get_document", { window, format: "latex" });
      expect(read.code === "ok", read);
      const edited = await client.tool("edit_latex", { window, revision: read.data.revision, oldText: "Überblick", newText: "Aus dem Code" });
      expect(edited.code === "ok", edited);
      const blocks = await client.tool("insert_blocks", { window, revision: edited.data.revision, before: "end", latex: "x" });
      expect(blocks.code !== "ok", blocks);
      const shown = await client.tool("select", { window, line: 3, column: 1 });
      expect(shown.code === "ok", shown);
      expect((await ui.code()).includes("Aus dem Code"), await ui.code());
      await ui.click("Visuell", { within: ".titlebar" });
      await run(`for (let i = 0; i < 50 && !document.querySelector(".ProseMirror"); i++) await nap(200); await nap(500);`);
      expect(JSON.stringify(await ui.doc()).includes("Aus dem Code"), await ui.doc());
      return `Blöcke im Code: ${blocks.code}`;
    },
  },
  {
    name: "MCP: Trennen, „Nur lesen“, „Ablehnen“, Ausschalten",
    run: async (context) => {
      const { ui, run, windows, switchTo } = context;
      expect(state.client, "keine Verbindung (voriger Schritt)");
      await state.client.close();
      await waitStatus(run, /MCP: wartet/);
      // ohne das eigene Fenster: der Dialog soll im einzigen aktiven Fenster erscheinen
      await ui.click("css:.ProseMirror");
      const find = async (action) => {
        for (const handle of await windows()) {
          await switchTo(handle);
          if (await run(`return !!document.querySelector(".modal .addon-dialog-text");`)) return action();
        }
        throw new Error("kein Freigabedialog");
      };
      const open = async (name, button) => {
        const client = connect(state.config, name);
        await client.initialize();
        await client.tool("get_document");
        await wait(800);
        await find(() => ui.click(button, { within: ".modal-footer" }));
        await wait(600);
        return client;
      };
      const reader = await open("Leser", "Nur lesen");
      await waitStatus(run, /MCP: nur lesen/);
      const read = await reader.tool("get_document", { window: state.window });
      expect(read.code === "ok", read);
      for (const [tool, args] of [["edit_latex", { revision: read.data.revision, oldText: "Aus dem Code", newText: "x" }], ["compile", {}], ["save_document", {}], ["write_project_file", { path: "x.tex", content: "x" }]]) {
        const denied = await reader.tool(tool, { window: state.window, ...args });
        expect(denied.code === "ReadOnly", { tool, denied });
      }
      // Trennen über die Statuszeile
      await ui.click("css:.addon-status-item.clickable");
      expect(await ui.dialogTitle() === "MCP-Verbindungen", await ui.dialogTitle());
      await ui.click("Trennen", { within: ".modal-footer" });
      await waitStatus(run, /MCP: wartet/);
      const gone = await reader.tool("get_document", { window: state.window });
      expect(gone.code !== "ok", gone);
      await reader.close();

      const denied = await open("Abgelehnt", "Ablehnen");
      const no = await denied.tool("get_document", { window: state.window });
      expect(no.code !== "ok", no);
      await denied.close();

      // Ausschalten beendet den Dienst; die Brücke meldet das verständlich statt zu hängen
      await openManager(context);
      await ui.click("css:[data-e2e-mcp] .addon-code-ack input");
      await wait(2000);
      await run(`document.querySelector(".backstage-back")?.click(); await nap(400);`);
      expect(!/MCP/.test(await statusText(run)), await statusText(run));
      const alone = connect(state.config, "Zu spät");
      await alone.initialize();
      const off = await alone.tool("get_document");
      expect(off.code !== "ok", off);
      await alone.close();
      return `getrennt: ${gone.code}, abgelehnt: ${no.code}, aus: ${off.code}`;
    },
  },
];
