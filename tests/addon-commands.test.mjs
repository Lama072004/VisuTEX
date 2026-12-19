// Befehle der Code-Add-ons (Plan R1 A.4.5, AD-8): Zusammenführen, Kennungen, Ansicht, Kürzel (feste
// gewinnen), Ablauf mit Fortschritt nach 500 ms, Abbrechen und „antwortet nicht“.
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  PROGRESS_DELAY_MS,
  UNRESPONSIVE_DELAY_MS,
  UNRESPONSIVE_RETRY_MS,
  addonErrorText,
  collectCommands,
  commandKey,
  createRunController,
  groupCommands,
  inPlace,
  parseCommandKey,
  shortcutCommands,
  unavailableReason,
} from "../src/addons/addonCommands.ts";
import { assignShortcut, bindingsFor, conflictFor, resolveBindings } from "../src/shortcuts/shortcuts.ts";

const spec = (id, extra = {}) => ({ id, title: `Titel ${id}`, group: "Gruppe", icon: "", places: ["ribbon", "palette"], mode: "any", ...extra });
const addon = (id, commands, extra = {}) => ({
  manifest: { id, name: `Add-on ${id}`, commands },
  enabled: true,
  codeEnabled: true,
  hasCode: true,
  icons: {},
  ...extra,
});

test("Kennungen addon:<id>:<befehl>", () => {
  assert.equal(commandKey("zaehler", "zaehlen"), "addon:zaehler:zaehlen");
  assert.deepEqual(parseCommandKey("addon:mein-addon.v2:wort_zaehlen"), { addonId: "mein-addon.v2", command: "wort_zaehlen" });
  assert.equal(parseCommandKey("file.save"), null);
  assert.equal(parseCommandKey("addon:a:b:c"), null);
});

test("Befehle nur aktiver Code-Add-ons; dynamische ersetzen gleiche statische", () => {
  const list = collectCommands(
    [
      addon("a", [spec("eins"), spec("zwei")]),
      addon("aus", [spec("x")], { enabled: false }),
      addon("ohnecode", [spec("y")], { codeEnabled: false }),
      addon("deklarativ", [spec("z")], { hasCode: false }),
    ],
    { a: [spec("zwei", { title: "Neu" }), spec("drei")], aus: [spec("q")] },
  );
  assert.deepEqual(list.map((command) => command.key), ["addon:a:eins", "addon:a:zwei", "addon:a:drei"]);
  assert.equal(list[1].title, "Neu");
  assert.equal(list[1].dynamic, true);
  assert.equal(list[0].dynamic, false);
  assert.equal(list[0].addonName, "Add-on a");
});

test("Höchstens 100 Befehle je Add-on, Vorgaben für Lücken", () => {
  const many = Array.from({ length: 130 }, (_, index) => spec(`c${index}`));
  assert.equal(collectCommands([addon("viel", many)], {}).length, 100);
  const [bare] = collectCommands([addon("kahl", [{ id: "x", title: "", group: "", icon: "", places: [], mode: "" }])], {});
  assert.equal(bare.title, "x");
  assert.equal(bare.group, "Add-on kahl");
  assert.deepEqual(bare.places, ["ribbon", "palette"]);
  assert.equal(bare.mode, "any");
});

test("Orte und Gruppen", () => {
  const list = collectCommands([addon("a", [spec("r", { places: ["ribbon"], group: "A" }), spec("p", { places: ["palette"], group: "B" }), spec("b", { group: "A" })])], {});
  assert.deepEqual(list.filter((command) => inPlace(command, "ribbon")).map((command) => command.id), ["r", "b"]);
  assert.deepEqual(list.filter((command) => inPlace(command, "palette")).map((command) => command.id), ["p", "b"]);
  assert.deepEqual(groupCommands(list).map((entry) => [entry.group, entry.commands.length]), [["A", 2], ["B", 1]]);
});

test("Ansicht: passt der Modus nicht, ist der Befehl nicht verfügbar", () => {
  assert.equal(unavailableReason({ mode: "any" }, "code"), null);
  assert.equal(unavailableReason({ mode: "visual" }, "visual"), null);
  assert.equal(unavailableReason({ mode: "visual" }, "code"), "visual");
  assert.equal(unavailableReason({ mode: "code" }, "visual"), "code");
});

test("Palette/Kürzel: Beschriftung „Add-on: Titel“, eigene Kategorie, feste Kürzel gewinnen", () => {
  const list = collectCommands(
    [
      addon("a", [
        spec("ok", { shortcut: "Ctrl+Alt+K" }),
        spec("belegt", { shortcut: "Ctrl+S" }), // fest: Speichern
        spec("zweiter", { shortcut: "Ctrl+Alt+K" }), // schon an „ok“ vergeben
        spec("ungueltig", { shortcut: "K" }), // ohne Strg/Alt
      ]),
    ],
    {},
  );
  const commands = shortcutCommands(list);
  assert.equal(commands[0].label, "Add-on a: Titel ok");
  assert.equal(commands[0].category, "Add-ons");
  assert.deepEqual(commands.map((command) => command.defaults), [["Ctrl+Alt+K"], [], [], []]);
  const bindings = resolveBindings({}, commands);
  assert.equal(bindings.get("Ctrl+S"), "file.save", "festes Kürzel gewinnt");
  assert.equal(bindings.get("Ctrl+Alt+K"), "addon:a:ok");
});

test("Kürzel-Verwaltung: Add-on-Befehle belegbar, Konflikte erkannt, feste zuerst", () => {
  const commands = shortcutCommands(collectCommands([addon("a", [spec("x"), spec("y")])], {}));
  let overrides = assignShortcut({}, "addon:a:x", ["Ctrl+Alt+9"], commands);
  assert.deepEqual(bindingsFor("addon:a:x", overrides, commands), ["Ctrl+Alt+9"]);
  assert.equal(conflictFor("Ctrl+Alt+9", overrides, "addon:a:y", commands)?.id, "addon:a:x");
  // Umbelegen nimmt dem anderen Befehl die Kombination
  overrides = assignShortcut(overrides, "addon:a:y", ["Ctrl+Alt+9"], commands);
  assert.deepEqual(bindingsFor("addon:a:x", overrides, commands), []);
  // ohne die Add-on-Befehle sind die Kennungen unbekannt und stören nichts
  assert.equal(resolveBindings(overrides).get("Ctrl+Alt+9"), undefined);
  // feste Befehle bleiben unverändert erreichbar
  assert.equal(resolveBindings(overrides, commands).get("Ctrl+S"), "file.save");
});

test("Fehlermeldung „Add-on: …“", () => {
  assert.equal(addonErrorText("Wortzähler", "Datei fehlt"), "Wortzähler: Datei fehlt");
  assert.equal(addonErrorText("Wortzähler", "Wortzähler: schon so"), "Wortzähler: schon so");
  assert.equal(addonErrorText("W", "  "), "W: Der Befehl ist fehlgeschlagen.");
});

// ---------------------------------------------------------------- Ablaufsteuerung

/** Zeitgeber, der nur auf Aufruf von `advance` läuft */
function clock() {
  let now = 0;
  let next = 1;
  const timers = new Map();
  return {
    setTimer: (callback, ms) => {
      timers.set(next, { at: now + ms, callback });
      return next++;
    },
    clearTimer: (id) => timers.delete(id),
    advance(ms) {
      const target = now + ms;
      for (;;) {
        const due = [...timers.entries()].filter(([, timer]) => timer.at <= target).sort((a, b) => a[1].at - b[1].at)[0];
        if (!due) break;
        timers.delete(due[0]);
        now = due[1].at;
        due[1].callback();
      }
      now = target;
    },
    pending: () => timers.size,
  };
}

function harness(options = {}) {
  const time = clock();
  const log = { changes: [], errors: [], cancelled: [], stopped: [] };
  let finish = null;
  const controller = createRunController({
    run: (addonId, command, runId) => {
      log.started = { addonId, command, runId };
      return new Promise((resolve, reject) => {
        finish = { resolve, reject };
      });
    },
    cancel: async (runId) => {
      log.cancelled.push(runId);
      if (options.cancelFails) throw new Error("egal");
    },
    stop: async (addonId) => {
      log.stopped.push(addonId);
    },
    onChange: (runs) => log.changes.push(runs.map((run) => run.phase)),
    onError: (message) => log.errors.push(message),
    setTimer: time.setTimer,
    clearTimer: time.clearTimer,
  });
  const command = { addonId: "a", addonName: "Wortzähler", id: "zaehlen", title: "Wörter zählen" };
  return { time, log, controller, command, settle: () => finish };
}

const tick = () => new Promise((resolve) => setImmediate(resolve));

test("Schneller Befehl: keine Fortschrittszeile", async () => {
  const { time, log, controller, command, settle } = harness();
  const done = controller.start(command);
  assert.deepEqual(log.started, { addonId: "a", command: "zaehlen", runId: log.started.runId });
  time.advance(PROGRESS_DELAY_MS - 1);
  settle().resolve({});
  await done;
  assert.deepEqual(log.changes, [], "nie sichtbar");
  assert.equal(time.pending(), 0, "Zeitgeber aufgeräumt");
  assert.deepEqual(log.errors, []);
});

test("Ab 500 ms „läuft …“ mit Abbrechen; Ende entfernt die Zeile", async () => {
  const { time, log, controller, command, settle } = harness();
  const done = controller.start(command);
  time.advance(PROGRESS_DELAY_MS);
  assert.deepEqual(log.changes.at(-1), ["running"]);
  assert.equal(controller.runs()[0].title, "Wörter zählen");
  settle().resolve({});
  await done;
  assert.deepEqual(log.changes.at(-1), []);
});

test("Fehler als „Add-on: …“", async () => {
  const { log, controller, command, settle } = harness();
  const done = controller.start(command);
  settle().reject(new Error("Die Datei fehlt."));
  await done;
  assert.deepEqual(log.errors, ["Wortzähler: Die Datei fehlt."]);
});

test("Abbrechen: $/cancelRequest, nach 5 s „antwortet nicht“, Warten fragt später erneut", async () => {
  const { time, log, controller, command, settle } = harness();
  const done = controller.start(command);
  time.advance(PROGRESS_DELAY_MS);
  const runId = controller.runs()[0].runId;
  controller.cancel(runId);
  await tick();
  assert.deepEqual(log.cancelled, [runId]);
  assert.equal(controller.runs()[0].phase, "cancelling");
  time.advance(UNRESPONSIVE_DELAY_MS - 1);
  assert.equal(controller.runs()[0].phase, "cancelling");
  time.advance(1);
  assert.equal(controller.runs()[0].phase, "unresponsive");
  controller.wait(runId);
  assert.equal(controller.runs()[0].phase, "cancelling");
  time.advance(UNRESPONSIVE_RETRY_MS);
  assert.equal(controller.runs()[0].phase, "unresponsive");
  // Antwort des Add-ons (Abbruchfehler) ist nach „Abbrechen“ keine Fehlermeldung
  settle().reject(new Error("Die Anfrage wurde abgebrochen."));
  await done;
  assert.deepEqual(log.errors, []);
  assert.deepEqual(controller.runs(), []);
});

test("Antwortet das Add-on rechtzeitig auf den Abbruch, erscheint nichts weiter", async () => {
  const { time, log, controller, command, settle } = harness({ cancelFails: true });
  const done = controller.start(command);
  time.advance(PROGRESS_DELAY_MS);
  controller.cancel(controller.runs()[0].runId);
  time.advance(1000);
  settle().resolve({});
  await done;
  time.advance(10000);
  assert.deepEqual(controller.runs(), []);
  assert.equal(time.pending(), 0);
  assert.deepEqual(log.errors, []);
});

test("„Add-on beenden“ beendet das Add-on, die Zeile verschwindet", async () => {
  const { time, log, controller, command, settle } = harness();
  const done = controller.start(command);
  time.advance(PROGRESS_DELAY_MS);
  const runId = controller.runs()[0].runId;
  controller.cancel(runId);
  time.advance(UNRESPONSIVE_DELAY_MS);
  assert.equal(controller.runs()[0].phase, "unresponsive");
  controller.stopAddon(runId);
  await tick();
  assert.deepEqual(log.stopped, ["a"]);
  assert.deepEqual(controller.runs(), []);
  settle().reject(new Error("Das Add-on wurde beendet, bevor es „command.execute“ beantwortet hat."));
  await done;
  assert.deepEqual(log.errors, [], "Beenden durch den Nutzer ist keine Störung");
});
