import assert from "node:assert/strict";
import { test } from "node:test";
import { cookiesWith, dateField, dateOf } from "../src/cookieForm.ts";

test("a date goes to its field and back, to the second", () => {
  const at = new Date(2027, 0, 5, 8, 1, 9).getTime();
  assert.equal(dateField(at), "2027-01-05T08:01:09");
  assert.equal(dateOf(dateField(at)), at);
  // A browser leaves the seconds out when there are none.
  assert.equal(dateOf("2027-01-05T08:01"), new Date(2027, 0, 5, 8, 1).getTime());
  assert.equal(dateField(null), "");
  assert.equal(dateOf(""), null);
});

test("a cookie is found by its name or by where it goes", () => {
  const all = [
    { name: "sid", domain: "api.test", path: "/v1" },
    { name: "Theme", domain: "shop.test", path: "/" },
  ];
  const found = (text) => cookiesWith(all, text).map(({ name }) => name);
  assert.deepEqual(found(" theme "), ["Theme"]);
  assert.deepEqual(found("API.test/v"), ["sid"]);
  assert.deepEqual(found(".test"), ["sid", "Theme"]);
  assert.deepEqual(found(""), ["sid", "Theme"]);
  assert.deepEqual(found("other"), []);
});
