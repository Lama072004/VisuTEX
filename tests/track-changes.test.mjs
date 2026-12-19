// Änderungen nachverfolgen (R2.1): Transaktionslogik und Annehmen/Ablehnen ohne DOM
// (src/editor/trackChanges.ts) mit dem echten Editor-Schema.
import { test } from "node:test";
import assert from "node:assert/strict";
import { getSchema } from "@tiptap/core";
import { Node } from "@tiptap/pm/model";
import { EditorState, TextSelection } from "@tiptap/pm/state";
import { history, undo } from "@tiptap/pm/history";
import { baseExtensions } from "../src/editor/schema.ts";
import {
  changesAt,
  extendRange,
  finalSlice,
  listChanges,
  markInserted,
  neighbourChange,
  reconcileChanges,
  resolveChanges,
  trackTransaction,
  stripChangesFromSlice,
} from "../src/editor/trackChanges.ts";
import { Slice } from "@tiptap/pm/model";
import { AllSelection } from "@tiptap/pm/state";

const schema = getSchema(baseExtensions());
const type = schema.marks.trackedChange;
let groups = 0;
const options = (author = "AB") => ({ author, date: "", newGroup: () => `g${++groups}` });

function stateOf(content, plugins = []) {
  const doc = Node.fromJSON(schema, { type: "doc", content: [{ type: "paragraph", content }] });
  return EditorState.create({ schema, doc, plugins });
}

/** Wendet `build(state)` als Benutzertransaktion an – mit Nachverfolgung. */
function apply(state, build, author = "AB") {
  const tr = build(state);
  const { transaction, structural } = trackTransaction(state, tr, options(author));
  return { state: state.apply(transaction ?? tr), structural, tracked: !!transaction };
}

/** Absatzinhalt als Liste [Text, Art|"", Kürzel]. */
function runs(state) {
  const result = [];
  state.doc.firstChild.forEach((node) => {
    const mark = type.isInSet(node.marks);
    const text = node.isText ? node.text : `<${node.type.name}>`;
    const kind = mark ? String(mark.attrs.kind) : "";
    const last = result[result.length - 1];
    if (last && last[1] === kind && last[2] === (mark?.attrs.author ?? "") && kind === "") last[0] += text;
    else result.push([text, kind, mark ? String(mark.attrs.author) : ""]);
  });
  return result;
}

const text = (value, marks) => (marks ? { type: "text", text: value, marks } : { type: "text", text: value });
const tc = (kind, author = "AB", group = "") => ({ type: "trackedChange", attrs: { kind, author, comment: "", group, options: "", date: "" } });

test("Tippen wird als Einfügung markiert, Weitertippen setzt sie fort", () => {
  let state = stateOf([text("Hallo Welt")]);
  ({ state } = apply(state, (s) => s.tr.insertText("schöne ", 7)));
  ({ state } = apply(state, (s) => s.tr.insertText("!", 14)));
  assert.deepEqual(runs(state), [["Hallo ", "", ""], ["schöne !", "added", "AB"], ["Welt", "", ""]]);
  assert.equal(listChanges(state.doc, type).length, 1, "ein zusammenhängender Lauf");
});

test("Rücktaste in fremdem Text markiert als gelöscht und springt davor", () => {
  let state = stateOf([text("abc")]);
  state = state.apply(state.tr.setSelection(TextSelection.create(state.doc, 4)));
  ({ state } = apply(state, (s) => s.tr.delete(3, 4)));
  assert.deepEqual(runs(state), [["ab", "", ""], ["c", "deleted", "AB"]]);
  assert.equal(state.selection.head, 3, "Schreibmarke vor der Löschung");
  // nochmal Rücktaste: nächstes Zeichen
  ({ state } = apply(state, (s) => s.tr.delete(2, 3)));
  assert.deepEqual(runs(state), [["a", "", ""], ["bc", "deleted", "AB"]]);
  assert.equal(state.doc.textContent, "abc", "nichts geht verloren");
});

test("Entf löscht vorwärts und setzt die Schreibmarke dahinter", () => {
  let state = stateOf([text("abc")]);
  state = state.apply(state.tr.setSelection(TextSelection.create(state.doc, 2)));
  ({ state } = apply(state, (s) => s.tr.delete(2, 3)));
  assert.deepEqual(runs(state), [["a", "", ""], ["b", "deleted", "AB"], ["c", "", ""]]);
  assert.equal(state.selection.head, 3);
});

test("Rücktaste in eigenem neuem Text löscht wirklich", () => {
  let state = stateOf([text("ab"), text("neu", [tc("added")])]);
  ({ state } = apply(state, (s) => s.tr.delete(5, 6)));
  assert.deepEqual(runs(state), [["ab", "", ""], ["ne", "added", "AB"]]);
  // Text eines anderen Autors wird dagegen als gelöscht markiert
  ({ state } = apply(state, (s) => s.tr.delete(4, 5), "CD"));
  assert.deepEqual(runs(state), [["ab", "", ""], ["n", "added", "AB"], ["e", "deleted", "CD"]]);
});

test("Markieren und Tippen wird zur Ersetzung (neu vor alt, gleiche Gruppe)", () => {
  let state = stateOf([text("Wir benutzen das")]);
  state = state.apply(state.tr.setSelection(TextSelection.create(state.doc, 5, 13)));
  ({ state } = apply(state, (s) => s.tr.insertText("verwenden")));
  assert.deepEqual(runs(state), [["Wir ", "", ""], ["verwenden", "replacedNew", "AB"], ["benutzen", "replacedOld", "AB"], [" das", "", ""]]);
  assert.equal(state.selection.head, 5 + "verwenden".length, "Schreibmarke hinter dem neuen Text");
  const [entry] = listChanges(state.doc, type);
  assert.equal(entry.kind, "replaced");
  assert.equal(entry.text, "verwenden");
  assert.equal(entry.oldText, "benutzen");
  // Weitertippen gehört zur Ersetzung
  ({ state } = apply(state, (s) => s.tr.insertText("!", 14)));
  assert.equal(listChanges(state.doc, type)[0].text, "verwenden!");
});

test("Schreiben in gelöschten Text landet hinter der Löschung", () => {
  let state = stateOf([text("a"), text("weg", [tc("deleted")]), text("b")]);
  ({ state } = apply(state, (s) => s.tr.insertText("X", 3)));
  assert.deepEqual(runs(state), [["a", "", ""], ["weg", "deleted", "AB"], ["X", "added", "AB"], ["b", "", ""]]);
});

test("Absatz teilen wird nicht markiert (Struktur)", () => {
  const state = stateOf([text("ab")]);
  const result = apply(state, (s) => s.tr.split(2));
  assert.equal(result.structural, true);
  assert.equal(result.tracked, false);
  assert.equal(result.state.doc.childCount, 2);
});

test("Eigenen Ersetzungstext ganz löschen macht aus dem alten Text eine Löschung", () => {
  let state = stateOf([text("neu", [tc("replacedNew", "AB", "g")]), text("alt", [tc("replacedOld", "AB", "g")])]);
  ({ state } = apply(state, (s) => s.tr.delete(1, 4)));
  assert.deepEqual(runs(state), [["alt", "deleted", "AB"]]);
});

test("Annehmen und Ablehnen je Art; alles in einer Transaktion", () => {
  const content = [
    text("A"),
    text("neu", [tc("added")]),
    text("B"),
    text("weg", [tc("deleted", "CD")]),
    text("C"),
    text("X", [tc("replacedNew", "AB", "g")]),
    text("Y", [tc("replacedOld", "AB", "g")]),
  ];
  const state = stateOf(content);
  const entries = listChanges(state.doc, type);
  assert.deepEqual(entries.map((entry) => entry.kind), ["added", "deleted", "replaced"]);
  const accepted = state.apply(resolveChanges(state, entries, true));
  assert.equal(accepted.doc.textContent, "AneuBCX");
  assert.equal(listChanges(accepted.doc, type).length, 0);
  const rejected = state.apply(resolveChanges(state, entries, false));
  assert.equal(rejected.doc.textContent, "ABwegCY");
  assert.equal(listChanges(rejected.doc, type).length, 0);
  // nur einen Eintrag annehmen
  const one = state.apply(resolveChanges(state, [entries[1]], true));
  assert.equal(one.doc.textContent, "AneuBCXY");
  assert.equal(listChanges(one.doc, type).length, 2);
  assert.equal(neighbourChange(entries, 0, 1).kind, "added");
  assert.equal(neighbourChange(entries, 100, -1).kind, "replaced");
});

test("Zitat in einer Löschung bleibt erhalten und wird mitmarkiert", () => {
  let state = stateOf([text("vgl. "), { type: "citation", attrs: { keys: "knuth" } }, text(".")]);
  ({ state } = apply(state, (s) => s.tr.delete(1, 7)));
  assert.deepEqual(runs(state), [["vgl. ", "deleted", "AB"], ["<citation>", "deleted", "AB"], [".", "", ""]]);
  const rejected = state.apply(resolveChanges(state, listChanges(state.doc, type), true));
  assert.equal(rejected.doc.firstChild.childCount, 1);
});

test("Rückgängig stellt den Stand vor der Änderung her und wird nicht verfolgt", () => {
  let state = stateOf([text("abc")], [history()]);
  ({ state } = apply(state, (s) => s.tr.insertText("X", 2, 3)));
  assert.equal(listChanges(state.doc, type).length, 1);
  let undone = null;
  undo(state, (tr) => {
    const { transaction } = trackTransaction(state, tr, options());
    assert.equal(transaction, null, "Rückgängig wird nicht umgeschrieben");
    undone = state.apply(tr);
  });
  assert.equal(undone.doc.textContent, "abc");
  assert.equal(listChanges(undone.doc, type).length, 0);
});

test("Eingefügter Inhalt verliert fremde Änderungsmarken", () => {
  const doc = Node.fromJSON(schema, { type: "paragraph", content: [text("x", [tc("deleted", "ZZ")])] });
  const slice = stripChangesFromSlice(new Slice(doc.content, 0, 0), type);
  assert.equal(type.isInSet(slice.content.firstChild.marks), undefined);
  // und wird bei aktiver Nachverfolgung als eigene Einfügung markiert
  let state = stateOf([text("ab")]);
  ({ state } = apply(state, (s) => s.tr.replace(2, 2, new Slice(doc.content, 0, 0))));
  assert.deepEqual(runs(state), [["a", "", ""], ["x", "added", "AB"], ["b", "", ""]]);
});

// ---------------------------------------------------------------- Review-Befunde (2026-12-05)

function docOf(paragraphs, plugins = []) {
  const doc = Node.fromJSON(schema, { type: "doc", content: paragraphs.map((content) => ({ type: "paragraph", content })) });
  return EditorState.create({ schema, doc, plugins });
}

test("H2: veraltete Einträge löschen nie fremden Text (anderes Dokument, verschobene Stelle)", () => {
  const a = stateOf([text("Alpha "), text("weg", [tc("deleted", "CD")]), text(" Ende")]);
  const [stale] = listChanges(a.doc, type);
  // Dokument B: an derselben Stelle steht normaler Text, keine Änderung
  const b = stateOf([text("Ganz anderer Inhalt ohne Änderung")]);
  assert.equal(resolveChanges(b, [stale], true), null, "nichts tun statt falschen Text löschen");
  assert.deepEqual(reconcileChanges(b.doc, type, [stale]), []);
  // Dokument C: dieselbe Änderung, aber verschoben → wird eindeutig wiedergefunden
  const c = stateOf([text("Vorne mehr Text. Alpha "), text("weg", [tc("deleted", "CD")]), text(" Ende")]);
  const accepted = c.apply(resolveChanges(c, [stale], true));
  assert.equal(accepted.doc.textContent, "Vorne mehr Text. Alpha  Ende");
  // Zwei gleiche Änderungen an anderer Stelle → nicht eindeutig → nichts
  const d = stateOf([text("x"), text("weg", [tc("deleted", "CD")]), text("y z"), text("weg", [tc("deleted", "CD")])]);
  assert.equal(resolveChanges(d, [stale], true), null);
});

test("M2: Einfügen bringt nur die Endfassung (gelöschter Text entfällt)", () => {
  const source = Node.fromJSON(schema, {
    type: "paragraph",
    content: [text("A"), text("alt", [tc("deleted", "ZZ")]), text("neu", [tc("added", "ZZ")]), text("X", [tc("replacedNew", "ZZ", "g")]), text("Y", [tc("replacedOld", "ZZ", "g")])],
  });
  const slice = finalSlice(new Slice(source.content, 0, 0), type);
  let plain = "";
  slice.content.forEach((node) => {
    plain += node.text;
    assert.equal(type.isInSet(node.marks), undefined);
  });
  assert.equal(plain, "AneuX");
});

test("M3: Alles markieren + Entf markiert je Absatz als gelöscht, ohne Absätze zu verbinden", () => {
  let state = docOf([[text("Erster")], [text("Zweiter")]]);
  state = state.apply(state.tr.setSelection(new AllSelection(state.doc)));
  const result = apply(state, (s) => s.tr.deleteSelection());
  assert.equal(result.tracked, true);
  assert.equal(result.state.doc.childCount, 2, "Absätze bleiben getrennt");
  assert.equal(result.state.doc.textContent, "ErsterZweiter", "nichts geht verloren");
  const kinds = listChanges(result.state.doc, type).map((entry) => [entry.kind, entry.text]);
  assert.deepEqual(kinds, [["deleted", "Erster"], ["deleted", "Zweiter"]]);
  // Annehmen löscht den Text, die (leeren) Absätze bleiben
  const accepted = result.state.apply(resolveChanges(result.state, listChanges(result.state.doc, type), true));
  assert.equal(accepted.doc.textContent, "");
});

test("M3: Tippen über eine absatzübergreifende Auswahl wird Einfügung + Löschungen", () => {
  let state = docOf([[text("Eins zwei")], [text("drei vier")]]);
  state = state.apply(state.tr.setSelection(TextSelection.create(state.doc, 6, 16)));
  const result = apply(state, (s) => s.tr.insertText("NEU"));
  assert.equal(result.state.doc.childCount, 2);
  const entries = listChanges(result.state.doc, type).map((entry) => [entry.kind, entry.text]);
  assert.deepEqual(entries, [["added", "NEU"], ["deleted", "zwei"], ["deleted", "drei"]]);
  assert.equal(result.state.doc.textContent, "Eins NEUzweidrei vier");
});

test("M3: setContent (preventUpdate) wird nicht verfolgt, Benutzerersetzen des ganzen Dokuments schon", () => {
  const state = docOf([[text("alt")]]);
  const replacement = schema.nodes.paragraph.create(null, schema.text("neu"));
  const load = state.tr.replaceWith(0, state.doc.content.size, replacement).setMeta("preventUpdate", true);
  assert.equal(trackTransaction(state, load, options()).transaction, null);
  const user = state.tr.replaceWith(0, state.doc.content.size, replacement);
  const tracked = trackTransaction(state, user, options()).transaction;
  assert.ok(tracked, "Benutzeraktion wird verfolgt");
  assert.equal(state.apply(tracked).doc.textContent, "neualt");
});

test("M3: Eingabe aus einer Komposition (IME/tote Taste) wird danach als Einfügung markiert", () => {
  let state = stateOf([text("abc")]);
  const tr = state.tr.insertText("ê", 2);
  const range = extendRange(null, tr);
  assert.deepEqual(range, { from: 2, to: 3 });
  state = state.apply(tr);
  const mark = markInserted(state, range, options());
  state = state.apply(mark);
  assert.deepEqual(runs(state), [["a", "", ""], ["ê", "added", "AB"], ["bc", "", ""]]);
  assert.equal(markInserted(state, range, options()), null, "nichts doppelt markieren");
});

test("N1: Weiterlöschen setzt dieselbe Löschung fort (ein Eintrag trotz Zeitstempel)", () => {
  let state = stateOf([text("abcd")]);
  state = state.apply(state.tr.setSelection(TextSelection.create(state.doc, 5)));
  const step = (s, from, to, date) => {
    const tr = s.tr.delete(from, to);
    const { transaction } = trackTransaction(s, tr, { author: "AB", date, newGroup: () => "g" });
    return s.apply(transaction);
  };
  state = step(state, 4, 5, "2026-01-01T00:00:01Z");
  state = step(state, 3, 4, "2026-01-01T00:00:02Z");
  state = step(state, 2, 3, "2026-01-01T00:00:03Z");
  const entries = listChanges(state.doc, type);
  assert.equal(entries.length, 1, JSON.stringify(entries));
  assert.equal(entries[0].text, "bcd");
});

test("N3: Meta-Angaben (Verlauf, Add-ons) und Scrollen bleiben beim Umschreiben erhalten", () => {
  const state = stateOf([text("ab")]);
  const tr = state.tr.insertText("x", 2).setMeta("closeHistory$", true).setMeta("visutexAddon", "demo").scrollIntoView();
  const { transaction } = trackTransaction(state, tr, options());
  assert.equal(transaction.getMeta("closeHistory$"), true);
  assert.equal(transaction.getMeta("visutexAddon"), "demo");
  assert.equal(transaction.scrolledIntoView, true);
  assert.equal(transaction.getMeta("trackChanges"), "tracked");
});

test("N4: „Diese Änderung“ an einer Grenze erfasst genau eine Änderung", () => {
  const state = stateOf([text("neu", [tc("added")]), text("weg", [tc("deleted", "CD")]), text(" Rest")]);
  const entries = listChanges(state.doc, type);
  assert.equal(entries.length, 2);
  const atBoundary = changesAt(entries, 4, 4);
  assert.equal(atBoundary.length, 1);
  assert.equal(atBoundary[0].kind, "added", "die links angrenzende (eben getippte)");
  assert.equal(changesAt(entries, 5, 5)[0].kind, "deleted", "in der Löschung");
  assert.equal(changesAt(entries, 2, 6).length, 2, "Auswahl über beide");
});

test("Ohne Kürzel oder bei Annehmen/Ablehnen bleibt die Transaktion unverändert", () => {
  const state = stateOf([text("ab")]);
  assert.equal(trackTransaction(state, state.tr.insertText("x", 1), { author: "" }).transaction, null);
  const tr = state.tr.insertText("x", 1).setMeta("trackChanges", "resolve");
  assert.equal(trackTransaction(state, tr, options()).transaction, null);
});
