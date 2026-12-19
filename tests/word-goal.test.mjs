import { test } from "node:test";
import assert from "node:assert/strict";
import { dayOf, progress } from "../src/workspace/wordGoal.ts";

test("Tageszuwachs beginnt jeden Tag neu, das Ziel bleibt", () => {
  const first = progress(null, 100, "2026-12-14");
  assert.deepEqual(first, { state: { goal: 0, day: "2026-12-14", start: 100 }, today: 0 });
  const later = progress({ ...first.state, goal: 500 }, 160, "2026-12-14");
  assert.equal(later.today, 60);
  assert.deepEqual(progress(later.state, 160, "2026-12-15"), { state: { goal: 500, day: "2026-12-15", start: 160 }, today: 0 });
  assert.equal(progress({ goal: "kaputt", day: "2026-12-14", start: NaN }, 10, "2026-12-14").state.start, 10);
  assert.equal(dayOf(new Date(2026, 0, 5)), "2026-01-05");
});
