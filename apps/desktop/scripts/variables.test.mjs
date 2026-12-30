// The variables of what is being written (`src/variables.ts`): which there are, where one is
// started, and what completes it.
import assert from "node:assert/strict";
import { test } from "node:test";
import { isMadeUp, isVariableName, matching, offered, pieces, startedAt, suggestedVariable, variableAt, variablesIn } from "../src/variables.ts";

const names = (text) => variablesIn(text).map(({ name }) => name);
const kinds = (text) => pieces(text).map(({ kind, from, to }) => [kind, text.slice(from, to)]);

test("a variable is a name between double braces, as the core reads it", () => {
  assert.deepEqual(names("{{host}}/v1/{{user.id}}?{{a-b_2}}"), ["host", "user.id", "a-b_2"]);
  assert.deepEqual(names("{host} {{}} {{ host }} {{ho st}}"), []);
  assert.deepEqual(kinds("a{{b}}{{c d}}"), [["text", "a"], ["variable", "{{b}}"], ["mistyped", "{{"], ["text", "c d}}"]]);
});

test("what is made up has a dollar, and is no variable", () => {
  assert.deepEqual(kinds("{{$guid.a}}{{$date:+2d}}"), [["made", "{{$guid.a}}"], ["made", "{{$date:+2d}}"]]);
  assert.deepEqual(kinds("{{$}}{{a:b}}").map(([kind]) => kind), ["mistyped", "text", "mistyped", "text"]);
  assert.deepEqual(names("{{$guid}}{{a}}"), ["a"]);
  const all = [{ name: "$guid" }, { name: "$date:+2d" }];
  for (const one of ["$guid", "$guid.order", "$date", "$date:-1w"]) assert.ok(isMadeUp(one, all), one);
  for (const one of ["$gui", "$guide", "guid"]) assert.ok(!isMadeUp(one, all), one);
});

test("what can be made up goes after the variables, and alone after a dollar", () => {
  assert.deepEqual(offered("", ["a"], ["$b"]), ["a", "$b"]);
  assert.deepEqual(offered("b", ["a"], ["$b"]), ["a"]);
  assert.deepEqual(offered("$", ["a"], ["$b"]), ["$b"]);
  assert.deepEqual(startedAt("{{$da", "te:+2d}}!"), { from: 2, to: 13, typed: "$da" });
  assert.deepEqual(startedAt("{{", "$guid}}"), { from: 2, to: 9, typed: "" });
});

test("the pieces are the whole text, whatever it has", () => {
  for (const text of ["", "{{", "}}{{", "{{{{a}}}}", "{{a}}}", "ñ{{é}}{{a}}\u{1f600}"]) {
    assert.equal(pieces(text).map(({ from, to }) => text.slice(from, to)).join(""), text);
  }
});

test("the variable at a place has it inside or at an end", () => {
  const text = "x{{a}}y";
  assert.equal(variableAt(text, 0), null);
  for (const at of [1, 3, 6]) assert.equal(variableAt(text, at)?.name, "a");
  assert.equal(variableAt(text, 7), null);
});

test("a name is started after the braces, and what is left of it is written over", () => {
  assert.deepEqual(startedAt("https://{{", ""), { from: 10, to: 10, typed: "" });
  assert.deepEqual(startedAt("{{ho", "st}}/v1"), { from: 2, to: 8, typed: "ho" });
  // Without its end, what follows is not of the name.
  assert.deepEqual(startedAt("{{ho", "/v1}}"), { from: 2, to: 4, typed: "ho" });
  for (const before of ["", "{", "{ho", "{{host}}", "{{ho st"]) assert.equal(startedAt(before, ""), null);
});

test("what starts with what is typed comes first, whatever its case", () => {
  const all = ["apiHost", "host", "HostName", "port"];
  const found = (typed) => matching(all, typed, (one) => one);
  assert.deepEqual(found("host"), ["host", "HostName", "apiHost"]);
  assert.deepEqual(found(""), all);
  assert.deepEqual(found("x"), []);
});

test("what a field is called becomes a name that can be one", () => {
  assert.equal(suggestedVariable("X-Api-Key"), "x-api-key");
  assert.equal(suggestedVariable("  Código postal "), "codigo_postal");
  for (const called of ["", "日本", "***"]) assert.equal(suggestedVariable(called), "");
  assert.ok(isVariableName("a.b-c_1") && !isVariableName("") && !isVariableName("a b"));
});
