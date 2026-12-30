// The smoke test shows nothing on the computer it runs on and takes no focus, and two copies of it
// run at once: what its build is given on Windows, and that the app people get has none of it.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openedPort, portFile, showsWindow, testWindows } from "../smoke/offscreen.mjs";

const inTauri = (file) => JSON.parse(readFileSync(join(import.meta.dirname, "../src-tauri", file), "utf8"));
const published = inTauri("tauri.conf.json").app.windows;
const argsOf = (window) => window.additionalBrowserArgs.split(" ");

test("the smoke build's windows are never shown nor take the focus, and are otherwise the app's", () => {
  const windows = testWindows(published, {});
  assert.equal(windows.length, published.length);
  for (const [i, { visible, focus, focusable, additionalBrowserArgs, ...rest }] of windows.entries()) {
    assert.deepEqual({ visible, focus, focusable }, { visible: false, focus: false, focusable: false });
    assert.deepEqual(rest, published[i]);
  }
});

test("only who asks to watch it sees the windows", () => {
  for (const said of [undefined, "", "0", "true"]) assert.equal(showsWindow({ SMOKE_SHOW_WINDOW: said }), false, `${said}`);
  const env = { SMOKE_SHOW_WINDOW: "1" };
  assert.equal(showsWindow(env), true);
  for (const [i, { additionalBrowserArgs, ...rest }] of testWindows(published, env).entries()) assert.deepEqual(rest, published[i]);
});

test("a window that is not shown is drawn all the same", () => {
  for (const window of testWindows(published, {})) {
    // Chromium takes only the last list of a command line: Tauri's own features go in it too.
    const [features, ...others] = argsOf(window).filter((arg) => arg.startsWith("--disable-features="));
    assert.deepEqual(others, []);
    for (const feature of ["msSmartScreenProtection", "CalculateNativeWinOcclusion"]) assert.ok(features.includes(feature), feature);
    for (const arg of ["--disable-backgrounding-occluded-windows", "--disable-renderer-backgrounding", "--disable-background-timer-throttling"]) assert.ok(argsOf(window).includes(arg), arg);
  }
});

test("each copy that runs has a debugging port of its own, which WebView2 chooses and writes in its profile", () => {
  for (const env of [{}, { SMOKE_SHOW_WINDOW: "1" }]) {
    for (const window of testWindows(published, env)) assert.ok(argsOf(window).includes("--remote-debugging-port=0"));
  }
  const profile = mkdtempSync(join(tmpdir(), "spelaionapi-port-"));
  try {
    assert.equal(openedPort(profile), null);
    mkdirSync(join(portFile(profile), ".."), { recursive: true });
    // Not all of it is written yet.
    for (const half of ["", "54"]) {
      writeFileSync(portFile(profile), half);
      assert.equal(openedPort(profile), null, half);
    }
    writeFileSync(portFile(profile), "54321\n/devtools/browser/0b1c");
    assert.equal(openedPort(profile), 54321);
  } finally {
    rmSync(profile, { recursive: true });
  }
});

test("the app that is published has its window on the screen and no debugging port", () => {
  const updates = inTauri("tauri.update.conf.json");
  assert.equal(updates.app?.windows, undefined);
  for (const window of published) {
    for (const key of ["visible", "focus", "focusable", "skipTaskbar", "x", "y", "additionalBrowserArgs"]) assert.equal(window[key], undefined, key);
  }
});
