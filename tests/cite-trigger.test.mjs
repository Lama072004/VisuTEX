// Zitieren und Verweisen beim Tippen: Auslöser erkennen.
import { test } from "node:test";
import assert from "node:assert/strict";
import { continueWith, detectTrigger } from "../src/editor/citeTrigger.ts";

test("Auslöser für Zitate und Querverweise", () => {
  assert.deepEqual(detectTrigger("Siehe \\cite{knu"), { kind: "cite", command: "cite", keys: [], query: "knu", length: 9, bracket: false });
  const several = detectTrigger("\\citep{a, b,lam");
  assert.deepEqual([several.command, several.keys, several.query], ["citep", ["a", "b"], "lam"]);
  const bracket = detectTrigger("vgl. [@knuth1984; @mül");
  assert.deepEqual([bracket.keys, bracket.query, bracket.bracket, bracket.length], [["knuth1984"], "mül", true, 17]);
  assert.equal(detectTrigger("[@").length, 2);
  assert.deepEqual([detectTrigger("in \\autoref{fig:").kind, detectTrigger("in \\autoref{fig:").command], ["ref", "autoref"]);
});

test("Kein Auslöser in gewöhnlichem Text", () => {
  for (const text of ["mail@example.org", "a[@b", "\\cite{x} danach", "\\citation{x", "[1, 2", "@name"]) {
    assert.equal(detectTrigger(text), null, text);
  }
});

test("Weiterer Schlüssel hält die Schreibweise bei", () => {
  assert.equal(continueWith(detectTrigger("\\cite{a,b"), "c"), "\\cite{a,c,");
  assert.equal(continueWith(detectTrigger("[@a"), "knuth1984"), "[@knuth1984; @");
  assert.deepEqual(detectTrigger(continueWith(detectTrigger("[@x"), "k")).keys, ["k"]);
});
