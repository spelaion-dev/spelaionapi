// The smoke test's own check of a screen: it waits for one that is changing, and still fails one
// that is wrong.
import assert from "node:assert/strict";
import { test } from "node:test";
import { A11Y_PROBLEMS } from "../smoke/a11y.mjs";
import { Page } from "../smoke/page.mjs";

/** A page whose screen has the problems of `looks`, one per look; the last one stays. */
function pageThatShows(looks) {
  let look = 0;
  const driver = {
    evaluate: async (expression) => (expression === A11Y_PROBLEMS ? looks[Math.min(look++, looks.length - 1)] : true),
  };
  return new Page(driver, () => {}, "");
}

const LOW = 'contrast 3.18:1 (needs 4.5): "Light"';

test("a color caught half way through its change is looked at again", async () => {
  await pageThatShows([[LOW], [LOW], []]).accessible("Settings");
});

test("a text that stays without contrast fails", async () => {
  await assert.rejects(pageThatShows([[LOW]]).accessible("Settings", 300), /Settings: 1 accessibility problems:\n {2}contrast 3\.18:1/);
});
