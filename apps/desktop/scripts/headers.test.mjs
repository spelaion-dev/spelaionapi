// What is offered while a header is written (`src/headers.ts`).
import assert from "node:assert/strict";
import { test } from "node:test";
import { CONTENT_TYPES, HEADER_NAMES, valuesOf } from "../src/headers.ts";

test("no name is twice, and each can be a header's", () => {
  assert.equal(new Set(HEADER_NAMES.map((name) => name.toLowerCase())).size, HEADER_NAMES.length);
  for (const name of HEADER_NAMES) assert.match(name, /^[A-Za-z0-9-]+$/);
});

test("no header that the app writes itself is offered: the core refuses them", () => {
  for (const name of ["content-length", "transfer-encoding"]) assert.ok(!HEADER_NAMES.some((one) => one.toLowerCase() === name), name);
});

test("a header offers its usual values whatever its case, and another none", () => {
  for (const type of CONTENT_TYPES) assert.ok(valuesOf("content-type").includes(type), type);
  assert.deepEqual(valuesOf(" Content-Type "), valuesOf("Content-Type"));
  for (const name of ["", "X-Mine", "constructor", "__proto__"]) assert.deepEqual(valuesOf(name), []);
});
