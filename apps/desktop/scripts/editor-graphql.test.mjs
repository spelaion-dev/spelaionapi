import assert from "node:assert/strict";
import { test } from "node:test";
import { graphql, graphqlParser } from "../src/editorGraphql.ts";

/** Each piece of `text` that has a color, with what it is. */
function pieces(text) {
  const found = [];
  graphql.parser.parse(text).iterate({
    enter: ({ name, from, to }) => {
      if (name !== "Document") found.push([name, text.slice(from, to)]);
    },
  });
  return found;
}

test("what is written in a GraphQL document is told apart", () => {
  assert.deepEqual(pieces('query A($id: ID! = "a \\" b") @live { x: order(id: $id, n: -1.5e3, ok: true, no: null) { on } }'), [
    ["tagName", "query"],
    ["attributeName", "$id"],
    ["string", '"a \\" b"'],
    ["attributeName", "@live"],
    ["propertyName", "x"],
    ["propertyName", "id"],
    ["attributeName", "$id"],
    ["propertyName", "n"],
    ["number", "-1.5e3"],
    ["propertyName", "ok"],
    ["bool", "true"],
    ["propertyName", "no"],
    ["null", "null"],
  ]);
  assert.deepEqual(pieces("{ ...F ... on Order { query } } # on\nfragment F on Order { a }"), [
    ["tagName", "on"],
    ["comment", "# on"],
    ["tagName", "fragment"],
    ["tagName", "on"],
  ]);
});

test("a text of several lines ends where it says", () => {
  const text = '{ a(b: """one\n mutation \\""" "two"\n""", c: 1) }';
  assert.deepEqual(
    pieces(text).filter(([name]) => name !== "string"),
    [
      ["propertyName", "b"],
      ["propertyName", "c"],
      ["number", "1"],
    ],
  );
});

test("a line goes in as far as the brackets that are open", () => {
  const indent = (depth, after, inText = false) => graphqlParser.indent({ depth, inText, afterDots: false }, after, { unit: 2 });
  assert.deepEqual([indent(0, "query"), indent(2, "a"), indent(2, "}"), indent(1, " ) {"), indent(0, "}"), indent(1, "a", true)], [0, 4, 2, 0, 0, null]);
});
