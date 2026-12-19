// Verknüpfte Daten: finden, aktualisieren (ein Undo-Schritt), Formatierung behalten.
import { test } from "node:test";
import assert from "node:assert/strict";
import { EditorState } from "@tiptap/pm/state";
import { history, undo } from "@tiptap/pm/history";
import { Schema } from "@tiptap/pm/model";
import { applyUpdates, buildTable, chartSource, collectLinks, findItem, fingerprint, itemNode, tableRows } from "../src/data/links.ts";

const schema = new Schema({
  nodes: {
    doc: { content: "block+" },
    paragraph: { group: "block", content: "inline*" },
    table: { group: "block", content: "tableRow+", attrs: { dataLink: { default: null }, columnSpec: { default: null }, rowRules: { default: null }, caption: { default: "" } } },
    tableRow: { content: "(tableCell | tableHeader)+" },
    tableCell: { content: "paragraph+", attrs: { align: { default: null }, colspan: { default: 1 }, rowspan: { default: 1 } } },
    tableHeader: { content: "paragraph+", attrs: { align: { default: null }, colspan: { default: 1 }, rowspan: { default: 1 } } },
    tikzBlock: { group: "block", attrs: { code: { default: "" } } },
    dataValue: { group: "inline", inline: true, atom: true, attrs: { link: { default: null }, text: { default: "" } } },
    text: { group: "inline" },
  },
  marks: { bold: {} },
});

const link = { file: "Daten/a.csv", header: true, format: { thousands: false, percent: false }, fingerprint: "" };

test("Verknüpfungen in Tabelle, Diagramm und Text werden gefunden", () => {
  const chart = `% VisuTeX-Diagramm: ${JSON.stringify({ kind: "bar", source: link })}\n\\begin{axis}\\end{axis}`;
  assert.deepEqual(chartSource(chart), link);
  assert.equal(chartSource("\\draw (0,0) -- (1,1);"), null);
  assert.equal(chartSource("% VisuTeX-Diagramm: {kaputt"), null);
  const doc = schema.node("doc", null, [
    buildTable(schema, [["x"], ["1"]], link),
    schema.node("tikzBlock", { code: chart }),
    schema.node("paragraph", null, [schema.text("U = "), schema.node("dataValue", { link, text: "5" })]),
    schema.node("paragraph"),
  ]);
  assert.deepEqual(collectLinks(doc).map((item) => item.kind), ["table", "chart", "value"]);
});

test("Gleiche Maße: nur geänderte Zellen neu, Formatierung bleibt, ein Undo-Schritt", () => {
  let table = buildTable(schema, [["t", "U"], ["1", "2"]], link);
  // Fettdruck in einer Zelle, Spaltendefinition aus dem Code
  let state = EditorState.create({ schema, doc: schema.node("doc", null, [table]), plugins: [history()] });
  const boldPos = 0 + 1 + table.child(0).nodeSize + 1 + table.child(1).child(0).nodeSize + 2;
  state = state.apply(state.tr.addMark(boldPos, boldPos + 1, schema.marks.bold.create()).setNodeMarkup(0, undefined, { ...table.attrs, columnSpec: "|l|r|" }));
  table = state.doc.child(0);
  const before = state.doc;
  const next = buildTable(schema, [["t", "U"], ["1", "3,5"]], { ...link, fingerprint: "neu" }, table);
  assert.equal(next.child(0).child(0), table.child(0).child(0));
  assert.equal(next.attrs.columnSpec, "|l|r|");
  assert.equal(next.child(1).child(1).firstChild.firstChild.marks[0]?.type.name, "bold");
  state = state.apply(applyUpdates(state.tr, [{ pos: 0, node: next }]));
  assert.deepEqual(tableRows(state.doc.child(0)), [["t", "U"], ["1", "3,5"]]);
  assert.equal(undo(state, (tr) => (state = state.apply(tr))), true);
  assert.ok(state.doc.eq(before));
});

test("Andere Maße: Tabelle neu, Kopfzeile und Beschriftung bleiben", () => {
  const old = buildTable(schema, [["a", "b"], ["1", "2"]], link);
  const titled = old.type.create({ ...old.attrs, caption: "Messung", columnSpec: "ll", rowRules: [1] }, old.content);
  const next = buildTable(schema, [["a", "b", "c"], ["1", "2", "3"]], link, titled);
  assert.equal(next.attrs.caption, "Messung");
  assert.equal(next.attrs.columnSpec, null);
  assert.deepEqual(next.attrs.rowRules, [1]);
  assert.equal(next.child(0).child(2).type.name, "tableHeader");
  assert.equal(next.child(1).child(2).type.name, "tableCell");
});

test("Veraltete Positionen treffen nie ein anderes Element", () => {
  const value = (text) => schema.node("dataValue", { link, text });
  const before = schema.node("doc", null, [schema.node("paragraph", null, [schema.text("U = "), value("5")])]);
  const [item] = collectLinks(before);
  const after = schema.node("doc", null, [schema.node("paragraph", null, [schema.text("Die Spannung U = "), value("5")])]);
  assert.equal(itemNode(after, item), null);
  assert.equal(findItem(after, item)?.pos, collectLinks(after)[0].pos);
  const gone = schema.node("doc", null, [schema.node("paragraph", null, [schema.text("nur Text, lang genug")])]);
  assert.equal(findItem(gone, item), null);
  assert.equal(itemNode(gone, { ...item, pos: 9999 }), null);
});

test("Fingerabdruck entspricht dem aus Rust", async () => {
  // derselbe Wert steht im Test von `core::daten::fingerprint`
  assert.equal(await fingerprint([["x", "1"], ["y", "2"]]), "8010110ec0f2");
  assert.equal(await fingerprint([["x", "1"], ["y", "2"]]), await fingerprint([["x", "1\r"], ["y", "2"]]));
  assert.notEqual(await fingerprint([["ab"]]), await fingerprint([["a", "b"]]));
  assert.equal((await fingerprint([])).length, 12);
});
