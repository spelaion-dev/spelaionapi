// The list of what agents asked for, when it is read again (`src/calls.ts`).
import assert from "node:assert/strict";
import { test } from "node:test";
import { readAgain } from "../src/calls.ts";

const page = (more, ...ids) => ({ calls: ids.map((id) => ({ id })), more });
const ids = ({ calls, more }) => [calls.map(({ id }) => id), more];

test("what was read before stays under what is read again", () => {
  assert.deepEqual(ids(readAgain(page(true, 9, 8, 7), page(false, 8, 7, 6, 5))), [[9, 8, 7, 6, 5], false]);
  assert.deepEqual(ids(readAgain(page(true, 9, 8, 7), null)), [[9, 8, 7], true]);
  // How one ended is what is read last.
  const [first] = readAgain({ calls: [{ id: 2, end: "answered" }], more: true }, { calls: [{ id: 2, end: "notSaid" }, { id: 1 }], more: false }).calls;
  assert.equal(first.end, "answered");
});

test("nothing is joined when some between the two were not read", () => {
  assert.deepEqual(ids(readAgain(page(true, 9, 8, 7), page(false, 6, 5))), [[9, 8, 7], true]);
  assert.deepEqual(ids(readAgain(page(true, 9, 8, 7), page(false, 5))), [[9, 8, 7], true]);
  // The audit was deleted.
  assert.deepEqual(ids(readAgain(page(false), page(false, 5))), [[], false]);
  assert.deepEqual(ids(readAgain(page(false, 1), page(true, 9, 8))), [[1], false]);
});
