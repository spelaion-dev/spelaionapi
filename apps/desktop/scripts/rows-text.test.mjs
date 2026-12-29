// The rows of a table as text, and what is done to them all at once.
import assert from "node:assert/strict";
import { test } from "node:test";
import { withAddress, withParameter } from "../src/address.ts";
import { editedItem, NO_TABS, opened, withField, withHeader, withPart } from "../src/drafts.ts";
import { rowsIn, textOf } from "../src/rowsText.ts";
import { isSaidBy, textIn, withPartFiles, withRowMoved, withText } from "../src/tables.ts";

const [NEW] = opened(NO_TABS).tabs;
const KINDS = ["parameter", "header", "field", "part"];
const with_ = (now, change) => ({ ...now, ...change });
const says = (row) => ({ name: "", value: null, enabled: true, description: null, isFile: false, contentType: "", ...row });

const rowsOf = {
  parameter: (now) => editedItem(now).query,
  header: (now) => editedItem(now).headers,
  field: (now) => editedItem({ ...now, body: { ...now.body, kind: "form" } }).body.fields,
  part: (now) => editedItem({ ...now, body: { ...now.body, kind: "multipart" } }).body.parts,
};

test("a line is a row, and its mark says what else it has", () => {
  const text = ["# What it takes", "Accept: */*", "// X-Off: no", "X-Long:", "| one", "|", "|   two ", '"a:b": "c"', "X-Name"].join("\n");
  assert.deepEqual(rowsIn(text, "header"), [
    says({ name: "Accept", value: "*/*", description: "What it takes" }),
    says({ name: "X-Off", value: "no", enabled: false }),
    says({ name: "X-Long", value: "one\n\n  two " }),
    says({ name: "a:b", value: '"c"' }),
    says({ name: "X-Name", value: "" }),
  ]);
  assert.deepEqual(rowsIn("a\nb:\n:c", "parameter"), [says({ name: "a" }), says({ name: "b", value: "" }), says({ value: "c" })]);
  assert.deepEqual(rowsIn("photo: < a b.png\n;type=image/png\nuser: <b>\nat: @me", "part"), [
    says({ name: "photo", value: "a b.png", isFile: true, contentType: "image/png" }),
    says({ name: "user", value: "<b>" }),
    says({ name: "at", value: "@me" }),
  ]);
});

test("a text that comes from somewhere else is read as it was meant", () => {
  const text = 'Host:a.example\r\n  Accept:   */*  \r\n\r\n//X-Off:1\r\nIf-None-Match: "33a64"\r\nReferer: https://a.example/x?y=1:2\r\n';
  assert.deepEqual(rowsIn(text, "header"), [
    says({ name: "Host", value: "a.example" }),
    says({ name: "Accept", value: "*/*" }),
    says({ name: "X-Off", value: "1", enabled: false }),
    says({ name: "If-None-Match", value: '"33a64"' }),
    says({ name: "Referer", value: "https://a.example/x?y=1:2" }),
  ]);
  // A mark with nothing to go with is a row too: nothing that is written is lost.
  assert.deepEqual(rowsIn("| a: b\n# left", "header"), [says({ name: "| a", value: "b" }), says({ description: "left" })]);
  // What is not of a body in parts means nothing else elsewhere, and never a file of the computer.
  assert.deepEqual(rowsIn("a: < b\n;type=c", "field"), [says({ name: "a", value: "< b" }), says({ name: ";type=c", value: "" })]);
});

const PIECES = ["a", "b: c", ":", "//", "#", "|", ";type=", '"', "\\", "<", "< ", " ", "  ", "\t", "\n", "\n\n", "\r\n", "\r", "\0", "\x7f", "\u0085", "\u2028", "\u00a0", "\ufeff", "{{v}}", "@x", "%", "&", "=", "+", "ñ", "🎉", "\ud83c", "null"];
/** The same turns each time: a failure can be run again. */
function chance(seed) {
  let now = seed;
  const below = (most) => (now = (now * 48271) % 2147483647) % most;
  const text = () => Array.from({ length: below(5) }, () => PIECES[below(PIECES.length)]).join("");
  return { below, text };
}

/** A request with `count` rows in each table that say anything. */
function anyRequest({ below, text }, count) {
  let now = withAddress(NEW, "http://a/{x}#end");
  now = with_(NEW, now);
  for (let at = 0; at < count; at += 1) {
    const row = () => ({ name: text(), ...(below(4) === 0 ? {} : { value: text() }), enabled: below(3) > 0, description: below(2) === 0 ? null : text() });
    now = with_(now, withParameter(now, now.nextRow, row()));
    now = with_(now, withHeader(now, now.nextRow, row()));
    now = with_(now, withField(now, now.nextRow, row()));
    now = with_(now, withPart(now, now.nextRow, { ...row(), isFile: below(2) === 0, file: text(), contentType: below(2) === 0 ? "" : text() }));
    // One that is there twice.
    if (below(5) === 0) now = with_(now, withHeader(now, now.nextRow, (({ id, ...rest }) => rest)(now.headers[0])));
  }
  return now;
}

test("going to the text and back loses nothing, in any table", () => {
  const random = chance(11);
  for (let turn = 0; turn < 5_000; turn += 1) {
    const now = anyRequest(random, 1 + random.below(4));
    for (const kind of KINDS) {
      const text = textIn(now, kind);
      const again = `${kind}: ${JSON.stringify(text)}`;
      // As an editor has it, whose lines end in one way.
      assert.equal(text.replace(/\r\n?/g, "\n"), text, again);
      assert.ok(isSaidBy(now, kind, text), again);
      const back = with_(now, withText(now, kind, text));
      assert.deepEqual(rowsOf[kind](back), rowsOf[kind](now), again);
      assert.equal(back.address, now.address, again);
      // The same, with nothing of what was there to go by.
      const empty = with_(NEW, withAddress(NEW, "http://a/{x}#end"));
      const made = with_(empty, withText(empty, kind, text));
      assert.deepEqual(rowsOf[kind](made), rowsOf[kind](now), again);
      assert.equal(textIn(made, kind), text, again);
    }
  }
});

test("any text is read, and says the same once it is written again", () => {
  const random = chance(23);
  let before = NEW;
  for (let turn = 0; turn < 20_000; turn += 1) {
    const text = random.text() + random.text() + random.text();
    for (const kind of KINDS) {
      const rows = rowsIn(text, kind);
      assert.deepEqual(rowsIn(textOf(rows, kind), kind), rows, `${kind}: ${JSON.stringify(text)}`);
      const now = with_(NEW, withText(NEW, kind, text));
      assert.ok(isSaidBy(now, kind, text), `${kind}: ${JSON.stringify(text)}`);
      const other = `${random.text()}\n${text.slice(random.below(3))}`;
      const next = with_(now, withText(now, kind, other, turn % 2 === 0 ? now : before));
      assert.ok(isSaidBy(next, kind, other), `${kind}: ${JSON.stringify([text, other])}`);
      const ids = (kind === "parameter" ? next.query : kind === "header" ? next.headers : kind === "field" ? next.body.fields : next.body.parts).map(({ id }) => id);
      assert.ok(new Set(ids).size === ids.length && ids.every((id) => id < next.nextRow), `${kind}: ${JSON.stringify([text, other])}`);
      if (random.below(3) === 0) before = now;
    }
  }
});

test("editing a line changes its row alone, and what the text does not say stays", () => {
  const now = with_(NEW, withAddress(NEW, "http://a/x?q=a+b&w=%FF&e#top"));
  assert.equal(textIn(now, "parameter"), "q: a b\nw: %FF\ne");
  const { address, query } = withText(now, "parameter", "q: a b\nw: 1\nmore: x y\ne");
  assert.equal(address, "http://a/x?q=a+b&w=1&more=x%20y&e#top");
  assert.deepEqual(query.map(({ id }) => id), [1, 2, 4, 3]);
  assert.equal(withText(now, "parameter", "v: a b\nw: %FF\ne").address, "http://a/x?v=a+b&w=%FF&e#top");
  assert.equal(withText(now, "parameter", "// q: a b\nw: %FF\ne:").address, "http://a/x?w=%FF&e=#top");

  // Typing a line over another one, letter by letter, leaves the other as it was written.
  let typed = now;
  for (const text of ["pq: a b", "p: 1q: a b", "p: 1\nq: a b"]) typed = with_(typed, withText(typed, "parameter", `${text}\nw: %FF\ne`, now));
  assert.equal(typed.address, "http://a/x?p=1&q=a+b&w=%FF&e#top");
  assert.equal(new Set(typed.query.map(({ id }) => id)).size, 4, "two rows with one id");

  // A file that is a value for a while is the same file afterwards.
  const file = with_(NEW, withPart(NEW, NEW.nextRow, { name: "photo", isFile: true, file: "a.png", value: "kept" }));
  assert.equal(withText(file, "part", "photo: < b.png").body.parts[0].value, "kept");
});

test("a row is moved as far as it can go, and the address follows", () => {
  let now = with_(NEW, withAddress(NEW, "http://a?s=1&s=2&s=3"));
  now = with_(now, withParameter(now, 2, { enabled: false }));
  const order = (change) => change.query.map(({ value }) => value).join("");
  const first = withRowMoved(now, "parameter", 3, 0);
  assert.equal(order(first), "312");
  assert.equal(first.address, "http://a?s=3&s=1");
  assert.equal(order(withRowMoved(now, "parameter", 1, 1)), "213");
  assert.equal(order(withRowMoved(now, "parameter", 1, 9)), "231");
  assert.equal(order(withRowMoved(now, "parameter", 3, -1)), "312");
  assert.deepEqual(withRowMoved(now, "parameter", 99, 0), {});
});

test("several files of a field are a row each, one below the other", () => {
  let now = with_(NEW, withPart(NEW, 1, { name: "photo", contentType: "image/png", value: "x" }));
  now = with_(now, withPart(now, 2, { name: "title", value: "Me" }));
  now = with_(now, withPartFiles(now, 1, ["a.png", "b.png", "c.png"]));
  assert.equal(textIn(now, "part"), ["photo: < a.png", "photo: < b.png", "photo: < c.png", "title: Me"].join("\n").replaceAll(".png", ".png\n;type=image/png"));
  assert.equal(new Set(now.body.parts.map(({ id }) => id)).size, 4, "two rows with one id");
  // In the blank row, and with none chosen.
  assert.equal(withPartFiles(now, now.nextRow, ["d.png"]).body.parts.length, 5);
  assert.deepEqual(withPartFiles(now, 1, []), {});
});
