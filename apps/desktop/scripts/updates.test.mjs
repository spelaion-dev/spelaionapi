// What the page does with an update of the app (src/updates.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { canLeave, installing, offered, percent } from "../src/updates.ts";

const available = { kind: "available", current: "0.1.0", version: "0.2.0", notes: null };

test("only a check that found a newer version offers one", () => {
  assert.equal(offered({ kind: "checked", found: available }), available);
  for (const state of [{ kind: "unknown" }, { kind: "checking" }, { kind: "failed", text: "no connection" }, { kind: "checked", found: { kind: "upToDate", current: "0.2.0" } }, { kind: "checked", found: { kind: "notConfigured", current: "0.1.0" } }]) {
    assert.equal(offered(state), null);
  }
});

test("how much has arrived is told when the size is known", () => {
  assert.equal(percent(5, null), null);
  assert.equal(percent(5, 0), null);
  assert.equal(percent(1, 3), 33);
  assert.equal(percent(4, 3), 100);
});

/** Installs with what each step answers. `leavesAt` is the step during which the person leaves. */
async function install({ download = null, install = null, leavesAt = null } = {}) {
  const done = [];
  const told = [];
  let isThere = true;
  const step = (name, answer) => async () => {
    done.push(name);
    if (leavesAt === name) isThere = false;
    return answer;
  };
  await installing({ download: step("download", download), keep: step("keep", null), install: step("install", install) }, () => isThere, (one) => told.push(one));
  return { done, told };
}

test("the tabs are kept once the update has arrived, right before it is installed", async () => {
  const { done, told } = await install();
  assert.deepEqual(done, ["download", "keep", "install"]);
  assert.deepEqual(told.map((step) => step.kind), ["downloading", "installing"]);
  assert.ok(!told.some(canLeave));
});

test("one that is refused is not installed, and it says why", async () => {
  const { done, told } = await install({ download: "refused" });
  assert.deepEqual(done, ["download"]);
  assert.deepEqual(told.at(-1), { kind: "failed", text: "refused" });
  assert.ok(canLeave(told.at(-1)));
});

test("nothing is installed once the person has left, whenever they do", async () => {
  assert.deepEqual((await install({ leavesAt: "download" })).done, ["download"]);
  assert.deepEqual((await install({ leavesAt: "keep" })).done, ["download", "keep"]);
});

test("one that could not be installed says why", async () => {
  assert.deepEqual((await install({ install: "no permission" })).told.at(-1), { kind: "failed", text: "no permission" });
});
