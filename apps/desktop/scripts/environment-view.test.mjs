// How the variables of environments are looked for, sorted and seen beside each other
// (src/environmentView.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { firstBeside, inOrder, isLacking, missingIn, seenIn, sideBySide, sortedBy, viewOf } from "../src/environmentView.ts";
import { formOf, savedOf, withoutVariable, withVariable } from "../src/environments.ts";

const text = (value) => ({ kind: "text", value });
const secret = (value) => ({ kind: "secret", value });
const SAYS = {
  name: "Shop",
  description: null,
  label: null,
  tunnel: null,
  hosts: null,
  tls: null,
  variables: { Zone: text("eu"), base: text("https://Shop.test"), item10: text("x"), item9: text("y"), token: secret("keychain"), ci: secret("env:CI_TOKEN") },
};
const names = (rows) => rows.map(({ name }) => name);

test("what is looked for is in the name or in what the file says, and never in a secret that was typed", () => {
  let form = formOf(SAYS);
  const found = (query) => names(seenIn(form, viewOf(form, query, null)));
  assert.deepEqual(found(""), Object.keys(SAYS.variables));
  assert.deepEqual(found("  shop BASE "), ["base"], "every word, in any order and case");
  assert.deepEqual(found("ci_token"), ["ci"]);
  assert.deepEqual(found("keychain"), [], "a word of the app is not of the file's values");
  assert.deepEqual(found("nothing"), []);
  form = withVariable(form, form.variables[4].id, { secret: "hunter2" });
  assert.deepEqual(found("hunter2"), []);
});

test("the file of a key is looked for by where it is", () => {
  const form = formOf({ ...SAYS, variables: { signer: { kind: "keyFile", value: "../keys/ci.pem" }, base: text("x") } });
  assert.deepEqual(names(seenIn(form, viewOf(form, "ci.pem", null))), ["signer"]);
});

test("sorting is by the name as people read it, then the other way round, and then as they came", () => {
  const form = formOf(SAYS);
  const rows = (sort) => names(seenIn(form, viewOf(form, "", sort)));
  const up = sortedBy("name", null);
  assert.deepEqual(rows(up), ["base", "ci", "item9", "item10", "token", "Zone"]);
  const down = sortedBy("name", up);
  assert.deepEqual(rows(down), ["Zone", "token", "item10", "item9", "ci", "base"]);
  assert.equal(sortedBy("name", down), null);
  assert.deepEqual(rows({ by: "place", descending: false }), ["base", "item9", "item10", "Zone", "token", "ci"]);
  assert.deepEqual(sortedBy("place", down), { by: "place", descending: false });
});

test("a row stays where it is while it is written, and what is new is always seen", () => {
  let form = formOf(SAYS);
  const view = viewOf(form, "item", { by: "name", descending: true });
  assert.deepEqual(names(seenIn(form, view)), ["item10", "item9"]);
  form = withVariable(form, form.variables[2].id, { name: "aaa" });
  assert.deepEqual(names(seenIn(form, view)), ["aaa", "item9"], "it is not lost for having another name");
  form = withVariable(form, form.nextRow, { name: "new" });
  assert.deepEqual(names(seenIn(form, view)), ["aaa", "item9", "new"]);
  form = withoutVariable(form, form.variables[3].id);
  assert.deepEqual(names(seenIn(form, view)), ["aaa", "new"]);
  // One with no name keeps the rest from being saved: it is never out of sight.
  form = withVariable(form, form.variables[0].id, { name: "" });
  assert.deepEqual(names(seenIn(form, viewOf(form, "nothing", null))), [""]);
});

test("looking and sorting change nothing of what is saved", () => {
  const form = formOf(SAYS);
  seenIn(form, viewOf(form, "item", { by: "place", descending: true }));
  assert.deepEqual(savedOf(form, SAYS), { now: SAYS, typed: [], renamed: [] });
  assert.deepEqual(Object.keys(savedOf(form, SAYS).now.variables), Object.keys(SAYS.variables));
});

test("a copy says which secrets are missing: those of its own place in the keychain", () => {
  const cells = { token: { kind: "missing" }, ci: { kind: "missing" }, base: { kind: "worth", worth: { kind: "text", text: "" } } };
  assert.deepEqual(missingIn(SAYS, { id: "shop", cells }), ["token"]);
  assert.deepEqual(missingIn(SAYS, { id: "shop", cells: { ...cells, token: { kind: "kept" } } }), []);
  assert.deepEqual(missingIn(SAYS, { id: "shop", cells: { ...cells, token: { kind: "notKnown", detail: "locked" } } }), [], "it is not said of one that nobody knows");
  assert.deepEqual(missingIn(SAYS, undefined), []);
});

test("each variable is a row, with what every environment has, and where one lacks it is told", () => {
  const worth = (value) => ({ kind: "worth", worth: { kind: "text", text: value } });
  const dev = { id: "dev", cells: { base: worth("a"), token: { kind: "kept" }, item10: worth(""), constructor: worth("x") } };
  const test = { id: "test", cells: { base: worth("b"), token: { kind: "missing" }, item9: { kind: "asked" }, item10: worth("1") } };
  const rows = sideBySide([dev, test]);
  assert.deepEqual(names(rows), ["base", "constructor", "item9", "item10", "token"]);
  assert.deepEqual(rows.filter(({ lacking }) => lacking).map(({ name }) => name), ["constructor", "item9", "token"]);
  assert.deepEqual(rows[1].cells, [worth("x"), undefined], "what every object has is no variable");
  assert.deepEqual(rows[2].cells, [undefined, { kind: "asked" }]);
  assert.deepEqual(sideBySide([]), []);
  for (const cell of [undefined, { kind: "missing" }, { kind: "worth", worth: { kind: "missing", missing: ["${user.x}"] } }]) assert.ok(isLacking(cell));
  for (const cell of [worth(""), { kind: "kept" }, { kind: "asked" }, { kind: "elsewhere", reference: "op://a" }, { kind: "notKnown", detail: "" }]) assert.ok(!isLacking(cell));
  assert.deepEqual(inOrder(["b", "B", "a"]), ["a", "B", "b"]);
});

test("the first ones that are seen are of the folder of the one that is chosen", () => {
  const one = (id, problem = null) => ({ id, name: id, problem });
  const all = [one("dev"), one("prod"), one("bad", { file: "bad.toml" }), one("/ab/dev"), one("/ab/prod"), one("/cd/only")];
  assert.deepEqual([...firstBeside(all, "dev")], ["dev", "prod"]);
  assert.deepEqual([...firstBeside(all, null)], ["dev", "prod"]);
  assert.deepEqual([...firstBeside(all, "/ab/prod")], ["/ab/dev", "/ab/prod"]);
  // With nothing beside it there, all of them.
  assert.deepEqual([...firstBeside(all, "/cd/only")], ["dev", "prod", "/ab/dev", "/ab/prod", "/cd/only"]);
});
