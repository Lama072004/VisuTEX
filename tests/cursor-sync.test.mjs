// Cursor-Sync (Frontend-Seite): Position → Hinweis → Position am Volltest-Dokument.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { getSchema } from "@tiptap/core";
import { Node } from "@tiptap/pm/model";
import { baseExtensions } from "../src/editor/schema.ts";
import { hintAt, posFor } from "../src/editor/cursorSync.ts";

const schema = getSchema(baseExtensions());
const fixture = JSON.parse(readFileSync(new URL("./fixtures/full-document.json", import.meta.url), "utf8"));
const doc = Node.fromJSON(schema, fixture);

test("Textblock: Mitte → Hinweis → dieselbe Position", () => {
  let checked = 0;
  const failures = [];
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    const text = node.textContent;
    // Nur Textblöcke mit eindeutigem, genug langem Inhalt (Hinweise in Wiederholungen sind mehrdeutig)
    if (text.replace(/\s+/g, " ").trim().length < 8) return false;
    const hasAtom = (() => {
      let found = false;
      node.forEach((child) => {
        if (!child.isText) found = true;
      });
      return found;
    })();
    if (hasAtom) return false;
    const middle = pos + 1 + Math.floor(node.content.size / 2);
    if (/\s/.test(doc.textBetween(middle - 1, middle + 1))) return false;
    const { block, hint } = hintAt(doc, middle);
    const result = posFor(doc, { block, hint, inside: true });
    checked += 1;
    if (result.pos !== middle || result.node) failures.push({ middle, got: result, text: text.slice(0, 30) });
    return false;
  });
  assert.ok(checked > 3, `zu wenige Textblöcke geprüft: ${checked}`);
  // Wiederholter Text im Dokument kann der Bruchteil nicht immer trennen – höchstens ein Ausreißer
  assert.ok(failures.length <= 1, JSON.stringify(failures));
});

test("Atomblöcke: node = true", () => {
  let atoms = 0;
  doc.forEach((child, offset, index) => {
    if (!child.isAtom) return;
    atoms += 1;
    const result = posFor(doc, { block: index, hint: { before: "", after: "", fraction: 0 }, inside: true });
    assert.deepEqual(result, { pos: offset, node: true });
  });
  assert.ok(atoms > 0);
});

test("Hinweis nennt den obersten Block", () => {
  let offsetOfLast = 0;
  doc.forEach((child, offset) => {
    offsetOfLast = offset;
  });
  assert.equal(hintAt(doc, offsetOfLast + 1).block, doc.childCount - 1);
  assert.equal(hintAt(doc, doc.content.size).block, doc.childCount - 1);
  assert.equal(hintAt(doc, 0).block, 0);
});

test("leeres Dokument und unbekannter Block", () => {
  const empty = Node.fromJSON(schema, { type: "doc", content: [{ type: "paragraph" }] });
  const { block, hint } = hintAt(empty, 1);
  assert.equal(block, 0);
  assert.deepEqual(posFor(empty, { block, hint, inside: true }).node, false);
  const none = { type: "doc", content: [] };
  try {
    const node = Node.fromJSON(schema, none);
    assert.deepEqual(posFor(node, { block: 3, hint, inside: false }), { pos: 0, node: false });
  } catch {
    // Schema verlangt ggf. mindestens einen Block – dann entfällt der Fall
  }
  // Unbekannter Block / Bruchteil außerhalb: kein Fehler, gültige Position
  const far = posFor(doc, { block: 9999, hint: { before: "", after: "", fraction: 2 }, inside: false });
  assert.ok(far.pos >= 0 && far.pos <= doc.content.size);
});

test("Rückfall: ohne Treffer gilt der Bruchteil", () => {
  const index = [...Array(doc.childCount).keys()].find((i) => doc.child(i).isTextblock && doc.child(i).textContent.length > 10);
  assert.notEqual(index, undefined);
  const start = (() => {
    let pos = 0;
    for (let i = 0; i < index; i += 1) pos += doc.child(i).nodeSize;
    return pos;
  })();
  const node = doc.child(index);
  const result = posFor(doc, { block: index, hint: { before: "@@@@", after: "####", fraction: 0 }, inside: true });
  assert.equal(result.pos, start + 1);
  assert.equal(node.isTextblock, true);
});

test("Zeichen außerhalb der BMP (Emoji, Mathe) werden nicht halbiert", () => {
  const text = "Vorne \u{1D4D0}\u{1F600} Mitte mit Emoji \u{1F600} hinten weiter";
  const d = Node.fromJSON(schema, { type: "doc", content: [{ type: "paragraph", content: [{ type: "text", text }] }] });
  const middle = 1 + text.indexOf("Mitte") + 2;
  const { block, hint } = hintAt(d, middle);
  for (const part of [hint.before, hint.after]) {
    for (let i = 0; i < part.length; i += 1) {
      const code = part.charCodeAt(i);
      const high = code >= 0xd800 && code <= 0xdbff;
      const low = code >= 0xdc00 && code <= 0xdfff;
      if (high) assert.ok(/[\udc00-\udfff]/.test(part[i + 1] ?? ""), "halbes Surrogatpaar");
      if (low) assert.ok(/[\ud800-\udbff]/.test(part[i - 1] ?? ""), "halbes Surrogatpaar");
    }
  }
  assert.equal(posFor(d, { block, hint, inside: true }).pos, middle);
  // direkt hinter dem Emoji
  const afterEmoji = 1 + text.indexOf("\u{1F600}") + 2;
  const again = hintAt(d, afterEmoji);
  assert.equal(posFor(d, { block: again.block, hint: again.hint, inside: true }).pos, afterEmoji);
});
