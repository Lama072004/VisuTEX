// Sperre „höchstens ein Lauf zugleich“ (Kompilieren, Review 2 M4)
import { test } from "node:test";
import assert from "node:assert/strict";
import { createSingleFlight } from "../src/workspace/singleFlight.ts";

test("zwei Aufrufe im selben Takt starten nur einen Lauf und teilen das Ergebnis", async () => {
  const flight = createSingleFlight();
  let starts = 0;
  let release;
  const run = () => {
    starts += 1;
    return new Promise((resolve) => {
      release = () => resolve(starts);
    });
  };
  const first = flight.call(run);
  const second = flight.call(run);
  assert.equal(flight.isBusy(), true);
  assert.equal(starts, 1);
  release();
  assert.deepEqual(await Promise.all([first, second]), [1, 1]);
  assert.equal(flight.isBusy(), false);
  // danach ist der nächste Lauf wieder möglich
  const third = flight.call(run);
  release();
  assert.equal(await third, 2);
});

test("ein fehlgeschlagener Lauf gibt die Sperre frei", async () => {
  const flight = createSingleFlight();
  await assert.rejects(flight.call(() => Promise.reject(new Error("x"))));
  assert.equal(flight.isBusy(), false);
  assert.equal(await flight.call(() => Promise.resolve(5)), 5);
});
