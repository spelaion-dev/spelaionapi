import assert from "node:assert/strict";
import { test } from "node:test";
import { changeKind } from "../src/reviews.ts";

test("what is reviewed is new, gone or changed", () => {
  const said = { kind: "text", text: "1" };
  const change = (before, after) => ({ field: "url", before, after });
  assert.equal(changeKind([change(null, said), change(null, { kind: "nothing" })]), "new");
  assert.equal(changeKind([change(said, null)]), "gone");
  assert.equal(changeKind([change(said, said)]), "changed");
  assert.equal(changeKind([change(null, said), change(said, null)]), "changed");
});
