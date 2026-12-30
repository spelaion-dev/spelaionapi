// What the person changes of the example that the core proposes (src/exampleChoice.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { headersWith, NO_CHOICE, shownWith } from "../src/exampleChoice.ts";

const header = (name, goes, canGo = true) => ({ name, value: "x", goes, canGo });
const HEADERS = [header("Date", false), header("Content-Type", true), header("Set-Cookie", false, false)];

test("choosing a header keeps the ones that went by default", () => {
  const more = headersWith(NO_CHOICE, HEADERS, 0, true);
  assert.deepEqual([...more.headers].sort(), [0, 1]);
  assert.deepEqual(headersWith(more, HEADERS, 1, false).headers, [0]);
  assert.deepEqual(headersWith(NO_CHOICE, HEADERS, 1, false).headers, [], "none is not the default");
});

test("a hidden place is shown, and hidden again", () => {
  const shown = shownWith(shownWith(NO_CHOICE, 2, true), 0, true);
  assert.deepEqual(shown.shown, [2, 0]);
  assert.deepEqual(shownWith(shown, 2, true).shown, [0, 2], "never twice");
  assert.deepEqual(shownWith(shown, 2, false).shown, [0]);
  assert.deepEqual(NO_CHOICE.shown, []);
});
