// Menüband: Platzverteilung der Gruppen und Kurzbeschreibungen aller Schaltflächen.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { COMMAND_HINTS } from "../src/components/commandHints.ts";
import { fitGroups } from "../src/components/ribbonFit.ts";
import { SHORTCUT_COMMANDS } from "../src/shortcuts/shortcuts.ts";

const src = fileURLToPath(new URL("../src", import.meta.url));
const sources = readdirSync(src, { recursive: true })
  .map(String)
  .filter((name) => name.endsWith(".tsx"))
  .map((name) => ({ name, text: readFileSync(join(src, name), "utf8") }));

const group = (full, collapsed = 80, first = false) => ({ full, collapsed, first });

test("Genug Platz: alle Gruppen vollständig", () => {
  assert.deepEqual(fitGroups([group(200), group(300)], 504), { visible: 2, collapsed: [false, false] });
  assert.deepEqual(fitGroups([], 100), { visible: 0, collapsed: [] });
});

test("Wenig Platz: Gruppen klappen von rechts ein, nur so viele wie nötig", () => {
  assert.deepEqual(fitGroups([group(200), group(300)], 503), { visible: 2, collapsed: [false, true] });
  assert.deepEqual(fitGroups([group(200), group(300)], 290), { visible: 2, collapsed: [false, true] });
  assert.deepEqual(fitGroups([group(200), group(300)], 200), { visible: 2, collapsed: [true, true] });
});

test("Schmale Gruppen bleiben offen, bevorzugte klappen zuerst ein", () => {
  // 100 → 80 spart zu wenig: die nächste Gruppe links davon ist dran
  assert.deepEqual(fitGroups([group(200), group(300), group(100)], 500), { visible: 3, collapsed: [false, true, false] });
  assert.deepEqual(fitGroups([group(180, 80, true), group(300), group(300)], 700), { visible: 3, collapsed: [true, false, false] });
});

test("Reicht auch das nicht, wandert der Rest unter „Weitere“, mindestens eine Gruppe bleibt", () => {
  const sizes = [group(200), group(200), group(200), group(200)];
  const fit = fitGroups(sizes, 300);
  assert.deepEqual(fit, { visible: 2, collapsed: [true, true, true, true] });
  assert.equal(fitGroups(sizes, 50).visible, 1);
});

test("Jede benutzte Kennung hat eine Kurzbeschreibung", () => {
  const used = new Set();
  for (const { text } of sources) {
    for (const match of text.matchAll(/(?:\btip=|\bdata-tip=|\btip: )"([^"]+)"/g)) used.add(match[1]);
  }
  // Add-ons bringen ihren Text selbst mit (data-tip-text)
  const missing = [...used].filter((id) => !(id in COMMAND_HINTS) && !id.startsWith("addon.") && id !== "<Kennung>");
  assert.deepEqual(missing, []);
  assert.ok(used.size > 150, `nur ${used.size} Kennungen gefunden`);
});

test("Jeder Befehl mit Tastenkürzel hat eine Kurzbeschreibung (Schnellzugriff)", () => {
  assert.deepEqual(SHORTCUT_COMMANDS.map((command) => command.id).filter((id) => !(id in COMMAND_HINTS)), []);
});

test("Kurzbeschreibungen sind kurz und ohne Schlusspunkt", () => {
  for (const [id, hint] of Object.entries(COMMAND_HINTS)) {
    assert.ok(hint.length >= 10 && hint.length <= 110, `${id}: ${hint.length} Zeichen`);
    assert.ok(!hint.endsWith("."), `${id}: ohne Punkt am Ende`);
    assert.match(hint, /^[A-ZÄÖÜ]/, id);
  }
});

test("Schaltflächen der Leisten geben eine Kurzbeschreibung an", () => {
  const without = [];
  for (const { name, text } of sources) {
    if (!/components[\\/]Ribbon\.tsx$|MathRibbon\.tsx$|SlideEditor\.tsx$/.test(name)) continue;
    for (const match of text.matchAll(/<(?:Button|Dropdown)\b/g)) {
      // bis zum Symbol bzw. Ende des öffnenden Tags: dort stehen `label` und `tip`
      const head = text.slice(match.index, match.index + 420);
      if (!/\b(?:data-)?tip=/.test(head)) without.push(`${name}: ${head.slice(0, 70).replace(/\s+/g, " ")}`);
    }
  }
  assert.deepEqual(without, []);
});
