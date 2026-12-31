// The settings' logic that needs no window (src/settings.ts, src/theme.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { hasFont, quoted } from "../src/codeFont.ts";
import { fieldOf, followSettings, hostsOf, isAtItsControl, SETTINGS_CATEGORIES, wholeNumber } from "../src/settings.ts";

// theme.ts reads the system's scheme when it loads: Node has no window.
globalThis.window = { matchMedia: () => ({ matches: false, addEventListener() {} }) };
const { themeFor } = await import("../src/theme.ts");

test("a refused setting is shown at its control", () => {
  assert.equal(fieldOf("editor.font_size"), "editorFontSize");
  assert.equal(fieldOf("editor.font"), "editorFont");
  assert.equal(fieldOf("appearance.interface_size"), "interfaceSize");
  assert.equal(fieldOf("response.size_beside"), "responseSizeBeside");
  assert.equal(fieldOf("something.else"), null);
});

test("a refused setting is said once: at its control, or above any other page", () => {
  for (const place of ["proxy.host", "proxy.port", "proxy.user", "proxy.skip"]) {
    const field = fieldOf(place);
    assert.notEqual(field, null, place);
    assert.deepEqual(SETTINGS_CATEGORIES.filter((category) => isAtItsControl(category, field)), ["proxy"], place);
  }
  assert.equal(isAtItsControl("editor", "editorFontSize"), true);
  assert.equal(isAtItsControl("editor", null), false);
});

test("the hosts that go without a proxy are read as people write them", () => {
  assert.deepEqual(hostsOf("localhost\n *.corp \r\n\n10.0.0.0/8\n"), ["localhost", "*.corp", "10.0.0.0/8"]);
  assert.deepEqual(hostsOf("a.test, b.test;<local>"), ["a.test", "b.test", "<local>"]);
  assert.deepEqual(hostsOf(" \n"), []);
});

test("the name of a font never ends its quotes", () => {
  assert.equal(quoted("Fira Code"), '"Fira Code"');
  assert.equal(quoted('a"; color: red\\\n'), '"a; color: red"');
});

test("a font that this computer does not have is as wide as what takes its place", () => {
  const widths = { monospace: 10, serif: 7, "sans-serif": 8 };
  const width = (has) => (fonts) => (fonts.startsWith('"') && has !== null ? has : widths[fonts.split(", ").at(-1)]);
  assert.equal(hasFont("Missing", width(null)), false);
  assert.equal(hasFont("Fira Code", width(9)), true);
  // The one that is the system's own monospace.
  assert.equal(hasFont("Consolas", width(10)), true);
});

test("a typed number is a whole number inside its range", () => {
  assert.deepEqual(wholeNumber(" 14 ", 8, 32), { value: 14 });
  for (const text of ["7", "33", "", "1.5", "-1", "1e1", "12a"]) {
    assert.deepEqual(wholeNumber(text, 8, 32), { problem: { min: 8, max: 32 } }, text);
  }
});

test("the theme follows the system unless one is chosen", () => {
  assert.equal(themeFor("system", true), "dark");
  assert.equal(themeFor("system", false), "light");
  assert.equal(themeFor("light", true), "light");
  assert.equal(themeFor("dark", false), "dark");
});

// A window follows the settings saved last, whatever order the read's reply and the events
// reach it in: they travel apart (events are script run in the page, a command's reply comes
// back over the IPC protocol), so either can arrive first.
function following() {
  const applied = [];
  let heard;
  let registered;
  const listening = new Promise((resolve) => (registered = resolve));
  let answer;
  let reads = 0;
  const { refresh, stop } = followSettings(
    (onHeard) => {
      heard = onHeard;
      return listening.then(() => () => (heard = undefined));
    },
    () => {
      reads += 1;
      return new Promise((resolve) => (answer = resolve));
    },
    (now) => applied.push(now.settings.theme),
  );
  return {
    applied,
    refresh,
    stop,
    hear: (theme) => heard?.({ settings: { theme }, problem: null }),
    register: async () => {
      registered();
      await tick();
    },
    answer: async (theme) => {
      answer(theme === null ? null : { settings: { theme }, problem: null });
      await tick();
    },
    reads: () => reads,
  };
}
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

test("a window reads the settings again once it listens, and applies them", async () => {
  const window = following();
  assert.equal(window.reads(), 0, "it reads only once it listens");
  await window.register();
  assert.equal(window.reads(), 1);
  await window.answer("dark");
  assert.deepEqual(window.applied, ["dark"]);
});

test("a read answered after a save's event does not undo it", async () => {
  // The smoke step's failure on Windows: the read took the file before the save, and its
  // reply came after the event.
  const window = following();
  await window.register();
  window.hear("dark");
  await window.answer("light");
  assert.deepEqual(window.applied, ["dark"]);
});

test("an event heard before the read starts leaves the read applied, which is as new", async () => {
  const window = following();
  window.hear("dark");
  await window.register();
  await window.answer("dark");
  assert.deepEqual(window.applied, ["dark", "dark"]);
});

test("an event after the read's reply is applied over it", async () => {
  const window = following();
  await window.register();
  await window.answer("light");
  window.hear("dark");
  assert.deepEqual(window.applied, ["light", "dark"]);
});

test("a read that failed applies nothing, and a stopped window nothing more", async () => {
  const failed = following();
  await failed.register();
  await failed.answer(null);
  assert.deepEqual(failed.applied, []);

  const stopped = following();
  await stopped.register();
  stopped.stop();
  await stopped.answer("dark");
  stopped.hear("light");
  assert.deepEqual(stopped.applied, []);
});

test("reading them again applies what the person wrote in the file meanwhile", async () => {
  const window = following();
  await window.register();
  await window.answer("light");
  void window.refresh();
  await window.answer("dark");
  assert.deepEqual(window.applied, ["light", "dark"]);
});
