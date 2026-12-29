// The history by days. The clock is one that changes its hour, whatever this computer's is.
import assert from "node:assert/strict";
import { test } from "node:test";

process.env.TZ = "Europe/Madrid";
const { byDay } = await import("../src/historyDays.ts");
const { dayText, hourText } = await import("../src/amounts.ts");

const at = (text) => new Date(text).getTime();
const days = (sends, now) => byDay(sends.map((text, id) => ({ id, at: at(text) })), at(now)).map(({ day, sends }) => [day.kind, sends.map(({ id }) => id)]);

test("each send is under its day, by this computer's clock", () => {
  const sends = ["2026-03-10T00:00:00", "2026-03-09T23:59:59.999", "2026-03-09T00:00:00", "2026-03-08T23:59:00", "2026-03-08T10:00:00", "2025-03-10T10:00:00"];
  assert.deepEqual(days(sends, "2026-03-10T09:00:00"), [
    ["today", [0]],
    ["yesterday", [1, 2]],
    ["before", [3, 4]],
    ["before", [5]],
  ]);
  assert.deepEqual(days([], "2026-03-10T09:00:00"), []);
});

test("a day that has 23 hours, or 25, is a day", () => {
  assert.deepEqual(days(["2026-03-29T00:30:00", "2026-03-28T00:10:00"], "2026-03-30T00:05:00"), [["yesterday", [0]], ["before", [1]]]);
  assert.deepEqual(days(["2026-10-25T00:30:00", "2026-10-24T23:50:00"], "2026-10-26T23:55:00"), [["yesterday", [0]], ["before", [1]]]);
  assert.deepEqual(days(["2025-12-31T23:00:00"], "2026-01-01T01:00:00"), [["yesterday", [0]]]);
});

test("a clock that was put back does not mix two days", () => {
  assert.deepEqual(days(["2026-03-09T10:00:00", "2026-03-10T10:00:00", "2026-03-09T09:00:00"], "2026-03-10T11:00:00"), [["yesterday", [0]], ["today", [1]], ["yesterday", [2]]]);
});

test("a day is the same one when something is sent or deleted in it", () => {
  const now = at("2026-03-10T11:00:00");
  const keys = (...sends) => byDay(sends.map((text) => ({ at: at(text) })), now).map(({ key }) => key);
  const [today, yesterday] = keys("2026-03-10T10:00:00", "2026-03-09T10:00:00");
  assert.deepEqual(keys("2026-03-10T10:59:00", "2026-03-10T10:00:00", "2026-03-09T09:00:00"), [today, yesterday]);
  const twice = keys("2026-03-10T10:00:00", "2026-03-09T10:00:00", "2026-03-10T09:00:00");
  assert.equal(new Set(twice).size, 3);
});

test("a day says its year only when it is another", () => {
  const now = at("2026-03-10T09:00:00");
  assert.equal(dayText(at("2026-03-02T09:00:00"), now, "en"), "Monday, March 2");
  assert.equal(dayText(at("2025-12-31T09:00:00"), now, "es"), "miércoles, 31 de diciembre de 2025");
  assert.match(hourText(at("2026-03-02T09:05:07"), "es"), /^9:05:07$/);
});
