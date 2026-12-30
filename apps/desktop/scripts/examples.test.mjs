// What the person changes of the example that the core proposes (src/exampleChoice.ts).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { alsoWith, headersWith, NO_CHOICE, shownWith, whyNotSaved } from "../src/exampleChoice.ts";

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

test("a text is hidden once, and an empty one is none", () => {
  const one = alsoWith(NO_CHOICE, "Ana");
  assert.deepEqual(one.also, ["Ana"]);
  assert.equal(alsoWith(one, "Ana"), one);
  assert.equal(alsoWith(one, ""), one);
  assert.deepEqual(alsoWith(one, "a").also, ["Ana", "a"]);
});

test("a text that was written and not hidden is never left in what is saved", () => {
  const seen = { isLast: true, name: "Found", text: "" };
  assert.equal(whyNotSaved(seen), null);
  assert.equal(whyNotSaved({ ...seen, text: "Ana Ruiz" }), "text");
  assert.equal(whyNotSaved({ ...seen, text: " " }), "text", "a space is a text too");
  assert.equal(whyNotSaved({ ...seen, name: " " }), "name");
  assert.equal(whyNotSaved({ ...seen, isLast: false }), "waiting");
});

test("who deletes a request is told that its examples go with it", () => {
  for (const [locale, word] of [
    ["en", /examples/],
    ["es", /ejemplos/],
  ]) {
    const { tree } = JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8"));
    assert.match(tree.deleteRequest, word);
  }
});
