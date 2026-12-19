// Textfarbe zur Akzentfarbe: erreicht auf hellem und dunklem Grund das Kontrastverhältnis 4,5 : 1
import { test } from "node:test";
import assert from "node:assert/strict";
import { accentTextColor, contrastRatio, parseHex } from "../src/accentText.ts";

const parse = (color) => color.match(/\d+/g).map(Number);

test("Standard-Akzent wird auf dunkler Oberfläche aufgehellt", () => {
  const accent = parseHex("#2563eb");
  const dark = parseHex("#2b2d31");
  assert.ok(contrastRatio(accent, dark) < 4.5, "Ausgangsfarbe ist zu dunkel");
  assert.ok(contrastRatio(parse(accentTextColor(accent, dark)), dark) >= 4.5);
});

test("Akzentfarbe auf heller Oberfläche bleibt lesbar", () => {
  const white = parseHex("#ffffff");
  for (const hex of ["#2563eb", "#f59e0b", "#10b981", "#d1d5db", "#000000"]) {
    assert.ok(contrastRatio(parse(accentTextColor(parseHex(hex), white)), white) >= 4.5, hex);
  }
});

test("ausreichend dunkle Akzentfarbe bleibt unverändert", () => {
  const white = parseHex("#ffffff");
  assert.equal(accentTextColor(parseHex("#1d4ed8"), white), "rgb(29, 78, 216)");
});

test("ungültiges Hex wird abgelehnt", () => {
  assert.equal(parseHex("blau"), null);
});
