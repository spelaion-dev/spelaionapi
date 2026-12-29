// Where an answer goes in its tab, and how much of it it has (src/answerPlace.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { dragged, placeIn, stepped } from "../src/answerPlace.ts";

test("in a narrow tab an answer goes below, whatever was chosen", () => {
  assert.deepEqual([600, 719, 720, 1500].map((width) => placeIn(width, "beside")), ["below", "below", "beside", "beside"]);
  assert.equal(placeIn(1500, "below"), "below");
});

test("the line gives an answer what it takes from the request, and leaves room for both", () => {
  assert.equal(dragged(50, 100, 1000), 40);
  assert.equal(dragged(50, -101, 1000), 60);
  assert.deepEqual([dragged(50, 9000, 1000), dragged(50, -9000, 1000)], [20, 80]);
  // A tab that is not in sight has no room to say anything.
  assert.equal(dragged(35, 10, 0), 35);
  assert.deepEqual([stepped(50, 1), stepped(50, -1), stepped(22, 1), stepped(80, -1)], [45, 55, 20, 80]);
});
