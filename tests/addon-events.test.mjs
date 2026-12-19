// Ereignisse für Code-Add-ons aus dem Fenster (Plan R1, A.4.6; AD-9): Entprellung, letzter Stand,
// kein Senden ohne Senke, kein Inhalt in den Ereignissen.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createAddonEvents, DOCUMENT_CHANGED_MS, SELECTION_CHANGED_MS } from "../src/addons/addonEvents.ts";

/** Uhr zum Vorspulen statt echter Zeitgeber */
function fakeTimers() {
  let now = 0;
  let next = 1;
  const pending = new Map();
  return {
    timers: {
      set: (callback, ms) => {
        const id = next++;
        pending.set(id, { at: now + ms, callback });
        return id;
      },
      clear: (id) => pending.delete(id),
    },
    advance(ms) {
      now += ms;
      for (const [id, entry] of [...pending.entries()].sort((a, b) => a[1].at - b[1].at)) {
        if (entry.at <= now && pending.has(id)) {
          pending.delete(id);
          entry.callback();
        }
      }
    },
    size: () => pending.size,
  };
}

function setup() {
  const clock = fakeTimers();
  const events = createAddonEvents(clock.timers);
  const sent = [];
  let revision = 1;
  events.connect((event, params) => sent.push([event, params]), () => revision);
  return { clock, events, sent, setRevision: (value) => (revision = value) };
}

test("documentChanged wird 500 ms entprellt und trägt die letzte Revision", () => {
  const { clock, events, sent, setRevision } = setup();
  for (let index = 0; index < 5; index += 1) {
    events.documentChanged("visual");
    clock.advance(100);
  }
  assert.equal(sent.length, 0, "während des Tippens nichts");
  setRevision(7);
  events.documentChanged("code");
  clock.advance(DOCUMENT_CHANGED_MS - 1);
  assert.equal(sent.length, 0);
  clock.advance(1);
  assert.deepEqual(sent, [["documentChanged", { revision: 7, mode: "code" }]]);
});

test("selectionChanged 250 ms, unabhängig von documentChanged", () => {
  const { clock, events, sent } = setup();
  events.documentChanged("visual");
  events.selectionChanged(false);
  events.selectionChanged(true);
  clock.advance(SELECTION_CHANGED_MS);
  assert.deepEqual(sent, [["selectionChanged", { revision: 1, empty: true }]]);
  clock.advance(DOCUMENT_CHANGED_MS);
  assert.equal(sent.length, 2);
  assert.equal(sent[1][0], "documentChanged");
});

test("sofortige Ereignisse und documentOpened nach einem Takt", () => {
  const { clock, events, sent, setRevision } = setup();
  events.modeChanged("code");
  events.compileStarted();
  events.compileFinished(true, 2.4, 1234.6);
  events.documentSaved("C:/a.tex", "tex");
  events.windowFocused();
  events.documentOpened("C:/b.visutex");
  setRevision(9);
  assert.equal(sent.length, 5);
  clock.advance(0);
  assert.deepEqual(sent, [
    ["modeChanged", { mode: "code" }],
    ["compileStarted", {}],
    ["compileFinished", { ok: true, messageCount: 2, durationMs: 1235 }],
    ["documentSaved", { path: "C:/a.tex", kind: "tex" }],
    ["windowFocused", {}],
    ["documentOpened", { path: "C:/b.visutex", revision: 9 }],
  ]);
});

test("ohne Senke wird nichts gesendet; Abmelden verwirft laufende Entprellung", () => {
  const clock = fakeTimers();
  const events = createAddonEvents(clock.timers);
  events.documentChanged("visual");
  assert.equal(clock.size(), 0);
  const sent = [];
  events.connect((event) => sent.push(event));
  events.documentChanged("visual");
  events.connect(null);
  clock.advance(DOCUMENT_CHANGED_MS);
  assert.deepEqual(sent, []);
  // Fehler der Senke stört nicht
  events.connect(() => {
    throw new Error("weg");
  });
  assert.doesNotThrow(() => events.modeChanged("visual"));
});
