// LaTeX-Kommentare als Randkommentare: Text gewinnen, bearbeiten, Trennlinien erhalten.
import { test } from "node:test";
import assert from "node:assert/strict";
import { commentText, isCommentOnly, isDividerOnly, newComment, noteComment, noteQuality, pickPdfNotes, replaceCommentText } from "../src/editor/comments.ts";

const block = [
  "% =====================================================================",
  "% Cover page (JAMK template)",
  "% =====================================================================",
].join("\n");

test("Kommentartext ohne % und Trennlinien", () => {
  assert.equal(commentText(block), "Cover page (JAMK template)");
  assert.equal(commentText("%% Zeile 1\n%%   eingerückt"), "Zeile 1\n  eingerückt");
  assert.equal(isDividerOnly("% ====="), true);
  assert.equal(isDividerOnly(block), false);
});

test("Bearbeiten ersetzt nur den Text, Trennlinien bleiben", () => {
  const edited = replaceCommentText(block, "Titelseite\nnach JAMK-Vorlage");
  assert.equal(
    edited,
    [
      "% =====================================================================",
      "% Titelseite",
      "% nach JAMK-Vorlage",
      "% =====================================================================",
    ].join("\n"),
  );
  assert.equal(newComment("Neu\n\nzweiter Absatz"), "% Neu\n%\n% zweiter Absatz");
});

test("Nur echte Kommentarblöcke gelten als Kommentar", () => {
  assert.equal(isCommentOnly(block), true);
  assert.equal(isCommentOnly(""), false, "leerer Block ist LaTeX-Code, kein Kommentar");
  assert.equal(isCommentOnly("% Hinweis\n\\vspace{1cm}"), false);
});

test("PDF-Notiz wird zu einem sicheren Kommentarblock (R2.3)", () => {
  const labels = { note: "Notiz", page: "S.", reply: "Antwort", markOnly: "(Markierung ohne Notiz)" };
  const raw = noteComment(
    {
      page: 2,
      author: "B. Treuer",
      contents: "Bitte Quelle ergänzen.\r\n\\input{boese} 100 %",
      modified: "2026-11-12T10:30:00",
      kind: "text",
      replies: [{ author: "Studentin", contents: "erledigt", modified: "" }],
    },
    labels,
    "de-DE",
  );
  const lines = raw.split("\n");
  assert.ok(lines.every((line) => line.trimStart().startsWith("%")), raw);
  assert.equal(lines[0], "% Notiz (B. Treuer, 12.11.2026, S. 3): Bitte Quelle ergänzen.");
  assert.equal(lines[1], "%   \\input{boese} 100 %");
  assert.equal(lines[2], "%   Antwort (Studentin): erledigt");
  assert.ok(isCommentOnly(raw));
  const mark = noteComment({ page: 0, author: "", contents: "", modified: "", kind: "highlight", replies: [] }, labels);
  assert.equal(mark, "% Notiz (S. 1): (Markierung ohne Notiz)");
  // Steuerzeichen und Zeilentrenner können keine Zeile ohne % erzeugen
  const tricky = noteComment({ page: 0, author: "x\u2028\\end{document}", contents: "a\u2029b\u0000c", modified: "", kind: "text", replies: [] }, labels);
  assert.ok(tricky.split("\n").every((line) => line.startsWith("%")), tricky);
});

test("Review M5: Zuordnung über eine veraltete Kompilierung ist höchstens „ungefähr“", () => {
  assert.equal(noteQuality("exact", false, true), "exact");
  assert.equal(noteQuality("exact", false, false), "approximate");
  assert.equal(noteQuality("exact", true, true), "approximate", "gedrehte Seite");
  assert.equal(noteQuality("approximate", false, true), "approximate");
  assert.equal(noteQuality("none", false, false), "none");
});

test("Review N9: nur sichtbare, gewählte Notizen werden übernommen – auch bei gleicher ID", () => {
  const entries = [
    { id: "a", quality: "exact", block: 0 },
    { id: "a", quality: "exact", block: 0 },
    { id: "b", quality: "approximate", block: 1 },
    { id: "c", quality: "none", block: null },
  ];
  const all = new Set([0, 1, 2, 3]);
  assert.equal(pickPdfNotes(entries, all, false, true).length, 4);
  assert.deepEqual(pickPdfNotes(entries, all, true, true), [entries[0], entries[1]], "ausgeblendete nicht");
  assert.deepEqual(pickPdfNotes(entries, new Set([1]), false, true), [entries[1]], "gleiche ID getrennt wählbar");
  assert.deepEqual(pickPdfNotes(entries, all, false, false), entries.slice(0, 3), "ohne Ziel nur beim Sammeln");
});
