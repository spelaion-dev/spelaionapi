// Where the cursor goes when a body is laid out, and what is marked where its JSON is wrong
// (`src/editorWrong.ts`).
import assert from "node:assert/strict";
import { test } from "node:test";
import { EditorState } from "@codemirror/state";
import { sameAt, wrongAt, wrongPlace } from "../src/editorWrong.ts";

test("the cursor stays at the same thing when only the space around it changes", () => {
  const text = '{"id":{{id}},"b":"one two"}';
  const made = '{\n  "id": {{id}},\n  "b": "one two"\n}';
  for (const thing of ["{{id}}", '"b"', "two"]) {
    const [before, after] = [text.indexOf(thing) + 1, made.indexOf(thing) + 1];
    assert.equal(sameAt(text, before, made), after, thing);
    assert.equal(sameAt(made, after, text), before, `${thing}, back`);
  }
  assert.equal(sameAt(text, 0, made), 0);
  assert.equal(sameAt(text, text.length, made), made.length);
});

const marked = (doc, at) => {
  const field = wrongPlace("said");
  const state = EditorState.create({ doc, extensions: field }).update({ effects: wrongAt.of(at) }).state;
  const found = [];
  state.field(field).between(0, doc.length, (from, to) => void found.push(doc.slice(from, to)));
  return found;
};

test("one thing is marked where it is wrong, and there is always something to see", () => {
  assert.deepEqual(marked("[01, 2]", 1), ["01"]);
  assert.deepEqual(marked('{"a": 1 "b": 2}', 8), ['"b"']);
  assert.deepEqual(marked('{"a": }', 6), ["}"]);
  assert.deepEqual(marked("[\u{1f600}]", 1), ["\u{1f600}"]);
  // At the end of the text, and of a line.
  assert.deepEqual(marked("[1", 2), ["1"]);
  assert.deepEqual(marked('["a\nb"]', 3), ["a"]);
  assert.deepEqual(marked("[1]", null), []);
  assert.deepEqual(marked("", 0), []);
});
