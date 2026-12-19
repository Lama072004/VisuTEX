// Gliederung: Wörter je Abschnitt und Verschieben.
import { test } from "node:test";
import assert from "node:assert/strict";
import { EditorState } from "@tiptap/pm/state";
import { Schema } from "@tiptap/pm/model";
import { moveSection, sections } from "../src/editor/sections.ts";

const schema = new Schema({
  nodes: { doc: { content: "block+" }, paragraph: { group: "block", content: "text*" }, heading: { group: "block", content: "text*", attrs: { level: { default: 1 } } }, text: {} },
});
const h = (level, text) => schema.node("heading", { level }, text ? [schema.text(text)] : []);
const p = (text) => schema.node("paragraph", null, text ? [schema.text(text)] : []);
const doc = schema.node("doc", null, [p("Vorwort hier"), h(1, "Eins"), p("a b c"), h(2, "Eins eins"), p("d"), h(1, "Zwei"), p("e f"), h(1, "Drei")]);
const titles = (node) => node.content.content.filter((child) => child.type.name === "heading").map((child) => child.textContent);

test("Abschnitte mit Unterabschnitten und Wortzahl", () => {
  assert.deepEqual(sections(doc).map((item) => [item.block, item.end, item.level, item.words]), [
    [1, 5, 1, 7],
    [3, 5, 2, 3],
    [5, 7, 1, 3],
    [7, 8, 1, 1],
  ]);
});

test("Abschnitt samt Inhalt verschieben", () => {
  const state = EditorState.create({ schema, doc });
  assert.deepEqual(titles(moveSection(state.tr, 5, 1).doc), ["Zwei", "Eins", "Eins eins", "Drei"]);
  assert.deepEqual(titles(moveSection(state.tr, 1, 8).doc), ["Zwei", "Drei", "Eins", "Eins eins"]);
  const moved = moveSection(state.tr, 1, 7).doc;
  assert.deepEqual(titles(moved), ["Zwei", "Eins", "Eins eins", "Drei"]);
  assert.equal(moved.child(0).textContent, "Vorwort hier");
  assert.equal(moved.childCount, doc.childCount);
  // ins eigene Innere oder an die alte Stelle: nichts
  for (const before of [1, 3, 5]) assert.equal(moveSection(state.tr, 1, before), null);
  assert.equal(moveSection(state.tr, 2, 0), null);
});
