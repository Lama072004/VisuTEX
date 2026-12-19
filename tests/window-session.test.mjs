// Fenster-Sitzungen (F41): Wiederherstellung je Fenster, Übernahme verwaister Sicherungen.
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  HEARTBEAT_MAX_AGE_MS,
  RECOVERY_PREFIX,
  SLIDES_RECOVERY_PREFIX,
  adoptRecovery,
  heartbeatFresh,
  isMainWindow,
  listRecoveries,
  pruneHeartbeats,
  recoveryKey,
  removeOwnRecovery,
  samePath,
  sessionId,
  sessionOfKey,
  waitingRecoveries,
  writeHeartbeat,
} from "../src/windowSession.ts";

/** localStorage-Attrappe (Reihenfolge der Schlüssel wie eingefügt). */
function memoryStorage(initial = {}) {
  const map = new Map(Object.entries(initial));
  return {
    get length() {
      return map.size;
    },
    key: (index) => [...map.keys()][index] ?? null,
    getItem: (key) => (map.has(key) ? map.get(key) : null),
    setItem: (key, value) => void map.set(key, String(value)),
    removeItem: (key) => void map.delete(key),
    dump: () => Object.fromEntries(map),
  };
}

const saved = (savedAt) => JSON.stringify({ name: "x", savedAt, project: {} });

test("Sitzung bleibt beim Neuladen erhalten, neue Fenster bekommen eine neue", () => {
  const session = memoryStorage();
  let counter = 0;
  const create = () => `Sitzung-${++counter}`;
  const first = sessionId(session, create);
  assert.equal(first, "sitzung1");
  assert.equal(sessionId(session, create), first, "Neuladen");
  assert.notEqual(sessionId(memoryStorage(), create), first, "anderes Fenster");
  // ungültiger gespeicherter Wert wird ersetzt
  const broken = memoryStorage({ "visutex-window-session": "a:b" });
  assert.match(sessionId(broken), /^[a-z0-9]{4,32}$/);
  // ohne sessionStorage trotzdem eine Kennung
  assert.match(sessionId(null), /^[a-z0-9]{4,32}$/);
});

test("Schlüssel je Sitzung", () => {
  assert.equal(recoveryKey("abc"), "visutex-recovery:abc");
  assert.equal(recoveryKey("abc", SLIDES_RECOVERY_PREFIX), "visutex-slides-recovery:abc");
  assert.equal(sessionOfKey("visutex-recovery:abc"), "abc");
  assert.equal(sessionOfKey("visutex-recovery"), null);
  // Folien-Schlüssel gehören nicht zur Dokument-Wiederherstellung
  assert.equal(sessionOfKey("visutex-slides-recovery:abc"), null);
  assert.ok(isMainWindow("main"));
  assert.ok(!isMainWindow("dok-1"));
});

test("verwaiste Sicherungen: lebende und eigene Sitzungen bleiben unberührt", () => {
  const storage = memoryStorage({
    "visutex-prefs": "{}",
    [RECOVERY_PREFIX]: saved(5), // alter Schlüssel (vor F41)
    "visutex-recovery:tot1": saved(10),
    "visutex-recovery:lebt": saved(30),
    "visutex-recovery:ich": saved(40),
    "visutex-recovery:tot2": "kaputt",
    "visutex-recovery:tot3": saved(20),
    "visutex-slides-recovery:tot1": saved(1),
  });
  const orphans = listRecoveries(storage, ["lebt"], "ich");
  assert.deepEqual(orphans, ["visutex-recovery:tot3", "visutex-recovery:tot1", RECOVERY_PREFIX, "visutex-recovery:tot2"]);
  assert.deepEqual(listRecoveries(storage, [], "ich", SLIDES_RECOVERY_PREFIX), ["visutex-slides-recovery:tot1"]);
});

test("Übernahme benennt um, alter Schlüssel wird einmalig übernommen", () => {
  const storage = memoryStorage({ [RECOVERY_PREFIX]: saved(5), "visutex-recovery:lebt": saved(9) });
  const own = recoveryKey("ich");
  assert.equal(adoptRecovery(storage, RECOVERY_PREFIX, own), saved(5));
  assert.equal(storage.getItem(RECOVERY_PREFIX), null);
  assert.equal(storage.getItem(own), saved(5));
  assert.deepEqual(listRecoveries(storage, ["lebt"], "ich"), [], "nichts mehr verwaist");
  assert.equal(adoptRecovery(storage, "visutex-recovery:fehlt", own), null);
  assert.equal(storage.getItem(own), saved(5), "fehlende Quelle überschreibt nichts");
});

test("Speicher voll: alte Sicherung bleibt stehen", () => {
  const storage = memoryStorage({ "visutex-recovery:tot": saved(1) });
  storage.setItem = () => {
    throw new Error("QuotaExceededError");
  };
  assert.equal(adoptRecovery(storage, "visutex-recovery:tot", recoveryKey("ich")), saved(1));
  assert.equal(storage.getItem("visutex-recovery:tot"), saved(1));
});

test("Schließen löscht nur die eigene Sicherung", () => {
  const storage = memoryStorage({ "visutex-recovery:a": saved(1), "visutex-recovery:b": saved(2), [RECOVERY_PREFIX]: saved(0) });
  removeOwnRecovery(storage, "a");
  assert.deepEqual(Object.keys(storage.dump()).sort(), [RECOVERY_PREFIX, "visutex-recovery:b"]);
});

test("Lebenszeichen: Sicherungen anderer Prozesse gelten erst nach Ablauf als verwaist", () => {
  const now = 1_000_000_000;
  const storage = memoryStorage({
    "visutex-recovery:fremd": saved(1),
    "visutex-recovery:alt": saved(2),
    "visutex-slides-recovery:fremd": saved(3),
  });
  writeHeartbeat(storage, "fremd", now - 5_000);
  writeHeartbeat(storage, "alt", now - HEARTBEAT_MAX_AGE_MS - 1);
  assert.ok(heartbeatFresh(storage, "fremd", now));
  assert.ok(!heartbeatFresh(storage, "alt", now));
  assert.ok(!heartbeatFresh(storage, "nie", now));
  assert.deepEqual(listRecoveries(storage, [], "ich", RECOVERY_PREFIX, now), ["visutex-recovery:alt"]);
  assert.deepEqual(waitingRecoveries(storage, [], "ich", RECOVERY_PREFIX, now), ["visutex-recovery:fremd"]);
  assert.deepEqual(listRecoveries(storage, [], "ich", "visutex-slides-recovery", now), []);
  // nach Ablauf verwaist
  assert.deepEqual(listRecoveries(storage, [], "ich", RECOVERY_PREFIX, now + HEARTBEAT_MAX_AGE_MS), ["visutex-recovery:alt", "visutex-recovery:fremd"]);
  // Lebenszeichen aus der Zukunft (Uhr verstellt) zählen nicht dauerhaft
  writeHeartbeat(storage, "zukunft", now + 10 * HEARTBEAT_MAX_AGE_MS);
  assert.ok(!heartbeatFresh(storage, "zukunft", now));
  // Aufräumen: nur sehr alte Lebenszeichen
  pruneHeartbeats(storage, now + 2 * 86_400_000);
  assert.equal(storage.getItem("visutex-alive:fremd"), null);
});

test("Pfadvergleich wie in Rust", () => {
  assert.ok(samePath("C:\\Daten\\Bericht.visutex", "c:/daten/BERICHT.visutex", true));
  assert.ok(!samePath("C:\\Daten\\Bericht.visutex", "c:/daten/BERICHT.visutex", false));
  assert.ok(samePath("/home/a/b.tex", "/home/a/b.tex/", false));
  assert.ok(!samePath("/home/a/B.tex", "/home/a/b.tex", false));
  assert.ok(!samePath("", "", true));
  assert.ok(!samePath(null, "/a", false));
});
