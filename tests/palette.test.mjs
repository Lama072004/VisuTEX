import test from "node:test";
import assert from "node:assert/strict";
import { SHORTCUT_COMMANDS, resolveBindings } from "../src/shortcuts/shortcuts.ts";
import { PALETTE_COMMAND_ID, filterPalette, pushRecent } from "../src/shortcuts/palette.ts";

const label = (command) => command.label;
const category = (command) => command.category;

test("Palette: Befehl und Standardkürzel vorhanden, ohne Konflikt", () => {
  const command = SHORTCUT_COMMANDS.find((entry) => entry.id === PALETTE_COMMAND_ID);
  assert.ok(command);
  assert.deepEqual(command.defaults, ["Ctrl+Shift+P"]);
  const owners = SHORTCUT_COMMANDS.filter((entry) => entry.defaults.includes("Ctrl+Shift+P"));
  assert.equal(owners.length, 1);
  assert.equal(resolveBindings({}).get("Ctrl+Shift+P"), PALETTE_COMMAND_ID);
});

test("Palette: Suche nach Wörtern, Akzente egal, Palette selbst ausgeblendet", () => {
  const hits = filterPalette(SHORTCUT_COMMANDS, "ueberschrift", [], label, category);
  assert.equal(hits.length, 0);
  const found = filterPalette(SHORTCUT_COMMANDS, "überschrift 2", [], label, category);
  assert.equal(found[0].id, "paragraph.heading2");
  assert.ok(!filterPalette(SHORTCUT_COMMANDS, "", [], label, category).some((entry) => entry.id === PALETTE_COMMAND_ID));
});

test("Palette: zuletzt benutzte zuerst, Wortanfang vor Teiltreffer", () => {
  const all = filterPalette(SHORTCUT_COMMANDS, "", ["format.italic", "file.save"], label, category);
  assert.deepEqual(all.slice(0, 2).map((entry) => entry.id), ["format.italic", "file.save"]);
  const found = filterPalette(SHORTCUT_COMMANDS, "speichern", [], label, category);
  assert.equal(found[0].id, "file.save");
  assert.deepEqual(pushRecent(["a", "b", "c"], "b"), ["b", "a", "c"]);
  assert.equal(pushRecent(Array.from({ length: 20 }, (_, i) => String(i)), "x").length, 8);
});
