// What the app promises to take, and how it is read (scripts/budgets.mjs).
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { descendants, installersIn, LIMITS, missed, parentFromStat, pssBytes, READY_LINE, summarize } from "./budgets.mjs";

test("the app writes the line that is waited for", () => {
  const startup = readFileSync(new URL("../src-tauri/src/startup.rs", import.meta.url), "utf8");
  assert.ok(startup.includes(JSON.stringify(READY_LINE)));
});

test("the limits are the ones that are written", () => {
  const page = readFileSync(new URL("../../../docs/performance.md", import.meta.url), "utf8");
  const row = (what) => page.split("\n").find((line) => line.startsWith(`| ${what} |`))?.split("|").map((cell) => cell.trim());
  const [, , ...launch] = row("Until the window can be used");
  const [, , ...memory] = row("Memory with one window");
  const [, , ...installer] = row("An installer");
  assert.deepEqual(launch.slice(0, 2), [LIMITS.launchMs.Windows, LIMITS.launchMs.Linux].map((ms) => `${ms / 1000} s`));
  assert.deepEqual(memory.slice(0, 2), [LIMITS.memoryBytes.Windows, LIMITS.memoryBytes.Linux].map((bytes) => `${bytes / 1e6} MB`));
  assert.deepEqual(installer.slice(0, 1), [`${LIMITS.installerBytes / 1e6} MB`]);
});

test("the middle start is what counts", () => {
  assert.deepEqual(summarize([900, 700, 2_000]), { median: 900, min: 700, max: 2_000 });
  assert.equal(summarize([1, 2, 3, 4]).median, 2.5);
  assert.throws(() => summarize([]));
});

test("a process counts with every one below it, in whatever order they come", () => {
  assert.deepEqual([...descendants(10, [[13, 12], [12, 11], [11, 10], [20, 1], [21, 20]])].sort(), [10, 11, 12, 13]);
});

test("Linux says a process's parent and its memory", () => {
  assert.equal(parentFromStat("42 (a (odd) name) S 7 42 42 0"), 7);
  assert.equal(pssBytes("Rss:   900 kB\nPss:                 100 kB\nPss_Anon: 3 kB\n"), 102_400);
  assert.throws(() => pssBytes("Rss: 1 kB"));
});

test("what is over its limit is said, and an AppImage carries its web engine", () => {
  const launch = { system: "Windows", busyBefore: 0.01, busyAfter: 0.02, launchMs: { median: LIMITS.launchMs.Windows }, memoryBytes: { median: LIMITS.memoryBytes.Windows - 1 } };
  assert.equal(missed({ launch }).length, 1);
  assert.equal(missed({ launch: { ...launch, launchMs: { median: 1 }, memoryBytes: null } }).length, 0);
  assert.match(missed({ launch: { ...launch, launchMs: { median: 1 }, busyAfter: 0.5 } }).join(), /doing other things \(50 %/);
  const installers = [{ name: "a-setup.exe", bytes: LIMITS.installerBytes }, { name: "a.AppImage", bytes: 5 * LIMITS.installerBytes }];
  assert.deepEqual(missed({ installers }).length, 1);
});

test("the installers are found by what they are called", () => {
  const folder = mkdtempSync(join(tmpdir(), "spelaionapi-installers-"));
  try {
    for (const name of ["SpelaionAPI_0.1.0_x64-setup.exe", "notes.txt", "app.exe"]) writeFileSync(join(folder, name), "1234");
    assert.deepEqual(installersIn(folder), [{ name: "SpelaionAPI_0.1.0_x64-setup.exe", bytes: 4 }]);
  } finally {
    rmSync(folder, { recursive: true });
  }
});
