// Sparsame Umwandlung des Dokuments: gleiches Ergebnis wie vollständig, unveränderte Blöcke wiederverwendet.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Schema } from "@tiptap/pm/model";
import { documentJson, stripPreviews } from "../src/workspace/documentJson.ts";

const schema = new Schema({
  nodes: {
    doc: { content: "block+" },
    paragraph: { group: "block", content: "text*", attrs: { align: { default: "left" } } },
    tikzBlock: { group: "block", attrs: { code: { default: "" }, preview: { default: "" }, previewCode: { default: "" } } },
    text: {},
  },
});
const paragraph = (text) => schema.node("paragraph", null, text ? schema.text(text) : []);
const editor = (doc) => ({ state: { doc } });

test("Ergebnis wie vollständige Umwandlung ohne Vorschaubilder", () => {
  const doc = schema.node("doc", null, [
    paragraph("eins"),
    paragraph(""),
    schema.node("tikzBlock", { code: "\\draw;", preview: "data:…", previewCode: "x" }),
  ]);
  const result = documentJson(editor(doc));
  assert.deepEqual(result, stripPreviews(doc.toJSON()));
  assert.equal(result.content[2].attrs.preview, "");
});

test("Nur geänderte Blöcke werden neu umgewandelt", () => {
  const first = paragraph("bleibt");
  const before = documentJson(editor(schema.node("doc", null, [first, paragraph("alt")])));
  const after = documentJson(editor(schema.node("doc", null, [first, paragraph("neu")])));
  assert.equal(after.content[0], before.content[0]);
  assert.equal(after.content[1].content[0].text, "neu");
});
