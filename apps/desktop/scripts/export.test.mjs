import assert from "node:assert/strict";
import { test } from "node:test";
import { groupsOf } from "../src/export.ts";

const say = (key, values = {}) => [key, ...Object.values(values)].join("|");

test("what does not go is told by its kind, each with where it is", () => {
  const search = ["Shop", "Orders", "Search"];
  const groups = groupsOf(say, (_, { kind }) => kind, [
    { place: ["Shop"], what: { kind: "secret", name: "token" } },
    { place: search, what: { kind: "redirects" } },
    { place: search, what: { kind: "secret", name: "api_key" } },
    { place: search, what: { kind: "captures", count: 2 } },
    { place: search, what: { kind: "broken", problem: { reason: { kind: "request" } } } },
    { place: [], what: { kind: "noServer", name: "base_url" } },
  ]);
  assert.deepEqual(groups, [
    { kind: "secret", items: ["postman.detailed|Shop|token", "postman.detailed|Shop / Orders / Search|api_key"] },
    { kind: "redirects", items: ["Shop / Orders / Search"] },
    { kind: "captures", items: ["postman.detailed|Shop / Orders / Search|2"] },
    { kind: "broken", items: ["postman.detailed|Shop / Orders / Search|request"] },
    { kind: "noServer", items: ["base_url"] },
  ]);
});
