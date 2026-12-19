// Installationsdialog für Add-ons: Pflicht-Häkchen bei Code, „Jetzt aktivieren?“ nur bei Code.
import { test } from "node:test";
import assert from "node:assert/strict";
import { asksToActivate, canInstall, clip, hasCode, needsAcknowledgement } from "../src/components/addonInstallLogic.ts";

const manifest = { id: "x", name: "X", version: "1.0.0", author: "", description: "", texFiles: [], preamble: [], snippets: [], ribbon: [], templates: [] };
const base = { manifest, icons: {}, fileCount: 1, size: 1, installedVersion: null, installedBuiltin: false, inPlace: false, code: null };
const code = {
  apiVersion: "1.0",
  start: "onActivate",
  cwd: "addon",
  platforms: ["default"],
  thisPlatform: true,
  command: "python3 main.py",
  requires: [],
  commands: [],
  events: [],
  settings: [],
  executables: [],
  changes: null,
};

test("deklaratives Add-on: kein Häkchen nötig, keine Aktivierungsfrage", () => {
  assert.equal(hasCode(base), false);
  assert.equal(needsAcknowledgement(base), false);
  assert.equal(canInstall(base, false, false), true);
  assert.equal(asksToActivate(base), false);
});

test("Code-Add-on: ohne Häkchen kein Installieren", () => {
  const preview = { ...base, code };
  assert.equal(needsAcknowledgement(preview), true);
  assert.equal(canInstall(preview, false, false), false);
  assert.equal(canInstall(preview, true, false), true);
  assert.equal(canInstall(preview, true, true), false, "während der Installation gesperrt");
  assert.equal(canInstall(null, true, false), false, "ohne Vorschau gesperrt");
});

test("Aktivierungsfrage nur für Code, der hier laufen kann und wirklich installiert wird", () => {
  assert.equal(asksToActivate({ ...base, code }), true);
  assert.equal(asksToActivate({ ...base, code: { ...code, thisPlatform: false } }), false);
  assert.equal(asksToActivate({ ...base, code, inPlace: true }), false);
});

test("Texte aus dem Add-on werden gekürzt und bereinigt", () => {
  assert.equal(clip("  a \n  b ", 10), "a b");
  assert.equal(clip("x".repeat(100), 10).length, 10);
  assert.ok(clip("x".repeat(100), 10).endsWith("…"));
});
