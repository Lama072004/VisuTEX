// K4: Alltagstexte zu den Meldungsarten aus core/texlog.rs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { TEX_ERRORS, explain, fill, groupMessages, canJump } from "../src/latex/texErrors.ts";

/** Alle Arten, die Rust vergibt (Quelltext ohne Testteil + compile.rs). */
function rustKinds() {
  const texlog = readFileSync(new URL("../src-tauri/src/core/texlog.rs", import.meta.url), "utf8");
  const compile = readFileSync(new URL("../src-tauri/src/compile.rs", import.meta.url), "utf8");
  const code = texlog.slice(0, texlog.indexOf("#[cfg(test)]"));
  const kinds = new Set();
  for (const match of code.matchAll(/\(\s*"([a-z]+(?:-[a-z]+)*)"\s*,/g)) kinds.add(match[1]);
  for (const match of `${code}\n${compile}`.matchAll(/with_kind\(\s*"([a-z]+(?:-[a-z]+)*)"/g)) kinds.add(match[1]);
  return kinds;
}

const identity = (text) => text;

test("jede Art aus Rust hat einen Eintrag", () => {
  const kinds = rustKinds();
  assert.ok(kinds.size >= 25, `nur ${kinds.size} Arten gefunden`);
  for (const kind of kinds) assert.ok(TEX_ERRORS[kind], `Eintrag für „${kind}“ fehlt`);
});

test("Tabelle enthält keine Rückwärtsstriche oder Anführungszeichen (i18n-Erfassung)", () => {
  for (const [kind, entry] of Object.entries(TEX_ERRORS)) {
    for (const text of [entry.title, entry.explanation, entry.tip ?? ""]) {
      assert.ok(!text.includes("\\") && !text.includes('"'), `${kind}: ${text}`);
    }
  }
});

test("explain füllt Platzhalter nach der Übersetzung", () => {
  const translate = (text) => text.replace("Unbekannter Befehl", "Unknown command");
  const result = explain({ kind: "undefined-command", args: ["\foo"], message: "x" }, translate);
  assert.equal(result.title, "Unknown command \foo");
  assert.equal(result.known, true);
  assert.ok(result.tip);
});

test("unbekannte Platzhalter bleiben stehen, bekannte Parameter werden ersetzt", () => {
  assert.equal(fill("a {0} b {1} c {2}", ["x", "y"]), "a x b y c {2}");
  assert.equal(fill("{0}", undefined), "{0}");
});

test("unbekannte Art fällt auf das Original zurück", () => {
  const result = explain({ message: "! Dimension too large." }, identity);
  assert.equal(result.known, false);
  assert.equal(result.explanation, "! Dimension too large.");
  const other = explain({ kind: "gibt-es-nicht", message: "Original" }, identity);
  assert.equal(other.explanation, "Original");
});

test("Aktionen: Paket nachladen und neu kompilieren", () => {
  assert.equal(explain({ kind: "file-not-found", args: ["a.sty"], message: "" }, identity).action, "packages");
  assert.equal(explain({ kind: "undefined-reference", args: ["a"], message: "" }, identity).action, "recompile");
});

test("gleiche Art und Parameter werden zusammengefasst", () => {
  const base = { severity: "warning", message: "m" };
  const groups = groupMessages([
    { ...base, kind: "undefined-reference", args: ["a"] },
    { ...base, kind: "undefined-reference", args: ["a"] },
    { ...base, kind: "undefined-reference", args: ["b"] },
    { ...base, message: "roh" },
    { ...base, message: "roh" },
  ]);
  assert.deepEqual(groups.map((group) => group.count), [2, 1, 2]);
});

test("Sprung nur bei Zeile im Hauptdokument", () => {
  assert.equal(canJump({ line: 3, file: undefined }), true);
  assert.equal(canJump({ line: 3, file: "x.sty" }), false);
  assert.equal(canJump({ line: null }), false);
});
