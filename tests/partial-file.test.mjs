// Teildateien ohne Präambel (Review-Nachprüfung M-2): Erkennung und Einrahmen zum Setzen
import { test } from "node:test";
import assert from "node:assert/strict";
import { isPartialDocument, lacksDocument, partialBody, wrapPartial } from "../src/workspace/partialFile.ts";

test("Teildatei nur ohne eigene Präambel", () => {
  assert.equal(isPartialDocument({ docState: { partial: true }, customPreamble: null }), true);
  assert.equal(isPartialDocument({ docState: { partial: true }, customPreamble: "\\documentclass{article}" }), false);
  assert.equal(isPartialDocument({ docState: { partial: false }, customPreamble: null }), false);
  assert.equal(isPartialDocument({ docState: {}, customPreamble: null }), false);
  assert.equal(isPartialDocument({ docState: null, customPreamble: null }), false);
});

test("Inhalt ohne \\begin{document} wird zum vollständigen Dokument eingerahmt", () => {
  assert.equal(lacksDocument("Kapitel mit \\chadded{neu}.\n"), true);
  assert.equal(lacksDocument("\\documentclass{article}\n\\begin {document}\nx\n\\end{document}"), false);
  const full = wrapPartial("Kapitel.\n", "\\documentclass{article}\n");
  assert.equal(full, "\\documentclass{article}\n\\begin{document}\n\nKapitel.\n\n\\end{document}\n");
  assert.equal(lacksDocument(full), false);
});

test("Auskommentiertes \\begin{document} zählt nicht", () => {
  assert.equal(lacksDocument("% früher: \\begin{document}\nKapitel.\n"), true);
  assert.equal(lacksDocument("100\\% sicher \\begin{document}"), false);
});

test("Inhalt aus dem eingerahmten Code zurückgewinnen", () => {
  const preamble = "\\documentclass{article}\n";
  assert.equal(partialBody(wrapPartial("Kapitel.\n", preamble), preamble), "Kapitel.\n");
  assert.equal(partialBody("Kapitel.\n", preamble), "Kapitel.\n");
  assert.equal(partialBody(wrapPartial("x", "\\documentclass{book}\n"), preamble), null);
  assert.equal(partialBody(`${wrapPartial("x", preamble)}Notiz\n`, preamble), null);
});
