// Nach dem Öffnen eines Dokuments darf Strg+Z es nicht leeren.
import { test } from "node:test";
import assert from "node:assert/strict";
import { EditorState } from "@tiptap/pm/state";
import { history, undo, undoDepth, redoDepth } from "@tiptap/pm/history";
import { Schema } from "@tiptap/pm/model";
import { historyReset } from "../src/editor/historyReset.ts";

const schema = new Schema({ nodes: { doc: { content: "paragraph+" }, paragraph: { content: "text*" }, text: {} } });

test("Verlauf ist nach dem Zurücksetzen leer, spätere Änderungen sind wieder umkehrbar", () => {
  let state = EditorState.create({ schema, plugins: [history()] });
  state = state.apply(state.tr.insertText("geladen", 1));
  assert.equal(undoDepth(state), 1);
  state = state.apply(historyReset(state));
  assert.equal(undoDepth(state), 0);
  assert.equal(redoDepth(state), 0);
  assert.equal(undo(state), false);
  state = state.apply(state.tr.insertText("Neu ", 1));
  assert.equal(undoDepth(state), 1);
  undo(state, (tr) => (state = state.apply(tr)));
  assert.equal(state.doc.textContent, "geladen");
});

test("Ohne Verlaufs-Erweiterung passiert nichts", () => {
  assert.equal(historyReset(EditorState.create({ schema })), null);
});
