// When the open tabs are kept.
import assert from "node:assert/strict";
import { test } from "node:test";
import { Keeper, within } from "../src/keeping.ts";

test("what changes is kept a while after the first change, however many more there are", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let kept = 0;
  const keeper = new Keeper(async () => (kept += 1), 1000);
  for (let at = 0; at < 9; at += 1) {
    keeper.changed();
    t.mock.timers.tick(100);
  }
  assert.equal(kept, 0);
  keeper.changed();
  t.mock.timers.tick(100);
  return new Promise((done) => setImmediate(done)).then(() => {
    assert.equal(kept, 1);
    t.mock.timers.tick(5000);
    assert.equal(kept, 1, "nothing else changed");
  });
});

test("one call at a time, and the last one keeps things as they are by then", async () => {
  let now = "a";
  const kept = [];
  let running = 0;
  const keeper = new Keeper(async () => {
    running += 1;
    assert.equal(running, 1);
    kept.push(now);
    await new Promise((next) => setImmediate(next));
    running -= 1;
    if (kept.length === 1) throw new Error("the disk is full");
    return kept.length;
  });
  const first = keeper.now();
  const second = keeper.now();
  await assert.rejects(first);
  now = "b";
  // The second one had not started when it changed.
  assert.equal(await second, 2);
  assert.equal(kept[0], "a");
  now = "c";
  assert.equal(await keeper.now(), 3);
  assert.equal(kept.at(-1), "c");
});

test("asking to keep them now is instead of doing it later", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let kept = 0;
  const keeper = new Keeper(async () => (kept += 1), 1000);
  keeper.changed();
  await keeper.now();
  t.mock.timers.tick(5000);
  await keeper.now();
  assert.equal(kept, 2);
});

test("what takes too long is not waited for", async () => {
  assert.equal(await within(Promise.resolve(1), 1000), 1);
  assert.equal(await within(new Promise(() => undefined), 5), null);
  await assert.rejects(within(Promise.reject(new Error("no")), 1000));
});
