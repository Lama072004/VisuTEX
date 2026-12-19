// K1: Gründe der Vorschau-Hinweise.
import { test } from "node:test";
import assert from "node:assert/strict";
import { limitLines, PREVIEW_LIMIT_TEXTS } from "../src/latex/previewNotice.ts";

const identity = (text) => text;

test("feste Reihenfolge und Zahl vorangestellt", () => {
  const lines = limitLines(
    [
      { kind: "floats", count: 4 },
      { kind: "footnotes", count: 7 },
    ],
    identity,
  );
  assert.equal(lines.length, 2);
  assert.ok(lines[0].startsWith("7 Fußnoten"));
  assert.ok(lines[1].startsWith("4 Gleitobjekte"));
});

test("Singular bei genau einem", () => {
  const [line] = limitLines([{ kind: "includes", count: 1 }], identity);
  assert.equal(line, `1 ${PREVIEW_LIMIT_TEXTS.includes.one}`);
});

test("unbekannte Arten und Nullen werden ignoriert", () => {
  assert.deepEqual(limitLines([{ kind: "zukunft", count: 3 }, { kind: "floats", count: 0 }], identity), []);
  assert.deepEqual(limitLines(undefined, identity), []);
});

test("Übersetzung wird auf den Text angewandt, nicht auf die Zahl", () => {
  const [line] = limitLines([{ kind: "footnotes", count: 2 }], (text) => `[${text}]`);
  assert.ok(line.startsWith("2 [Fußnoten"));
});
