// One tab stop for a row of controls (src/roving.ts): where the arrows, Home and End
// move the focus, and which control holds the tab stop.
import assert from "node:assert/strict";
import { test } from "node:test";
import { rovingStop, rovingTarget } from "../src/roving.ts";

test("the arrows of the row's own direction move one control, wrapping around", () => {
  assert.equal(rovingTarget("ArrowDown", 0, 5, "vertical"), 1);
  assert.equal(rovingTarget("ArrowDown", 4, 5, "vertical"), 0);
  assert.equal(rovingTarget("ArrowUp", 0, 5, "vertical"), 4);
  assert.equal(rovingTarget("ArrowRight", 2, 3, "horizontal"), 0);
  assert.equal(rovingTarget("ArrowLeft", 1, 3, "horizontal"), 0);
});

test("the other direction's arrows, and other keys, do not move it", () => {
  assert.equal(rovingTarget("ArrowRight", 0, 5, "vertical"), null);
  assert.equal(rovingTarget("ArrowDown", 0, 5, "horizontal"), null);
  assert.equal(rovingTarget("Tab", 0, 5, "vertical"), null);
  assert.equal(rovingTarget("Enter", 0, 5, "vertical"), null);
});

test("Home and End go to the first and the last", () => {
  assert.equal(rovingTarget("Home", 3, 5, "vertical"), 0);
  assert.equal(rovingTarget("End", 0, 5, "vertical"), 4);
});

test("a row with nothing in it, or a focus outside it, starts from the first", () => {
  assert.equal(rovingTarget("ArrowDown", 0, 0, "vertical"), null);
  assert.equal(rovingTarget("ArrowDown", -1, 3, "vertical"), 1);
  assert.equal(rovingTarget("ArrowUp", 7, 3, "vertical"), 2);
});

test("the tab stop is the control last focused, else the chosen one, else the first", () => {
  const row = ["requests", "history", "agents", "settings"];
  assert.equal(rovingStop(row, "agents", "history"), "agents");
  assert.equal(rovingStop(row, null, "history"), "history");
  assert.equal(rovingStop(row, null, null), "requests");
  // A control that left the row gives it back.
  assert.equal(rovingStop(row, "gone", null), "requests");
  assert.equal(rovingStop([], null, null), null);
});
