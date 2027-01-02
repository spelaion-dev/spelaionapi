// The search of what agents may use, in Settings (`src/agentsAccess.ts`).
import assert from "node:assert/strict";
import { test } from "node:test";
import { placesWith } from "../src/agentsAccess.ts";

const collection = (name) => ({ id: name, name, given: [] });
const all = {
  ofNothing: [],
  places: [
    { id: null, team: null, environments: [], collections: [collection("Shop"), collection("Bank")] },
    { id: "/1", team: "web", environments: [], collections: [collection("Shop")] },
    { id: "/2", team: "empty", environments: [], collections: [] },
  ],
};
const found = (query) => placesWith(all, query).map(({ team, collections }) => [team, collections.map(({ name }) => name)]);

test("a folder is there when it has a collection that is found", () => {
  assert.deepEqual(found(""), [[null, ["Shop", "Bank"]], ["web", ["Shop"]]]);
  assert.deepEqual(found(" bank "), [[null, ["Bank"]]]);
  assert.deepEqual(found("shop WEB"), [["web", ["Shop"]]]);
  assert.deepEqual(found("nothing"), []);
});
