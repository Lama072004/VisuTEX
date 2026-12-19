// Oberflächen-Hilfen der Code-Add-ons (Plan R1, A.4.7; AD-10): Dialog-Anfragen nur als Text,
// Felder von ui.input, Statuszeile je Fenster, Format von compile.messages.
import { test } from "node:test";
import assert from "node:assert/strict";
import { compileMessages, fieldError, initialValues, itemsForWindow, notifyText, parseDialog } from "../src/addons/addonUi.ts";

const addon = { id: "zaehler", name: "Wortzähler", icon: null };
const t = (text) => text;

test("Dialog-Anfragen: bekannte Arten, höchstens drei Knöpfe, Symbol nur als SVG-data-URL", () => {
  const message = parseDialog({ kind: "message", addon: { ...addon, icon: "javascript:alert(1)" }, title: "T", text: "<b>x</b>", buttons: ["a", "b", "c", "d"], copyable: true });
  assert.equal(message.kind, "message");
  assert.equal(message.text, "<b>x</b>", "Text bleibt Text (React setzt ihn als Textknoten)");
  assert.deepEqual(message.buttons, ["a", "b", "c"]);
  assert.equal(message.addon.icon, null);
  const icon = parseDialog({ kind: "confirm", addon: { ...addon, icon: "data:image/svg+xml;base64,PHN2Zy8+" }, title: "T", text: "?" });
  assert.equal(icon.addon.icon, "data:image/svg+xml;base64,PHN2Zy8+");
  assert.equal(icon.confirm, null);
  assert.equal(parseDialog({ kind: "html", addon, title: "T" }), null);
  assert.equal(parseDialog({ kind: "input", addon, title: "T" }), null, "Felder fehlen");
  assert.equal(parseDialog({ kind: "message", title: "T", text: "x" }).addon.name, "Add-on");
});

test("Eingabefelder: Startwerte und Prüfung", () => {
  const fields = [
    { key: "wort", type: "string", label: "Wort", default: "Hallo" },
    { key: "zahl", type: "number", label: "Zahl", default: 3, min: 1, max: 5 },
    { key: "an", type: "boolean", label: "An", default: true },
    { key: "art", type: "choice", label: "Art", default: null, choices: ["x", "y"] },
    { key: "geheim", type: "secret", label: "Schlüssel", default: null },
  ];
  const values = initialValues(fields);
  assert.deepEqual(values, { wort: "Hallo", zahl: 3, an: true, art: "x", geheim: "" });
  assert.equal(fieldError(fields, values, t), null);
  assert.match(fieldError(fields, { ...values, zahl: 9 }, t), /Bereich.*Zahl/);
  assert.match(fieldError(fields, { ...values, zahl: Number.NaN }, t), /Zahl/);
  assert.match(fieldError(fields, { ...values, wort: "x".repeat(4097) }, t), /zu lang/);
});

test("Statuszeile in allen Fenstern, Fortschritt nur im eigenen", () => {
  const items = [
    { addonId: "a", addonName: "A", kind: "status", id: "s", text: "MCP: verbunden", level: "info" },
    { addonId: "a", addonName: "A", kind: "progress", id: "p", text: "Läuft", level: "info", window: "dok-1" },
    { addonId: "b", addonName: "B", kind: "progress", id: "q", text: "Überall", level: "info" },
  ];
  assert.deepEqual(itemsForWindow(items, "main").map((item) => item.id), ["s", "q"]);
  assert.deepEqual(itemsForWindow(items, "dok-1").map((item) => item.id), ["s", "p", "q"]);
  assert.equal(notifyText("Wortzähler", "Fertig"), "Wortzähler: Fertig");
});

test("compile.messages: Felder aus A.4.7 mit Alltagstext", () => {
  const list = compileMessages(
    [
      { line: 12, column: 3, message: "Undefined control sequence.", severity: "error", kind: "undefined-command", args: ["\\foo"] },
      { line: null, message: "Irgendwas", severity: "warning" },
    ],
    t,
  );
  assert.equal(list.length, 2);
  assert.deepEqual(Object.keys(list[0]).sort(), ["column", "file", "hint", "kind", "line", "message", "severity"]);
  assert.equal(list[0].line, 12);
  assert.ok(list[0].hint && list[0].hint.length > 0, "bekannte Art hat einen Alltagstext");
  assert.equal(list[1].hint, null);
  assert.equal(list[1].file, null);
});
