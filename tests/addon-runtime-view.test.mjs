// Verwaltung der Code-Add-ons (Plan R1 A.5.3, AD-11): Zustands-Chip, offene Anfragen/„antwortet nicht“,
// Einstellungsformular (Werte, nur geänderte Felder, Prüfung inkl. secret).
import { test } from "node:test";
import assert from "node:assert/strict";
import { changedSettings, requestsNote, restartInSeconds, settingsDraft, sinceText, stateChip } from "../src/addons/addonRuntimeView.ts";
import { fieldError } from "../src/addons/addonUi.ts";

test("Zustands-Chip", () => {
  assert.deepEqual(stateChip(undefined), { kind: "off", label: "gestoppt" });
  assert.deepEqual(stateChip({ state: "running" }), { kind: "running", label: "läuft" });
  assert.deepEqual(stateChip({ state: "starting" }), { kind: "starting", label: "startet …" });
  assert.deepEqual(stateChip({ state: "stopping" }), { kind: "stopping", label: "beendet sich …" });
  assert.deepEqual(stateChip({ state: "failed", reasonKind: "requirement" }), { kind: "failed", label: "Fehler" });
  assert.equal(stateChip({ state: "stopped", reasonKind: "disabled" }).kind, "off");
  assert.equal(stateChip({ state: "stopped", reasonKind: "user" }).kind, "off");
  assert.equal(stateChip({ state: "stopped", reasonKind: "crashed" }).kind, "failed");
});

test("Offene Anfragen und „antwortet nicht“", () => {
  const base = { state: "running", pendingRequests: 0, openIncoming: 0 };
  assert.equal(requestsNote(base), null);
  assert.deepEqual(requestsNote({ ...base, pendingRequests: 2, oldestRequestMs: 1200 }), { kind: "pending", pending: 2, seconds: 1 });
  assert.deepEqual(requestsNote({ ...base, pendingRequests: 1, oldestRequestMs: 7400 }), { kind: "unresponsive", pending: 1, seconds: 7 });
  assert.equal(requestsNote({ ...base, state: "stopped", pendingRequests: 3, oldestRequestMs: 9000 }), null);
});

test("Zeitangaben", () => {
  assert.equal(restartInSeconds({}, 0), null);
  assert.equal(restartInSeconds({ restartAt: 4500 }, 1000), 4);
  assert.equal(restartInSeconds({ restartAt: 500 }, 1000), 0);
  assert.equal(sinceText(0, 30_000), "30 s");
  assert.equal(sinceText(0, 5 * 60_000), "5 min");
  assert.equal(sinceText(0, 3 * 3_600_000), "3 h");
});

const schema = [
  { key: "name", type: "string", label: "Name", default: "Welt" },
  { key: "anzahl", type: "number", label: "Anzahl", default: 3, min: 1, max: 5 },
  { key: "an", type: "boolean", label: "An", default: false },
  { key: "art", type: "choice", label: "Art", default: "x", choices: ["x", "y"] },
  { key: "schluessel", type: "secret", label: "Schlüssel", default: "" },
];

test("Formularwerte: gespeicherte Werte, sonst Vorgabe; unpassende Typen werden verworfen", () => {
  const draft = settingsDraft(schema, { name: "Anna", anzahl: "viel", an: true, art: "z", schluessel: "geheim" });
  assert.deepEqual(draft, { name: "Anna", anzahl: 3, an: true, art: "x", schluessel: "geheim" });
  assert.deepEqual(settingsDraft(schema, {}), { name: "Welt", anzahl: 3, an: false, art: "x", schluessel: "" });
});

test("Nur geänderte Felder werden gesendet", () => {
  const before = settingsDraft(schema, {});
  assert.deepEqual(changedSettings(schema, before, { ...before }), {});
  assert.deepEqual(changedSettings(schema, before, { ...before, anzahl: 4, schluessel: "neu" }), { anzahl: 4, schluessel: "neu" });
});

test("Prüfung: Zahl im Bereich, Text nicht zu lang (auch secret)", () => {
  const t = (text) => text;
  const ok = settingsDraft(schema, {});
  assert.equal(fieldError(schema, ok, t), null);
  assert.match(fieldError(schema, { ...ok, anzahl: 9 }, t), /außerhalb/);
  assert.match(fieldError(schema, { ...ok, anzahl: Number.NaN }, t), /Zahl/);
  assert.match(fieldError(schema, { ...ok, schluessel: "x".repeat(5000) }, t), /zu lang/);
});
