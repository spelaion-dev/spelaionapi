// How the smoke test times something on a computer that is busy with other things: a round that
// they slowed down is measured again, and what is slow by itself still fails.
import assert from "node:assert/strict";
import { test } from "node:test";
import { middleOf, quickest } from "../smoke/rounds.mjs";

/** The round that failed in CI with nothing wrong in the filter (run 51425868853). */
const SLOWED = [22, 8, 7, 13, 36, 19, 20, 7, 27, 11, 19, 12];
/** One of the same computers with nothing in its way. */
const USUAL = [9, 9, 8, 7, 8, 6, 5, 4, 8, 10, 8, 5];

/** Measures `rounds` in order, the last one again and again; `asked` counts them. */
function measuring(rounds) {
  const measure = async () => rounds[Math.min(measure.asked++, rounds.length - 1)];
  measure.asked = 0;
  return measure;
}
const within = (measure) => quickest(measure, { limit: 16, rounds: 5, pause: 0 });

test("the middle is between the two in the middle", () => {
  assert.equal(middleOf([4, 1, 3, 2]), 2.5);
  assert.equal(middleOf([9, 1, 5]), 5);
});

test("a round within the limit is not measured again", async () => {
  const measure = measuring([USUAL]);
  assert.equal((await within(measure)).middle, 8);
  assert.equal(measure.asked, 1);
});

test("a round that the computer slowed down does not fail", async () => {
  const measure = measuring([SLOWED, USUAL]);
  assert.ok((await within(measure)).middle < 16);
  assert.equal(measure.asked, 2);
});

test("rounds slowed down in different places do not fail, though each one is over the limit", async () => {
  const slowed = (from) => USUAL.map((time, at) => (at % 3 === from ? time : time + 20));
  const rounds = [slowed(0), slowed(1), slowed(2)];
  for (const round of rounds) assert.ok(middleOf(round) >= 16);
  assert.ok((await within(measuring(rounds))).middle < 16);
});

test("what is slow in every round fails, after as many as there may be", async () => {
  const measure = measuring([USUAL.map((time) => time + 12)]);
  const { middle, times } = await within(measure);
  assert.ok(middle >= 16);
  assert.equal(measure.asked, 5);
  assert.equal(times.length, 5);
});

test("a quick time here and there does not hide what is slow", async () => {
  const slow = USUAL.map((time) => time + 12);
  const { middle } = await within(measuring([0, 1, 2, 3, 4].map((round) => slow.map((time, at) => (at === round ? 1 : time)))));
  assert.ok(middle >= 16);
});
