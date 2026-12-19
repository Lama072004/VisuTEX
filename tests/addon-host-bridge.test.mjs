// Add-on-Brücke, Fenster-Seite (Plan R1, Vertrag A.4.2b): Primitive, Revision, Frist, Undo-Schritt,
// Warteschlange, Positionen wie analysis::plain_text – mit einem echten ProseMirror-Zustand in Node.
import { test } from "node:test";
import assert from "node:assert/strict";
import { getSchema } from "@tiptap/core";
import { EditorState, TextSelection } from "@tiptap/pm/state";
import { history, undo } from "@tiptap/pm/history";
import { baseExtensions } from "../src/editor/schema.ts";
import { blockTextMap, codeOffset, codePosition, createHostBridge, offsetFor, positionFor } from "../src/addons/hostBridge.ts";

const schema = getSchema(baseExtensions());
const text = (value, marks) => ({ type: "text", text: value, ...(marks ? { marks } : {}) });
const paragraph = (...content) => ({ type: "paragraph", content });

function makeDoc() {
  return schema.nodeFromJSON({
    type: "doc",
    content: [
      { type: "heading", attrs: { level: 1 }, content: [text("Einleitung")] },
      paragraph(text("Hallo "), text("Welt", [{ type: "bold" }]), text(", schöne Welt.")),
      paragraph(text("Mit "), { type: "inlineMath", attrs: { latex: "x" } }, text("Formel und "), { type: "acronym", attrs: { key: "API", short: "API", long: "Schnittstelle" } }, text(" und"), { type: "hardBreak" }, text("Umbruch")),
      { type: "tikzBlock", attrs: { code: "\\draw (0,0);", preview: "data:image/png;base64,AAAA", previewCode: "x" } },
    ],
  });
}

/** Editor-Attrappe: Zustand mit Verlauf, `dispatch` wendet an und meldet Dokumentänderungen. */
function makeEditor(onChange) {
  const editor = {
    state: EditorState.create({ doc: makeDoc(), plugins: [history()] }),
    view: {
      dispatch(tr) {
        editor.state = editor.state.apply(tr);
        if (tr.docChanged) onChange?.();
      },
    },
  };
  return editor;
}

function makeCode(initial) {
  const code = {
    value: initial,
    selection: { from: 0, to: 0 },
    edits: [],
    getValue: () => code.value,
    applyEdits: (edits) => {
      code.edits.push(edits);
      let result = code.value;
      for (const edit of [...edits].sort((a, b) => b.from - a.from)) result = result.slice(0, edit.from) + edit.text + result.slice(edit.to);
      code.value = result;
      return true;
    },
    getSelection: () => code.selection,
    setSelection: (from, to) => {
      code.selection = { from, to };
    },
  };
  return code;
}

function setup(options = {}) {
  const responses = [];
  const notices = [];
  let clock = options.clock ?? 1_000_000;
  let bridge;
  const editor = makeEditor(() => bridge.bump());
  const code = makeCode(options.code ?? "\\documentclass{article}\n\\begin{document}\nHallo Welt\n\\end{document}\n");
  const host = { mode: options.mode ?? "visual", dirty: false, confirm: options.confirm ?? true };
  bridge = createHostBridge({
    editor: () => editor,
    code: () => (host.mode === "code" ? code : null),
    state: () => ({ mode: host.mode, slidesOpen: false, path: "/p/a.tex", projectRoot: "/p", includedFiles: ["kap/eins.tex"], saved: true, dirty: host.dirty, settings: { language: "de" }, customPreamble: null, docCode: null, codeText: code.value }),
    stripPreviews: (doc) => JSON.parse(JSON.stringify(doc, (key, value) => (key === "preview" || key === "previewCode" ? "" : value))),
    respond: (requestId, payload) => responses.push({ requestId, payload }),
    markDirty: () => {
      host.dirty = true;
    },
    save: async () => ("save" in options ? options.save : { path: "/p/a.tex", kind: "tex" }),
    confirmReplace: async () => host.confirm,
    notify: (message) => notices.push(message),
    t: (value) => value,
    now: () => clock,
    extra: options.extra,
    onCancel: options.onCancel,
  });
  let id = 0;
  const send = async (method, params = {}, deadline = clock + 10_000) => {
    id += 1;
    await bridge.handle({ requestId: `w-${id}`, addonId: "abk", addonName: "Abkürzungen", method, params, deadline });
    return responses.find((entry) => entry.requestId === `w-${id}`)?.payload;
  };
  return { bridge, editor, code, host, send, responses, notices, tick: (ms) => (clock += ms) };
}

test("Klartext und Positionen wie analysis::plain_text (Atome zählen nicht, Abkürzung = Kurzform)", () => {
  const doc = makeDoc();
  assert.equal(blockTextMap(doc, 1).text, "Hallo Welt, schöne Welt.");
  assert.equal(blockTextMap(doc, 2).text, "Mit Formel und API und\nUmbruch");
  assert.equal(blockTextMap(doc, 3).text, "");
  // Rundweg Position → Versatz → Position in Textknoten
  for (const offset of [0, 3, 6, 10, 24]) {
    const pos = positionFor(doc, 1, offset);
    assert.deepEqual(offsetFor(doc, pos), { block: 1, offset }, `Versatz ${offset}`);
  }
  assert.equal(positionFor(doc, 1, 25), null);
  assert.equal(positionFor(doc, 9, 0), null);
  assert.equal(doc.textBetween(positionFor(doc, 1, 6), positionFor(doc, 1, 10)), "Welt");
  assert.equal(codeOffset("ab\ncd\n", 2, 2), 4);
  assert.equal(codeOffset("ab\ncd\n", 9, 1), null);
  assert.deepEqual(codePosition("ab\ncd\n", 4), { line: 2, column: 2 });
});

test("Momentaufnahme: Revision, Ansicht, Dokument ohne Vorschaubilder, Auswahl", async () => {
  const { editor, send } = setup();
  editor.view.dispatch(editor.state.tr.setSelection(TextSelection.create(editor.state.doc, positionFor(editor.state.doc, 1, 0), positionFor(editor.state.doc, 1, 5))));
  const answer = await send("snapshot", { doc: true, selection: true });
  assert.equal(answer.ok, true);
  const result = answer.result;
  assert.equal(result.mode, "visual");
  assert.equal(result.revision, 1);
  assert.equal(result.doc.content[3].attrs.preview, "");
  assert.equal(result.selection.text, "Hallo");
  assert.deepEqual(result.selection.from, { block: 1, offset: 0 });
  assert.deepEqual(result.selection.to, { block: 1, offset: 5 });
  assert.equal(result.selection.cursorBlock, 1);
  assert.equal(result.selection.slice.content[0].type, "paragraph");
  assert.match(result.selection.selectionId, /^v-1-/);
});

test("applyBlocks: ein Undo-Schritt, getrennt vom Tippen davor; Hinweis gebündelt", async () => {
  const { editor, send, notices, bridge } = setup();
  // Nutzer tippt zuerst (eigener Verlaufsschritt)
  editor.view.dispatch(editor.state.tr.insertText("!", positionFor(editor.state.doc, 0, 10)));
  assert.equal(bridge.revision(), 2);
  const before = editor.state.doc.toJSON();
  const answer = await send("applyBlocks", { expectRevision: 2, from: 1, deleteCount: 1, blocks: [paragraph(text("Neuer Absatz.")), paragraph(text("Noch einer."))] });
  assert.equal(answer.ok, true, JSON.stringify(answer));
  assert.deepEqual(answer.result.newBlocks, [1, 2]);
  assert.ok(answer.result.revision > 2);
  assert.equal(editor.state.doc.childCount, 5);
  assert.equal(editor.state.doc.child(1).textContent, "Neuer Absatz.");
  // Strg+Z nimmt genau die Add-on-Änderung zurück, nicht das Tippen
  undo(editor.state, editor.view.dispatch);
  assert.deepEqual(editor.state.doc.toJSON(), before);
  assert.equal(editor.state.doc.child(0).textContent, "Einleitung!");
  assert.equal(notices.length, 1);
  assert.match(notices[0], /^Abkürzungen hat das Dokument geändert/);
  // zweite Änderung innerhalb von 3 s: kein weiterer Hinweis
  const again = await send("applyBlocks", { expectRevision: bridge.revision(), from: 0, deleteCount: 1, blocks: [] });
  assert.equal(again.ok, true);
  assert.equal(again.result.newBlocks, null);
  assert.equal(notices.length, 1);
});

test("Revision passt nicht → RevisionConflict, nichts geändert", async () => {
  const { editor, send } = setup();
  const before = editor.state.doc.toJSON();
  const answer = await send("applyBlocks", { expectRevision: 7, from: 0, deleteCount: 1, blocks: [] });
  assert.equal(answer.ok, false);
  assert.equal(answer.error.code, "RevisionConflict");
  assert.equal(answer.error.data.revision, 1);
  assert.deepEqual(editor.state.doc.toJSON(), before);
});

test("Frist abgelaufen → Timeout, nichts geändert; ungültige Knoten → ImportFailed", async () => {
  const { editor, send } = setup();
  const before = editor.state.doc.toJSON();
  const late = await send("applyBlocks", { expectRevision: 1, from: 0, deleteCount: 1, blocks: [] }, 999_999);
  assert.equal(late.error.code, "Timeout");
  const bad = await send("applyBlocks", { expectRevision: 1, from: 0, deleteCount: 1, blocks: [{ type: "gibtsnicht" }] });
  assert.equal(bad.error.code, "ImportFailed");
  const range = await send("applyBlocks", { expectRevision: 1, from: 3, deleteCount: 5, blocks: [] });
  assert.equal(range.error.code, "NotFound");
  assert.deepEqual(editor.state.doc.toJSON(), before);
});

test("Warteschlange: ändernde Anfragen nacheinander, die zweite sieht die neue Revision", async () => {
  const { bridge, responses } = setup();
  const first = bridge.handle({ requestId: "a", addonId: "x", addonName: "X", method: "applyBlocks", params: { expectRevision: 1, from: 0, deleteCount: 1, blocks: [] }, deadline: null });
  const second = bridge.handle({ requestId: "b", addonId: "x", addonName: "X", method: "applyBlocks", params: { expectRevision: 1, from: 0, deleteCount: 1, blocks: [] }, deadline: null });
  await Promise.all([first, second]);
  assert.deepEqual(responses.map((entry) => entry.requestId), ["a", "b"]);
  assert.equal(responses[0].payload.ok, true);
  assert.equal(responses[1].payload.error.code, "RevisionConflict");
});

test("replaceRanges: Text ersetzen mit Auszeichnung, Treffer über Atome/Umbrüche übersprungen, ein Undo-Schritt", async () => {
  const { editor, send } = setup();
  const before = editor.state.doc.toJSON();
  const answer = await send("replaceRanges", {
    expectRevision: 1,
    ranges: [
      { block: 1, offset: 6, length: 4, text: "Erde" },
      { block: 1, offset: 19, length: 4, text: "Erde" },
      { block: 2, offset: 3, length: 3, text: "X" }, // „ Fo“ liegt über der Formel
      { block: 2, offset: 21, length: 3, text: "Y" }, // über den harten Umbruch
    ],
  });
  assert.equal(answer.ok, true, JSON.stringify(answer));
  assert.equal(answer.result.replaced, 2);
  assert.equal(answer.result.skipped, 2);
  assert.equal(editor.state.doc.child(1).textContent, "Hallo Erde, schöne Erde.");
  // erste Ersetzung übernimmt die fette Auszeichnung des Treffers
  const bold = editor.state.doc.child(1).child(1);
  assert.equal(bold.text, "Erde");
  assert.equal(bold.marks[0].type.name, "bold");
  undo(editor.state, editor.view.dispatch);
  assert.deepEqual(editor.state.doc.toJSON(), before);
});

test("insertContent: Knoten an der Auswahl; geänderte Markierung → RevisionConflict", async () => {
  const { editor, send } = setup();
  const doc = editor.state.doc;
  editor.view.dispatch(editor.state.tr.setSelection(TextSelection.create(doc, positionFor(doc, 1, 0), positionFor(doc, 1, 5))));
  const snapshot = (await send("snapshot", { selection: true })).result;
  const answer = await send("insertContent", { expectRevision: 1, selectionId: snapshot.selection.selectionId, content: [text("Servus", [{ type: "italic" }])] });
  assert.equal(answer.ok, true, JSON.stringify(answer));
  assert.equal(editor.state.doc.child(1).textContent, "Servus Welt, schöne Welt.");
  const stale = await send("insertContent", { selectionId: snapshot.selection.selectionId, text: "x" });
  assert.equal(stale.error.code, "RevisionConflict");
  assert.equal(stale.error.data.selectionChanged, true);
  const plain = await send("insertContent", { text: "§" });
  assert.equal(plain.ok, true);
});

test("select setzt die Auswahl ohne Revision zu ändern; falsche Positionsart → WrongMode", async () => {
  const { editor, send, bridge } = setup();
  const answer = await send("select", { from: { block: 1, offset: 6 }, to: { block: 1, offset: 10 } });
  assert.equal(answer.ok, true);
  const { from, to } = editor.state.selection;
  assert.equal(editor.state.doc.textBetween(from, to), "Welt");
  assert.equal(bridge.revision(), 1);
  assert.equal((await send("select", { from: { line: 1, column: 1 } })).error.code, "WrongMode");
  assert.equal((await send("select", { from: { block: 9, offset: 0 } })).error.code, "NotFound");
});

test("Code-Ansicht: editCode als ein Schritt; Vorschau verworfen → UserDeclined; Blockänderung → WrongMode", async () => {
  const { code, send, host } = setup({ mode: "code" });
  const start = code.value.indexOf("Welt");
  const answer = await send("editCode", { expectRevision: 1, edits: [{ from: start, to: start + 4, text: "Erde" }] });
  assert.equal(answer.ok, true, JSON.stringify(answer));
  assert.match(code.value, /Hallo Erde/);
  assert.equal(code.edits.length, 1);
  host.confirm = false;
  const declined = await send("editCode", { expectRevision: answer.result.revision, edits: [{ from: 0, to: 1, text: "%" }], preview: { count: 30 } }, null);
  assert.equal(declined.error.code, "UserDeclined");
  assert.equal(code.edits.length, 1);
  const wrong = await send("applyBlocks", { from: 0, deleteCount: 1, blocks: [] });
  assert.equal(wrong.error.code, "WrongMode");
  const snapshot = (await send("snapshot", { doc: true })).result;
  assert.equal(snapshot.mode, "code");
  assert.equal(snapshot.code, code.value);
  assert.equal(snapshot.doc, null);
  code.selection = { from: 0, to: 4 };
  const inserted = await send("insertContent", { text: "XY" });
  assert.equal(inserted.ok, true);
  assert.ok(code.value.startsWith("XYumentclass"));
});

test("abgebrochene Anfrage wird nicht mehr beantwortet und ändert nichts", async () => {
  const { bridge, editor, responses } = setup({ confirm: true });
  const before = editor.state.doc.toJSON();
  const pending = bridge.handle({ requestId: "z", addonId: "x", addonName: "X", method: "replaceRanges", params: { expectRevision: 1, preview: { count: 1 }, ranges: [{ block: 1, offset: 0, length: 5, text: "Hi" }] }, deadline: null });
  bridge.cancel("z");
  await pending;
  assert.equal(responses.length, 0);
  assert.deepEqual(editor.state.doc.toJSON(), before);
});

test("save: abgebrochen → UserDeclined", async () => {
  const ok = setup();
  assert.deepEqual((await ok.send("save", {}, null)).result, { path: "/p/a.tex", kind: "tex" });
  const declined = setup({ save: null });
  assert.equal((await declined.send("save", {}, null)).error.code, "UserDeclined");
  assert.equal((await declined.send("unbekannt")).error.code, "MethodNotFound");
});

test("projectInfo, weitere Primitive über extra, Abbruch meldet onCancel", async () => {
  const cancels = [];
  let release;
  const { bridge, send, responses } = setup({
    extra: (request, isCancelled) => {
      if (request.method === "compileMessages") return Promise.resolve({ messages: [] });
      if (request.method === "uiDialog") return new Promise((resolve, reject) => (release = () => (isCancelled() ? reject(new Error("weg")) : resolve({ confirmed: true }))));
      return undefined;
    },
    onCancel: (requestId) => cancels.push(requestId),
  });
  const info = await send("projectInfo");
  assert.deepEqual(info.result, { projectRoot: "/p", path: "/p/a.tex", includedFiles: ["kap/eins.tex"], saved: true, mode: "visual", revision: 1 });
  assert.deepEqual((await send("compileMessages")).result, { messages: [] });
  assert.equal((await send("gibtsnicht")).error.code, "MethodNotFound");
  // Dialog läuft, Rust bricht ab → onCancel, keine Antwort
  const pending = bridge.handle({ requestId: "w-dlg", addonId: "abk", addonName: "A", method: "uiDialog", params: {}, deadline: null });
  bridge.cancel("w-dlg");
  assert.deepEqual(cancels, ["w-dlg"]);
  release();
  await pending;
  assert.equal(responses.find((entry) => entry.requestId === "w-dlg"), undefined);
});

test("Revision vor Bereich; insertContent nur in der Ansicht, für die Rust gebaut hat; Monaco lehnt ab → Fehler", async () => {
  const { send, host, code } = setup();
  const stale = await send("applyBlocks", { expectRevision: 99, from: 50, deleteCount: 1, blocks: [] });
  assert.equal(stale.error.code, "RevisionConflict", "nicht NotFound");
  const wrong = await send("insertContent", { expectRevision: 1, mode: "code", text: "x" });
  assert.equal(wrong.error.code, "WrongMode");
  host.mode = "code";
  code.applyEdits = () => false;
  const refused = await send("editCode", { expectRevision: 1, edits: [{ from: 0, to: 0, text: "%" }] });
  assert.equal(refused.error.code, "InternalError");
});
