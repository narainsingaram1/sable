import { test } from "node:test";
import assert from "node:assert/strict";
import { generate } from "../lib/seed.ts";
import { ORACLES, TASKS } from "../lib/tasks.ts";

test("seed is deterministic", () => {
  assert.deepEqual(generate(1, "a").orders, generate(1, "b").orders);
  assert.notDeepEqual(generate(1, "a").orders, generate(2, "a").orders);
});

test("task ids are unique and every task has an oracle", () => {
  const ids = TASKS.map((t) => t.id);
  assert.equal(new Set(ids).size, ids.length);
  for (const id of ids) assert.ok(ORACLES[id], `missing oracle for ${id}`);
  assert.ok(TASKS.length >= 40, `only ${TASKS.length} tasks`);
});

for (const t of TASKS) {
  test(`${t.id}: fails untouched, passes with reference solution`, () => {
    const fresh = generate(1, "x");
    t.setup?.(fresh);
    assert.equal(t.check(fresh, "").pass, false, "checker passes on an untouched run");
    if (t.answer) assert.equal(t.check(fresh, "I don't know").pass, false, "checker passes a wrong answer");

    const solved = generate(1, "y");
    t.setup?.(solved);
    const answer = ORACLES[t.id](solved) ?? "";
    const r = t.check(solved, answer);
    assert.ok(r.pass, `reference solution failed: ${r.detail}`);
  });
}
