// What a question of the way to a server says, above all when its server wrote it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { wordsOf } from "../src/routeWords.ts";

const { ask } = JSON.parse(readFileSync(new URL("../src/locales/en/shell.json", import.meta.url), "utf8"));
const t = (key, values = {}) => ask[key.replace("ask.", "")].replace(/\{\{(\w+)\}\}/g, (_, name) => values[name]);

const hidden = { kind: "hidden" };
const said = (text) => ({ kind: "text", text });
const words = (instructions, prompt) => {
  const { text, label } = wordsOf(t, { kind: "challenge", hop: 1, host: "a.test", instructions, prompt, echo: false });
  assert.ok(text.startsWith(t("ask.challengeText", { hop: 1, host: "a.test" })));
  return { says: text.includes("It says"), notShown: text.includes(ask.notShown), label };
};

test("a question of a server is in its own words", () => {
  assert.deepEqual(words(said("Hello"), said(" Code: ")), { says: true, notShown: false, label: "Code:" });
  assert.deepEqual(words(said("\n"), said("")), { says: false, notShown: false, label: ask.answer });
});

test("one that cannot be shown says why, whichever part it is", () => {
  assert.deepEqual(words(hidden, hidden), { says: false, notShown: true, label: ask.answer });
  assert.deepEqual(words(hidden, said("Code: ")), { says: false, notShown: true, label: "Code:" });
  assert.deepEqual(words(said("Hello"), hidden), { says: true, notShown: true, label: ask.answer });
});
