// Code-Ansicht: eigene Texte, die verspätet zurückkommen, dürfen neuere Eingaben nicht überschreiben (P-022).
import { test } from "node:test";
import assert from "node:assert/strict";
import { ValueEcho } from "../src/monaco/valueEcho.ts";

/** Editor und App: die App liefert gemeldete Texte erst bei `render()` zurück. */
function setup(start) {
  const echo = new ValueEcho();
  const state = { editor: start, app: start, writes: 0 };
  return {
    state,
    type(text) {
      state.editor += text;
      echo.report(state.editor);
      state.app = state.editor;
    },
    /** Rendern mit dem Stand der App von `value` (Vorgabe: neuester) */
    render(value = state.app) {
      if (!echo.isForeign(value, state.editor)) return;
      state.editor = value;
      state.writes += 1;
    },
  };
}

test("Verspätete eigene Texte werden nicht zurückgeschrieben", () => {
  const view = setup("");
  view.type("\\");
  view.type("s");
  view.type("e");
  view.render("\\"); // veraltet: inzwischen steht „\se“ im Editor
  assert.equal(view.state.editor, "\\se");
  view.type("c");
  view.render("\\se");
  view.render();
  assert.equal(view.state.editor, "\\sec");
  assert.equal(view.state.writes, 0);
});

test("Zusammengefasste Änderungen: übersprungene Zwischenstände stören nicht", () => {
  const view = setup("");
  for (const letter of "abc") view.type(letter);
  view.render("abc");
  // „a“ gilt danach wieder als Text von außen (z. B. wiederhergestellte Version)
  view.render("a");
  assert.equal(view.state.editor, "a");
  assert.equal(view.state.writes, 1);
});

test("Text von außen ersetzt den Inhalt, auch während noch Meldungen offen sind", () => {
  const view = setup("alt");
  view.type("!");
  view.render("andere Datei");
  assert.equal(view.state.editor, "andere Datei");
  view.type(".");
  view.render();
  assert.equal(view.state.editor, "andere Datei.");
  assert.equal(view.state.writes, 1);
});

test("Gleicher Text wird nicht erneut geschrieben", () => {
  const view = setup("gleich");
  view.render("gleich");
  assert.equal(view.state.writes, 0);
});
