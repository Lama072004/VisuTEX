// Echte Bedienung für die Fensterprüfung: Mausklicks und Tastatureingaben über WebDriver-Aktionen
// (so wie eine Person sie ausführt), dazu Hilfen für Formular-Dialoge und das Zurücksetzen.

const KEYS = {
  Enter: "", Backspace: "", Tab: "", Escape: "", Delete: "",
  ArrowLeft: "", ArrowUp: "", ArrowRight: "", ArrowDown: "",
  Home: "", End: "", Control: "", Shift: "", Alt: "", F5: "",
};

import { execFileSync } from "node:child_process";
import { join } from "node:path";

export function createUi({ call, at, run, screenshot, wait, profile }) {
  // WebKitWebDriver lässt Aktionen selten hängen: einmal wiederholen, bevor der Test scheitert
  const send = async (actions) => {
    try {
      return await call("POST", `${at}/actions`, { actions });
    } catch (error) {
      if (!/timeout|aborted/i.test(error.message)) throw error;
      await call("DELETE", `${at}/actions`).catch(() => undefined);
      return call("POST", `${at}/actions`, { actions });
    }
  };
  // kleine Pausen zwischen den Tastenereignissen: unter Last verlor WebKit sonst gelegentlich die Umschalttaste/Strg
  const withPauses = (actions) => actions.flatMap((action, index) => (index === 0 ? [action] : [{ type: "pause", duration: 12 }, action]));
  const keyAction = (actions) => send([{ type: "key", id: "keyboard", actions: withPauses(actions) }]);
  const release = () => call("DELETE", `${at}/actions`).catch(() => undefined);

  const ui = {
    /** Hat nichts den Tastaturfokus (Fenster neu belebt), geht er zurück in den Text; Schaltflächen behalten ihn bewusst. */
    async ensureFocus() {
      await run(`const a = document.activeElement; if (!a || a === document.body) document.querySelector(".ProseMirror")?.editor?.commands.focus();`);
    },
    /** Text tippen (jedes Zeichen als Tastendruck). */
    async type(text) {
      await ui.ensureFocus();
      const actions = [];
      for (const character of text) {
        const value = character === "\n" ? KEYS.Enter : character;
        actions.push({ type: "keyDown", value }, { type: "keyUp", value });
      }
      await keyAction(actions);
      await release();
    },
    /** Tastenkürzel, z. B. `Control+b`, `Control+Shift+z`, `Enter`, `Tab`. */
    async key(combo, times = 1) {
      await ui.ensureFocus();
      const parts = combo.split("+").map((part) => KEYS[part] ?? part);
      const downs = parts.map((value) => ({ type: "keyDown", value }));
      const ups = [...parts].reverse().map((value) => ({ type: "keyUp", value }));
      const actions = [];
      for (let index = 0; index < times; index += 1) actions.push(...downs, ...ups);
      await keyAction(actions);
      await release();
    },
    /** Mittelpunkt des sichtbaren Elements, das zu `target` passt (Beschriftung oder `css:<Selektor>`). */
    async locate(target, within = "document") {
      const point = await run(`
        const target = ${JSON.stringify(target)};
        const root = ${within === "document" ? "document" : `document.querySelector(${JSON.stringify(within)}) ?? document`};
        const visible = (element) => { const r = element.getBoundingClientRect(); const s = getComputedStyle(element); return r.width > 0 && r.height > 0 && s.visibility !== "hidden" && s.display !== "none"; };
        let found = null;
        if (target.startsWith("css:")) found = [...root.querySelectorAll(target.slice(4))].find(visible);
        else {
          const candidates = [...root.querySelectorAll("button, [role=tab], [role=menuitem], [role=option], label, summary, a, .ribbon-button, .modal-footer button")].filter(visible);
          const text = (element) => (element.getAttribute("aria-label") || "").trim() || (element.textContent || "").trim();
          found = candidates.find((element) => text(element) === target) ?? candidates.find((element) => (element.title || "").trim() === target) ?? candidates.find((element) => text(element).startsWith(target));
        }
        if (!found) return null;
        found.scrollIntoView({ block: "nearest", inline: "nearest" });
        const rect = found.getBoundingClientRect();
        return { x: Math.round(rect.left + rect.width / 2), y: Math.round(rect.top + rect.height / 2), disabled: !!found.disabled };`);
      if (!point) throw new Error(`Bedienelement nicht gefunden: ${target}`);
      return point;
    },
    /** Eingeklappte Gruppen des Menübands der Reihe nach öffnen, bis das Bedienelement darin auftaucht. */
    async locateCollapsed(target) {
      const count = await run(`return document.querySelectorAll(".ribbon-group.collapsed > .ribbon-dropdown > button").length;`);
      for (let index = 0; index < count; index += 1) {
        await run(`document.querySelectorAll(".ribbon-group.collapsed > .ribbon-dropdown > button")[${index}].click(); await nap(150);`);
        const point = await ui.locate(target, ".ribbon-group-popover").catch(() => null);
        if (point) return point;
        await run(`document.querySelectorAll(".ribbon-group.collapsed > .ribbon-dropdown > button")[${index}].click(); await nap(100);`);
      }
      return null;
    },
    /** Mauszeiger auf ein Bedienelement setzen, ohne zu klicken. */
    async hover(target, within = "document") {
      const { x, y } = await ui.locate(target, within);
      await send([{ type: "pointer", id: "mouse", parameters: { pointerType: "mouse" }, actions: [{ type: "pointerMove", duration: 0, x: x - 3, y, origin: "viewport" }, { type: "pointerMove", duration: 50, x, y, origin: "viewport" }] }]);
    },
    /** Mit der Maus klicken (echte Zeigerereignisse). */
    async click(target, { double = false, triple = false, within = "document", at: offset } = {}) {
      let point;
      try {
        point = await ui.locate(target, within);
      } catch (error) {
        // Menüband zu schmal: der Knopf steckt in einer eingeklappten Gruppe (wie bei einer Person, die dort nachsieht)
        if (within !== "document" || target.startsWith("css:")) throw error;
        point = await ui.locateCollapsed(target);
        if (!point) throw error;
      }
      // gesperrte Schaltflächen werden oft kurz nach einer Eingabe frei (z. B. wenn der Code im Hintergrund entsteht)
      for (let attempt = 0; attempt < 25 && point.disabled; attempt += 1) {
        await wait(200);
        point = await ui.locate(target, within);
      }
      if (point.disabled) throw new Error(`Bedienelement ist gesperrt: ${target}`);
      const x = point.x + (offset?.x ?? 0);
      const y = point.y + (offset?.y ?? 0);
      const press = [{ type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }];
      await send([{ type: "pointer", id: "mouse", parameters: { pointerType: "mouse" }, actions: [{ type: "pointerMove", duration: 0, x, y, origin: "viewport" }, ...press, ...(double || triple ? press : []), ...(triple ? press : [])] }]);
      await release();
      await wait(120);
    },
    /** Reiter des Menübands öffnen. */
    tab: (name) => ui.click(name, { within: ".ribbon-tabs, [role=tablist]" }).catch(() => ui.click(name)),
    /** Feld eines Formular-Dialogs füllen (Beschriftung des Feldes). */
    async fill(label, value) {
      const info = await run(`
        const field = [...document.querySelectorAll(".modal label")].find((l) => l.textContent.trim().startsWith(${JSON.stringify(label)}) && l.querySelector("input, textarea, select"));
        if (!field) return null;
        const control = field.querySelector("input:not([type=checkbox]), textarea, select") ?? field.querySelector("input");
        control.setAttribute("data-e2e-field", "1");
        return { tag: control.tagName };`);
      if (!info) {
        const found = await run(`return [...document.querySelectorAll(".modal label")].map((l) => l.textContent.trim().slice(0, 40));`);
        throw new Error(`Formularfeld nicht gefunden: ${label} (vorhanden: ${found.join(" | ") || "keine"})`);
      }
      if (info.tag === "SELECT") {
        await run(`const s = document.querySelector("[data-e2e-field]"); const o = [...s.options].find((o) => o.value === ${JSON.stringify(value)} || o.textContent.trim().startsWith(${JSON.stringify(value)})); if (!o) throw new Error("Auswahl fehlt: ${value}"); s.value = o.value; s.dispatchEvent(new Event("change", { bubbles: true })); s.removeAttribute("data-e2e-field");`);
        return;
      }
      await ui.click("css:[data-e2e-field]");
      // Feld leeren: Inhalt markieren (JS, zuverlässig) und löschen, dann echt tippen
      await run(`const f = document.querySelector("[data-e2e-field]"); f.focus(); f.select?.();`);
      await ui.key("Delete");
      await ui.type(value);
      await run(`document.querySelector("[data-e2e-field]")?.removeAttribute("data-e2e-field");`);
    },
    /** Auswahlfeld des Menübands (Beschriftung) auf einen Wert setzen. */
    selectOption: (label, value) => run(`const s = [...document.querySelectorAll("select")].find((e) => (e.getAttribute("aria-label") || e.title) === ${JSON.stringify(label)});
      if (!s) throw new Error("Auswahlfeld fehlt: ${label}");
      const o = [...s.options].find((o) => o.value === ${JSON.stringify(value)} || o.textContent.trim() === ${JSON.stringify(value)});
      if (!o) throw new Error("Wert fehlt: ${value} in " + [...s.options].map((o) => o.value).join());
      s.value = o.value; s.dispatchEvent(new Event("change", { bubbles: true })); await nap(150);`),
    /** Kontrollkästchen eines Dialogs auf `on` stellen (klickt nur, wenn nötig). */
    async setChecked(label, on) {
      const state = await run(`const l = [...document.querySelectorAll(".modal label")].find((x) => x.textContent.trim().startsWith(${JSON.stringify(label)}) && x.querySelector("input[type=checkbox]")); return l ? l.querySelector("input").checked : null;`);
      if (state === null) throw new Error(`Kontrollkästchen nicht gefunden: ${label}`);
      if (state !== on) await ui.click(label, { within: ".modal" });
    },
    /** Dialog mit „OK“ (oder der Beschriftung) bestätigen. */
    async ok(label = "OK") {
      // liegen mehrere Dialoge übereinander, gilt der oberste
      await run(`document.querySelectorAll("[data-e2e-top]").forEach((e) => e.removeAttribute("data-e2e-top")); const all = document.querySelectorAll(".modal"); all[all.length - 1]?.setAttribute("data-e2e-top", "1");`);
      await ui.click(label, { within: "[data-e2e-top] .modal-footer" });
    },
    /** Ist ein Dialog offen? Gibt dessen Titel zurück. */
    dialogTitle: () => run(`for (let i = 0; i < 20 && !document.querySelector(".modal .modal-header"); i++) await nap(150);
      const all = [...document.querySelectorAll(".modal .modal-header")];
      return all.at(-1)?.textContent.trim() ?? null;`),
    /** Zustand zurücksetzen: Dialoge schließen, Startseite weg, leeres Dokument, Cursor im Text. */
    async reset(content) {
      await run(`
        for (let i = 0; i < 5 && document.querySelector(".modal"); i++) { document.querySelector(".modal-footer button")?.click(); await nap(150); }
        document.querySelector(".backstage-back")?.click(); await nap(200);
        // offene Auswahlmenüs des Menübands schließen
        document.dispatchEvent(new MouseEvent("mousedown", { bubbles: true })); document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); await nap(100);
        // Folien-Editor und Vorführung schließen
        document.querySelector(".slide-presenter")?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); await nap(100);
        document.querySelector(".slide-back")?.click(); await nap(300);
        // aus der Code-Ansicht (oder dem Folien-Editor) zurück in die visuelle Ansicht
        if (document.querySelector(".monaco-editor") && !document.querySelector(".ProseMirror")) { [...document.querySelectorAll("button")].find((b) => b.getAttribute("aria-label") === "Visuell")?.click(); await nap(600); }
        for (let i = 0; i < 50 && !document.querySelector(".ProseMirror"); i++) await nap(200);
        if (!document.querySelector(".ProseMirror")) throw new Error("Kein Editor sichtbar. Seite: " + document.body.innerText.slice(0, 300));
        const editor = document.querySelector(".ProseMirror").editor;
        editor.commands.setContent(${JSON.stringify(content ?? { type: "doc", content: [{ type: "paragraph" }] })}, { emitUpdate: true });
        await nap(200);
        editor.commands.focus("end"); await nap(150);
        // jedes Szenario beginnt im Reiter „Start“ (deutsch oder englisch)
        [...document.querySelectorAll("[role=tab]")].find((t) => ["Start", "Home"].includes(t.textContent.trim()))?.click(); await nap(150);`);
      // ein echter Klick gibt dem Fenster die Tastaturfokus zurück (nach dem Schließen eines anderen Fensters verschluckt es sonst das erste Leerzeichen)
      await ui.click("css:.ProseMirror").catch(() => undefined);
      await run(`document.querySelector(".ProseMirror").editor.commands.focus("end"); await nap(100);`);
    },
    /** Text der Code-Ansicht (Monaco zeichnet nur sichtbare Zeilen: `where` = "start" oder "end"). */
    async code(where = "start") {
      await ui.click("css:.monaco-editor .view-lines");
      await ui.key(where === "end" ? "Control+End" : "Control+Home");
      await ui.wait(300);
      return run(`return [...document.querySelectorAll(".monaco-editor .view-line")].map((l) => l.textContent.replace(/\\u00a0/g, " ")).join("\\n");`);
    },
    /**
     * Setzt das Dokument wie die Person mit F5 (mit den echten Einstellungen der Oberfläche) und liefert
     * `{ errors, text }`: Fehlermeldungen von TeX und der Text des PDFs (leer, wenn pdftotext fehlt).
     */
    async compile(name) {
      await run(`window.__visutexLastCompile = null;`);
      await ui.click("Kompilieren");
      const result = await run(`for (let i = 0; i < 300 && !window.__visutexLastCompile; i++) await nap(300); return window.__visutexLastCompile;`);
      if (!result) throw new Error("Kein Ergebnis vom Setzen");
      if (result.pdfId == null) return { errors: result.errors, text: "" };
      const path = join(profile, `${name}.pdf`);
      await run(`return await window.__TAURI_INTERNALS__.invoke("save_pdf", { pdfId: ${result.pdfId}, path: ${JSON.stringify(path)} });`);
      let text = "";
      try {
        text = execFileSync("pdftotext", ["-layout", path, "-"], { encoding: "utf8" });
      } catch { /* pdftotext fehlt */ }
      return { errors: result.errors, text };
    },
    /** Belegt das Fenster (Text tippen) und wartet, bis die App es als „nicht leer“ meldet: erst dann öffnet ein Dokument im neuen Fenster. */
    async occupy() {
      await ui.type("Belegt");
      await run(`for (let i = 0; i < 60; i++) {
          const list = await window.__TAURI_INTERNALS__.invoke("windows_list");
          const me = list.find((w) => w.label === window.__TAURI_INTERNALS__.metadata.currentWindow.label);
          if (me && !me.empty) return true;
          await nap(200);
        }
        throw new Error("Das Fenster wird nicht als belegt gemeldet");`);
    },
    /** Fenstergröße ändern (Pixel). */
    async resize(width, height = 1000) {
      await call("POST", `${at}/window/rect`, { width, height });
      await wait(600);
    },
    /**
     * WebDriver-Handle des Fensters, in dem die App `path` geöffnet hat (Fensterverzeichnis der App → Bezeichnung
     * → Handle). Wartet bis zu 20 s; gibt `null` zurück, wenn kein Fenster die Datei zeigt.
     */
    async windowFor(path, { windows, switchTo }) {
      const seen = [];
      for (let attempt = 0; attempt < 50; attempt += 1) {
        await wait(400);
        const label = await run(`const list = await window.__TAURI_INTERNALS__.invoke("windows_list"); return list.find((w) => w.path && w.path.replace(/\\\\/g, "/") === ${JSON.stringify(path)})?.label ?? null;`).catch(() => null);
        if (!label) continue;
        for (const handle of await windows()) {
          await switchTo(handle);
          const mine = await run(`return window.__TAURI_INTERNALS__.metadata.currentWindow.label;`).catch((error) => `Fehler: ${error.message}`);
          seen.push(`${handle.slice(-6)}=${mine}`);
          if (mine === label) return handle;
        }
        seen.push(`(App meint ${label})`);
      }
      ui.lastWindowSearch = seen.slice(-14).join(", ");
      return null;
    },
    /** Dokument als JSON. */
    doc: () => run(`return document.querySelector(".ProseMirror").editor.getJSON();`),
    /** LaTeX, das der Export zum aktuellen Dokument erzeugt. */
    latex: () => run(`const editor = document.querySelector(".ProseMirror").editor;
      const r = await window.__TAURI_INTERNALS__.invoke("export_document", { document: editor.getJSON(), settings: { language: "ngerman" }, customPreamble: null, exactCode: null, partial: false });
      return r.latex;`),
    screenshot,
    wait,
  };
  // `E2E_ABLAUF=1`: jede Bedienung mit Zeit ausgeben (zum Finden hängender Schritte)
  if (process.env.E2E_ABLAUF) {
    for (const [name, original] of Object.entries(ui)) {
      if (typeof original !== "function" || ["screenshot", "wait"].includes(name)) continue;
      ui[name] = async (...args) => {
        const started = Date.now();
        console.log(`   … ${name}(${args.map((a) => JSON.stringify(a)).join(", ").slice(0, 80)})`);
        const result = await original(...args);
        console.log(`     ${name} ${Date.now() - started} ms`);
        return result;
      };
    }
  }
  return ui;
}
