// Rechtschreibung: Prüftext je Block, Positionen bleiben die des Editors.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Schema } from "@tiptap/pm/model";
import { spellBlocks } from "../src/editor/spellingExtension.ts";

const schema = new Schema({
  nodes: {
    doc: { content: "block+" },
    paragraph: { group: "block", content: "inline*" },
    codeBlock: { group: "block", content: "text*", code: true },
    math: { group: "inline", inline: true, atom: true },
    text: { group: "inline" },
  },
  marks: { code: {} },
});

test("Code und Elemente werden ausgeblendet, Längen bleiben", () => {
  const code = schema.text("x = 1", [schema.marks.code.create()]);
  const doc = schema.node("doc", null, [
    schema.node("paragraph", null, [schema.text("Wert "), schema.node("math"), schema.text(" und "), code]),
    schema.node("codeBlock", null, [schema.text("fn main")]),
    schema.node("paragraph", null, [schema.text("12")]),
  ]);
  assert.deepEqual(spellBlocks(doc), [{ pos: 0, text: "Wert ￼ und      " }]);
  assert.equal(doc.textBetween(1, 5), "Wert");
});
