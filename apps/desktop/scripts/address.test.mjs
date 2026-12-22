// The address and the rows of its query (src/address.ts): whichever is edited, both say the same.
// That what they say is what is sent is tested by the core with the same cases
// (crates/spelaionapi-core/src/send/draft.rs).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { pathNames, withAddress, withoutParameter, withParameter } from "../src/address.ts";

const cases = JSON.parse(readFileSync(new URL("../../../crates/spelaionapi-core/tests/fixtures/addresses.json", import.meta.url), "utf8"));
const EMPTY = { address: "", query: [], path: {}, nextRow: 1 };
const typed = (address) => withAddress(EMPTY, address);
/** The rows as pairs; one that is turned off has a star. */
const rows = (state) => state.query.map((row) => `${row.enabled ? "" : "*"}${row.name}=${row.value}`);
const ids = (state) => state.query.map((row) => row.id);

/** What has to hold after any edit: reading the address again gives the rows that are on. */
function agree(state) {
  const on = state.query.filter((row) => row.enabled && row.written !== "");
  assert.ok(state.query.every((row) => row.written !== "" || (row.name === "" && row.value === "")), "a row with something is not in the address");
  assert.deepEqual(rows(typed(state.address)), rows({ query: on }), state.address);
  assert.equal(new Set(ids(state)).size, state.query.length, "two rows with one id");
  assert.ok(state.query.every((row) => row.id < state.nextRow));
  return state;
}

test("the rows say what the address does, and the address what the rows do", () => {
  for (const { typed: address, query, path, written } of cases) {
    const state = agree(typed(address));
    assert.equal(state.address, address, "what the person types is not touched");
    assert.deepEqual(state.query.map((row) => [row.name, row.value]), query.map(([name, value]) => [name, value ?? ""]), address);
    assert.deepEqual(pathNames(address), Object.keys(path ?? {}), address);
    // The same rows written one by one, by hand.
    let again = withAddress(EMPTY, written.replace(/^([^?#]*)\?[^#]*/, "$1"));
    for (const [name, value] of query) {
      const id = again.nextRow;
      again = agree(withParameter(again, id, value === null ? { name } : { name, value: "x" }));
      if (value !== null) again = agree(withParameter(again, id, { value }));
    }
    assert.equal(again.address, written, address);
  }
});

test("editing a row writes only its own part, and only the half that was edited", () => {
  const state = typed("http://a/x?q=a+b&w=%FF&e#top");
  assert.equal(withParameter(state, 2, { name: "v" }).address, "http://a/x?q=a+b&v=%FF&e#top");
  assert.equal(withParameter(state, 1, { value: "a&b" }).address, "http://a/x?q=a%26b&w=%FF&e#top");
  assert.equal(withParameter(state, 3, { value: "1" }).address, "http://a/x?q=a+b&w=%FF&e=1#top");
  assert.equal(withParameter(state, 3, { name: "f" }).address, "http://a/x?q=a+b&w=%FF&f#top");
  const emptied = withParameter(withParameter(state, 3, { value: "1" }), 3, { value: "" });
  assert.equal(emptied.address, "http://a/x?q=a+b&w=%FF&e=#top", "it had a value: it has an empty one");
});

test("a row that is turned off leaves the address, and comes back to its place", () => {
  const state = typed("http://a?s=1&s=2&s=3");
  const off = agree(withParameter(state, 2, { enabled: false }));
  assert.equal(off.address, "http://a?s=1&s=3");
  assert.deepEqual(rows(off), ["s=1", "*s=2", "s=3"]);
  const edited = agree(withParameter(off, 2, { value: "a b" }));
  assert.equal(edited.address, "http://a?s=1&s=3");
  assert.equal(agree(withParameter(edited, 2, { enabled: true })).address, "http://a?s=1&s=a%20b&s=3");
  assert.equal(agree(withParameter(typed("http://a?b=1"), 1, { enabled: false })).address, "http://a");
});

test("a row with nothing in it is not in the address, and stays in the table", () => {
  const state = agree(withParameter(typed("http://a?b=1&c=2"), 1, { name: "", value: "" }));
  assert.equal(state.address, "http://a?c=2");
  assert.deepEqual(rows(state), ["=", "c=2"]);
  assert.equal(agree(withParameter(state, 1, { value: "3" })).address, "http://a?=3&c=2");
  assert.deepEqual(rows(agree(withoutParameter(state, 1))), ["c=2"]);
});

test("while the address is typed each row goes on being the same one", () => {
  let state = EMPTY;
  for (const letter of "http://a/x?name=ana&name=eva") state = agree(withAddress(state, state.address + letter));
  assert.deepEqual(rows(state), ["name=ana", "name=eva"]);
  assert.deepEqual(ids(state), [1, 2]);

  state = agree(withParameter(state, 1, { enabled: false }));
  state = agree(withAddress(state, "http://a/x?name=eva&page=2"));
  assert.deepEqual(rows(state), ["*name=ana", "name=eva", "page=2"]);
  assert.deepEqual(ids(state), [1, 2, 3], "the one that is off stays where it was");
  // One in front of the ones that were there, one changed in the middle, and one less.
  state = agree(withAddress(state, "http://a/x?new=0&name=eva&page=2"));
  assert.deepEqual(rows(state), ["*name=ana", "new=0", "name=eva", "page=2"]);
  assert.deepEqual(ids(state), [1, 4, 2, 3]);
  state = agree(withAddress(state, "http://a/x?new=0&name=eve&page=2"));
  assert.deepEqual(ids(state), [1, 4, 2, 3]);
  state = agree(withAddress(state, "http://a/x?new=0&page=2"));
  assert.deepEqual(ids(state), [1, 4, 3]);
  assert.deepEqual(rows(agree(withAddress(state, "http://b"))), ["*name=ana"]);
});

test("whatever is edited, in whatever order, both agree", () => {
  // The same turns each time: a failure can be run again.
  let seed = 7;
  const random = (below) => (seed = (seed * 48271) % 2147483647) % below;
  const texts = ["", "a", "b=", "a b", "&", "%", "%41", "+", "#", "?", "ñ", "🎉", "{x}", "{{v}}", "=", "é&=%"];
  const text = () => texts[random(texts.length)];
  let state = EMPTY;
  for (let turn = 0; turn < 20_000; turn += 1) {
    const row = state.query[random(state.query.length + 1)];
    const id = row?.id ?? state.nextRow;
    switch (random(6)) {
      case 0:
        state = withParameter(state, id, { name: text() });
        break;
      case 1:
        state = withParameter(state, id, { value: text() });
        break;
      case 2:
        state = withParameter(state, id, { enabled: !(row?.enabled ?? false) });
        break;
      case 3:
        state = withoutParameter(state, id);
        break;
      case 4: {
        const at = random(state.address.length + 1);
        state = withAddress(state, state.address.slice(0, at) + text() + state.address.slice(at + random(3)));
        break;
      }
      default:
        if (state.query.length > 8) state = withAddress(state, "http://a/x?b=1");
    }
    agree(state);
  }
});

test("the names of a path are the ones between single braces, never of the host or the query", () => {
  assert.deepEqual(pathNames("https://{no}.a/users/{id}/{id}/{order.id}?q={no}#{no}"), ["id", "order.id"]);
  assert.deepEqual(pathNames("{{base}}/users/{id}/{{no}}/{a b}/{}"), ["id"]);
  assert.deepEqual(pathNames("{{scheme}}://{no}/{id}"), ["id"]);
  assert.deepEqual(pathNames("a.com/{id"), []);
});

test("a name of the path that is changed keeps its value", () => {
  const state = { ...typed("http://a/{id}/{other}"), path: { id: "7", other: "8" } };
  assert.deepEqual(withAddress(state, "http://a/{ids}/{other}").path, { other: "8", ids: "7" });
  assert.deepEqual(withAddress(state, "http://a/{other}").path, { id: "7", other: "8" }, "taken out: it may come back");
  assert.deepEqual(withAddress(state, "http://a/{x}/{y}").path, { id: "7", other: "8" }, "nobody knows which is which");
});
