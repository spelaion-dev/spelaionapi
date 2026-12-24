import assert from "node:assert/strict";
import { test } from "node:test";
import { groupsOf, linesOf } from "../src/postman.ts";

const say = (key, values = {}) => [key, ...Object.values(values)].join("|");

test("the files are the lines that say something, whatever the system ends them with", () => {
  assert.deepEqual(linesOf(" C:\\a b.json \r\n\n/home/ana/c.json\n  "), ["C:\\a b.json", "/home/ana/c.json"]);
  assert.deepEqual(linesOf(" \n"), []);
});

test("what does not arrive is told by its kind, each with where it was", () => {
  const search = ["Shop", "Orders", "Search"];
  const groups = groupsOf(say, (_, { kind }) => kind, [
    { place: ["Shop"], what: { kind: "script" } },
    { place: search, what: { kind: "examples", count: 2 } },
    { place: search, what: { kind: "script" } },
    { place: search, what: { kind: "refused", problem: { reason: { kind: "request" } } } },
    { place: [], what: { kind: "dynamic", from: "$guid", to: "dynamic.guid" } },
  ]);
  assert.deepEqual(groups, [
    { kind: "script", items: ["Shop", "Shop / Orders / Search"] },
    { kind: "examples", items: ["postman.detailed|Shop / Orders / Search|2"] },
    { kind: "refused", items: ["postman.detailed|Shop / Orders / Search|request"] },
    { kind: "dynamic", items: ["postman.changed|$guid|dynamic.guid"] },
  ]);
});
