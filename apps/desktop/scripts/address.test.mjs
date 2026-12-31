// The address and the rows of its query (src/address.ts): whichever is edited, both say the same.
// That what they say is what is sent is tested by the core with the same cases
// (crates/spelaionapi-core/src/send/draft.rs).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { addressOf, decoded, parameterSaying, partsOf, pathNames, withAddress, withoutParameter, withParameter, withQuery } from "../src/address.ts";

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

const plain = { encoded: false, enabled: true, description: null };
const said = (state) => partsOf(state).query.map(({ name, value, encoded }) => [name, value, encoded]);

test("what is typed in an address is saved as it is sent, and comes back the same", () => {
  for (const { typed: address, query, saved } of cases) {
    const parts = partsOf(typed(address));
    const rows = saved ?? query.map(([name, value]) => [name, value, false]);
    assert.deepEqual(parts.query, rows.map(([name, value, encoded]) => ({ ...plain, name, value, encoded })), address);
    const back = addressOf(parts.url, parts.query, {});
    assert.deepEqual(back.query.map((row) => [row.name, row.value]), query.map(([name, value]) => [name, value ?? ""]), address);
    assert.deepEqual(partsOf(back), parts, address);
    assert.deepEqual(partsOf(typed(back.address)), parts, "and when what it says is typed again");
  }
});

test("a variable, and what is made up, is never encoded in an address", () => {
  const written = "http://a/x?since={{$date:+2d}}&f=name%3D{{name}}&g={{a.b-c}}+1";
  const state = agree(typed(written));
  assert.deepEqual(rows(state), ["since={{$date:+2d}}", "f=name={{name}}", "g={{a.b-c}} 1"]);
  assert.deepEqual(said(state), [["since", "{{$date:+2d}}", false], ["f", "name%3D{{name}}", true], ["g", "{{a.b-c}}+1", true]]);
  assert.equal(addressOf("http://a/x", partsOf(state).query, {}).address, written);
  assert.equal(withParameter(state, 1, { value: "{{$date:+3d}}+1" }).address, "http://a/x?since={{$date:+3d}}%2B1&f=name%3D{{name}}&g={{a.b-c}}+1");
  assert.equal(decoded("%zz+{{$date:+2d}}%"), "%zz {{$date:+2d}}%");
});

test("what is edited in the table of one that is written encoded is encoded whole, and the rest stays", () => {
  const state = typed("http://a/x?q=a%2Cb&r=a,b&filter%5Ba%5D=1");
  assert.equal(agree(withParameter(state, 1, { value: "a,c {{x}}&d=ñ" })).address, "http://a/x?q=a%2Cc%20{{x}}%26d%3D%C3%B1&r=a,b&filter%5Ba%5D=1");
  assert.equal(agree(withParameter(state, 2, { value: "a,c" })).address, "http://a/x?q=a%2Cb&r=a,c&filter%5Ba%5D=1", "one that is not goes on as it was");
  assert.equal(agree(withParameter(state, 3, { value: "2" })).address, "http://a/x?q=a%2Cb&r=a,b&filter%5Ba%5D=2");
  assert.equal(agree(withParameter(state, 3, { name: "filter[b]" })).address, "http://a/x?q=a%2Cb&r=a,b&filter%5Bb%5D=1");
  // Written again from nothing, it goes on being one of those.
  let again = agree(withParameter(state, 1, { value: "" }));
  for (const value of ["x", "x,", "x,y"]) again = agree(withParameter(again, 1, { value }));
  assert.equal(again.address, "http://a/x?q=x%2Cy&r=a,b&filter%5Ba%5D=1");
  assert.deepEqual(said(again)[0], ["q", "x%2Cy", true]);
  // Until it is the address what says it in another way.
  again = agree(withAddress(again, "http://a/x?q=x,y"));
  assert.deepEqual(said(again), [["q", "x,y", false]]);
  assert.equal(agree(withParameter(again, 1, { value: "x,z" })).address, "http://a/x?q=x,z");
  // As text it is the same.
  const [first] = state.query;
  assert.equal(parameterSaying(first, "q", "a,b").written, "q=a%2Cb");
  assert.equal(parameterSaying(first, "q", "a,c").written, "q=a%2Cc");
  assert.equal(parameterSaying(first, "p", null).written, "p");
});

test("a row that nobody changed is saved as its file has it", () => {
  const query = [
    { ...plain, name: "a", value: "b", encoded: true, description: "The mark is for nothing" },
    { ...plain, name: "c%2Cd", value: "%2C", enabled: false },
    { ...plain, name: "e", value: null, encoded: true },
    { ...plain, name: "s", value: "%2f", encoded: true },
  ];
  const state = agree(addressOf("/x", query, {}));
  assert.equal(state.address, "/x?a=b&e&s=%2f");
  assert.deepEqual(rows(state), ["a=b", "*c%2Cd=%2C", "e=", "s=/"]);
  assert.deepEqual(partsOf(state).query, query);
  assert.deepEqual(partsOf(withParameter(state, 4, { enabled: false })).query, query.with(3, { ...query[3], enabled: false }));
  assert.deepEqual(partsOf(withQuery(state, state.query.toReversed())).query, query.toReversed());
  // Changed and written as it was, it is the one of its file.
  const changed = withParameter(state, 1, { value: "c,d" });
  assert.deepEqual(partsOf(changed).query[0], { ...query[0], value: "c%2Cd" });
  assert.deepEqual(partsOf(withParameter(changed, 1, { value: "b" })).query, query);
  assert.deepEqual(partsOf(withAddress(withAddress(state, "/x?a=b&e&s=/"), "/x?a=b&e&s=%2f")).query, query);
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
  const texts = ["", "a", "b=", "a b", "&", "%", "%41", "%2C", "%2c%", "%FF", "+", "#", "?", "ñ", "🎉", "{x}", "{{v}}", "{{$date:+2d}}", "=", "é&=%"];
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
    const parts = partsOf(state);
    assert.deepEqual(partsOf(addressOf(parts.url, parts.query, {})), parts, state.address);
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
