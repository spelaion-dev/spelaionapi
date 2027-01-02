// The list of what agents asked for, when it is read again (`src/calls.ts`).
import assert from "node:assert/strict";
import { test } from "node:test";
import { callsReader, readAgain } from "../src/calls.ts";

const page = (more, ...ids) => ({ calls: ids.map((id) => ({ id })), more });
const ids = ({ calls, more }) => [calls.map(({ id }) => id), more];

test("what was read before stays under what is read again", () => {
  assert.deepEqual(ids(readAgain(page(true, 9, 8, 7), page(false, 8, 7, 6, 5))), [[9, 8, 7, 6, 5], false]);
  assert.deepEqual(ids(readAgain(page(true, 9, 8, 7), null)), [[9, 8, 7], true]);
  // How one ended is what is read last.
  const [first] = readAgain({ calls: [{ id: 2, end: "answered" }], more: true }, { calls: [{ id: 2, end: "notSaid" }, { id: 1 }], more: false }).calls;
  assert.equal(first.end, "answered");
});

test("nothing is joined when some between the two were not read", () => {
  assert.deepEqual(ids(readAgain(page(true, 9, 8, 7), page(false, 6, 5))), [[9, 8, 7], true]);
  assert.deepEqual(ids(readAgain(page(true, 9, 8, 7), page(false, 5))), [[9, 8, 7], true]);
  // The audit was deleted.
  assert.deepEqual(ids(readAgain(page(false), page(false, 5))), [[], false]);
  assert.deepEqual(ids(readAgain(page(false, 1), page(true, 9, 8))), [[1], false]);
});

test("a call of an audit that was deleted is not taken for the one with its number in the new one", () => {
  const written = (at, ...ids) => ids.map((id) => ({ id, at }));
  const last = { calls: written("new", 9, 8, 7), more: true };
  assert.deepEqual(readAgain(last, { calls: written("old", 12, 11, 10, 9, 8, 7, 6), more: false }), last);
  assert.deepEqual(readAgain(last, { calls: [...written("new", 7), ...written("old", 6)], more: false }), {
    calls: [...last.calls, ...written("old", 6)],
    more: false,
  });
});

/** What `callsReader` shows, and each thing that it asked for, to be answered in any order. */
function reading() {
  const asked = [];
  const shown = [];
  const reader = callsReader(
    (before) => new Promise((answer) => asked.push({ before, answer })),
    (page) => shown.push(ids(page)),
    (error) => shown.push(error),
  );
  const answer = async (at, given) => {
    asked[at].answer(given.calls === undefined ? { status: "error", error: given } : { status: "ok", data: given });
    await new Promise((done) => setImmediate(done));
  };
  return { reader, asked, shown, answer };
}

test("the older ones that were asked for are shown though the last ones are read meanwhile", async () => {
  for (const order of [[1, 2], [2, 1]]) {
    const { reader, asked, shown, answer } = reading();
    reader.refresh();
    await answer(0, page(true, 9, 8));
    reader.older();
    reader.refresh();
    assert.deepEqual(asked.map(({ before }) => before), [null, 9, null]);
    const answers = { 1: page(false, 8, 7, 6), 2: page(true, 10, 9, 8) };
    for (const at of order) await answer(at, answers[at]);
    assert.deepEqual(shown.at(-1), [[10, 9, 8, 7, 6], false]);
  }
});

test("the older ones are added once, and only under the ones that they are older than", async () => {
  const { reader, shown, answer } = reading();
  reader.older();
  reader.refresh();
  await answer(0, page(true, 9, 8));
  reader.older();
  reader.older();
  await answer(1, page(true, 8, 7, 6));
  await answer(2, page(true, 8, 7, 6));
  assert.deepEqual(shown, [[[9, 8], true], [[9, 8, 7, 6], true]]);
  // So many came that the ones between are not read.
  reader.older();
  reader.refresh();
  await answer(4, page(true, 30, 29));
  await answer(3, page(false, 6, 5, 4));
  assert.deepEqual(shown.at(-1), [[30, 29], true]);
});

test("the older ones of an audit that was deleted are not joined to the ones of the new one", async () => {
  const written = (at, more, ...all) => ({ calls: all.map((id) => ({ id, at })), more });
  for (const older of [written("new", false, 8, 7), written("new", false, 2, 1), written("new", false)]) {
    const { reader, asked, shown, answer } = reading();
    reader.refresh();
    await answer(0, written("old", true, 9, 8));
    reader.older();
    await answer(1, older);
    // The last ones are read again, and nothing else is shown before.
    assert.deepEqual(asked.map(({ before }) => before), [null, 9, null]);
    assert.equal(shown.length, 1);
    await answer(2, written("new", false, 2, 1));
    assert.deepEqual(shown.at(-1), [[2, 1], false]);
  }
});

test("what comes late, or once the list is gone, changes nothing", async () => {
  const { reader, shown, answer } = reading();
  reader.refresh();
  reader.refresh();
  await answer(1, page(false, 2));
  await answer(0, page(false, 1));
  assert.deepEqual(shown, [[[2], false]]);
  reader.older();
  reader.refresh();
  reader.stop();
  await answer(2, page(false, 1));
  await answer(3, "no disk");
  assert.deepEqual(shown, [[[2], false]]);
});

test("why the calls could not be read is told", async () => {
  const { reader, shown, answer } = reading();
  reader.refresh();
  await answer(0, "no disk");
  reader.refresh();
  await answer(1, page(true, 2));
  reader.older();
  await answer(2, "no disk either");
  assert.deepEqual(shown, ["no disk", [[2], true], "no disk either"]);
});
