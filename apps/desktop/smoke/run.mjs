// The smoke test: the real app, built with its page inside (`npm run smoke:build`), driven as a
// person would, on Windows (WebView2 over CDP) and Linux (WebKitGTK over WebDriver). It checks
// what no unit test sees: that the window starts, that the page and the commands agree, and that
// a setting reaches the file and comes back.
//
// It never touches the person's own folder: the app gets a temporary `SPELAION_USER_DIR` and
// WebView2 profile. Screenshots and the log are left in `smoke/out`.
//
//   npm run smoke
//   SMOKE_APP             the built app (default: target/debug/spelaionapi-desktop[.exe])
//   SMOKE_CDP_PORT        WebView2's debugging port, as at the build (default 9565)
//   SMOKE_TAURI_DRIVER    tauri-driver (default: on PATH)
//   SMOKE_NATIVE_DRIVER   WebKitWebDriver, when it is not on PATH
//   SMOKE_WEBDRIVER_PORT  the port tauri-driver listens on (default 4454), and the next one
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { cdp, webdriver } from "./drivers.mjs";
import { Page } from "./page.mjs";
import { LINES, NEEDLE, serve } from "./server.mjs";

const windows = process.platform === "win32";
const root = resolve(import.meta.dirname, "../../..");
const app = process.env.SMOKE_APP ?? join(root, "target", "debug", windows ? "spelaionapi-desktop.exe" : "spelaionapi-desktop");
const out = join(import.meta.dirname, "out");
mkdirSync(out, { recursive: true });
const logFile = join(out, "smoke.log");
writeFileSync(logFile, "");
const started = Date.now();
const log = (line) => {
  const text = `${((Date.now() - started) / 1000).toFixed(1).padStart(6)}s ${String(line).trimEnd()}`;
  console.log(text);
  appendFileSync(logFile, `${text}\n`);
};

if (!existsSync(app)) {
  console.error(`${app} is not there: run "npm run smoke:build" first.`);
  process.exit(2);
}

const texts = { en: JSON.parse(readFileSync(join(import.meta.dirname, "../src/locales/en/shell.json"), "utf8")) };

const top = mkdtempSync(join(tmpdir(), "spelaionapi-smoke-"));
const personal = join(top, "personal");
const settingsFile = join(personal, "api", "settings.toml");
// English and the light theme whatever this machine's are, with a comment of the person's that
// and a shortcut of a command this version does not have: both must survive every save.
mkdirSync(join(personal, "api"), { recursive: true });
writeFileSync(settingsFile, '# kept by the smoke test\nschema_version = 1\n\n[appearance]\nlanguage = "en"\ntheme = "light"\n\n[shortcuts]\nsend_request = "Ctrl+J"\n');

// Where the app puts a body that is too big for its memory.
const temporary = join(top, "temporary");
mkdirSync(temporary);
const server = await serve();

async function start() {
  const env = { ...process.env, TMP: temporary, TEMP: temporary, TMPDIR: temporary, SPELAION_USER_DIR: personal, WEBVIEW2_USER_DATA_FOLDER: join(top, "webview") };
  const driver = windows
    ? await cdp({ app, env, port: Number(process.env.SMOKE_CDP_PORT ?? 9565), log })
    : await webdriver({
        app,
        env,
        port: Number(process.env.SMOKE_WEBDRIVER_PORT ?? 4454),
        tauriDriver: process.env.SMOKE_TAURI_DRIVER ?? "tauri-driver",
        nativeDriver: process.env.SMOKE_NATIVE_DRIVER,
        log,
      });
  log(`driving ${driver.name}`);
  return { driver, page: new Page(driver, log, out) };
}

function expect(condition, what) {
  if (!condition) throw new Error(what);
}

/** Waits until the settings file holds every one of `lines`. */
async function saved(...lines) {
  for (const deadline = Date.now() + 10_000; ; await sleep(100)) {
    const text = readFileSync(settingsFile, "utf8");
    if (lines.every((line) => text.includes(line))) {
      expect(text.startsWith("# kept by the smoke test\n"), `a save lost the person's comment:\n${text}`);
      return;
    }
    if (Date.now() > deadline) throw new Error(`${settingsFile} never held ${lines.join(", ")}:\n${text}`);
  }
}

/** Waits until the app has ended. */
async function ends(ms) {
  for (const deadline = Date.now() + ms; !(await driver.ended()); await sleep(200)) expect(Date.now() < deadline, "the app did not end");
}

const attribute = (selector, name) => `document.querySelector(${JSON.stringify(selector)})?.getAttribute(${JSON.stringify(name)})`;

let { driver, page } = await start();

const steps = [
  [
    "the window opens on the welcome screen",
    async () => {
      await page.waitFor("the welcome screen", `document.querySelector('.welcome h2')?.textContent === 'SpelaionAPI'`);
      await page.waitFor("the light theme", `document.documentElement.dataset.theme === 'light'`);
      for (const region of [".title-bar", ".activity-bar", "aside.sidebar"]) await page.waitFor(region, `document.querySelector('${region}')?.getClientRects().length > 0`);
      await page.accessible("the welcome screen");
      await page.shot("01-welcome-light");
    },
  ],
  [
    "the side panel hides and comes back",
    async () => {
      await page.press("B", { ctrl: true });
      await page.waitFor("the side panel hidden", `!document.querySelector('aside.sidebar')`);
      await page.clickButton("Requests", { label: true });
      await page.waitFor("the side panel shown", `document.querySelector('aside.sidebar')`);
    },
  ],
  [
    "a request is written in a tab, and a second one opens beside it",
    async () => {
      await page.press("T", { ctrl: true });
      await page.waitForTabs(["New request 1*"]);
      await page.waitFor("the focus in the editor", `document.activeElement?.matches('.cm-content')`);
      await page.write('{"name": "ana", "age": 42}');
      await page.waitForEditor('{"name": "ana", "age": 42}');
      await page.waitFor("the JSON colored", `document.querySelector('.code-name') && document.querySelector('.code-string') && document.querySelector('.code-literal')`);
      await page.accessible("a request in the light theme");
      await page.shot("02-request-light");
    },
  ],
  [
    "a request is sent once, and its answer is shown",
    async () => {
      const method = await page.inFront(".request-method");
      await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(method)});
        Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(e, 'POST');
        e.dispatchEvent(new Event('change', { bubbles: true })); })()`);
      await page.sendTo(`${server.address}/{{user}}`);
      await page.waitFor("a variable refused", `document.querySelector('.request-refused')?.textContent.includes('“user” is a variable')`);
      await page.accessible("a request that cannot be sent");
      await page.sendTo(`${server.address}/echo`);
      await page.waitForAnswer("200 OK");
      const shown = await page.waitFor("the answer's rows", `[...document.querySelectorAll('.body-text')].map((row) => row.textContent).join('\\n')`);
      const echoed = JSON.parse(shown);
      expect(echoed.method === "POST" && echoed.type === "application/json" && echoed.body === '{"name": "ana", "age": 42}', `the server got ${shown}`);
      expect(server.asked("/echo") === 1, `the server was asked ${server.asked("/echo")} times`);
      await page.searchFor("NAME");
      await page.waitFor("the match marked", `document.querySelector('.body-mark')?.textContent === 'name'`);
      await page.accessible("an answer in the light theme");
      await page.shot("11-answer-light");
      await page.sendTo("http://127.0.0.1:1/");
      await page.waitForAnswer("No response");
      await page.waitFor("why, and that nothing arrived", `document.querySelector('.answer-problem')?.textContent.includes('port 1. The server did not receive the request.')`);
      await page.accessible("a request with no answer");
      await page.shot("12-no-answer-light");
      await page.clickButton("New request", { label: true });
      await page.waitForTabs(["New request 1", "New request 2*"]);
    },
  ],
  [
    "the focus leaves the editor by the keyboard and comes back",
    async () => {
      await page.waitFor("the focus in the editor", `document.activeElement?.matches('.cm-content')`);
      await page.press("F6", { ctrl: true });
      await page.waitFor("the focus in the title bar", `document.activeElement?.closest('.title-bar')`);
      await page.press("F6", { ctrl: true, shift: true });
      await page.waitFor("the focus back in the editor", `document.activeElement?.matches('.cm-content')`);
    },
  ],
  [
    "the palette runs a command by the keyboard",
    async () => {
      await page.press("P", { ctrl: true, shift: true });
      await page.waitForDialog("Commands");
      await page.accessible("the palette");
      await page.shot("03-palette-light");
      const chosen = "[...document.querySelectorAll('dialog[open] [role=option]')].findIndex((o) => o.classList.contains('palette-item-selected'))";
      await driver.evaluate("document.querySelectorAll('dialog[open] [role=option]')[4].dispatchEvent(new MouseEvent('mousemove', { bubbles: true }))");
      await sleep(100);
      expect((await driver.evaluate(chosen)) === 0, "a pointer that did not move chose a command");
      const field = await page.mark("the palette's field", `document.querySelector('dialog[open] input')`);
      await driver.typeInto(field, "previous tab");
      await page.waitFor("one command found", `document.querySelectorAll('dialog[open] [role=option]').length === 1`);
      await page.press("Enter");
      await page.waitForNoDialog();
      await page.waitForTabs(["New request 1*", "New request 2"]);
      await page.waitForEditor('{"name": "ana", "age": 42}');
    },
  ],
  [
    "Settings changes the theme and the editor at once, and says what it cannot take",
    async () => {
      await page.clickButton("Settings", { label: true });
      await page.waitForDialog("Appearance");
      await page.accessible("Settings in the light theme");
      await page.clickButton("Dark");
      await page.waitFor("the dark theme", `document.documentElement.dataset.theme === 'dark'`);
      await saved('theme = "dark"');
      await page.accessible("Settings in the dark theme");
      await page.shot("04-settings-dark");
      await page.clickButton("Editor");
      await page.fill("Font size, in pixels", "99");
      await page.press("Enter");
      await page.waitForDialog("A whole number from 8 to 32.");
      await page.fill("Font size, in pixels", "16");
      await page.press("Enter");
      await saved("font_size = 16");
      await page.waitFor("the editor's letters at 16px", `getComputedStyle(document.querySelector('.tab-panel:not([hidden]) .cm-editor')).fontSize === '16px'`);
      await page.clickButton("Shortcuts");
      await page.accessible("the shortcuts in the dark theme");
      await page.shot("05-shortcuts-dark");
    },
  ],
  [
    "a change keeps what the person wrote in the file with the app open",
    async () => {
      const text = readFileSync(settingsFile, "utf8");
      writeFileSync(settingsFile, text.replace("font_size = 16", "font_size = 18"));
      await page.clickButton("Editor");
      const wrap = await page.field(texts.en.settings.editorWordWrap);
      await driver.evaluate(`document.querySelector(${JSON.stringify(wrap)}).click()`);
      await saved("word_wrap = true", "font_size = 18", 'send_request = "Ctrl+J"');
      await page.waitFor("the size written by hand", `document.querySelector('dialog[open] .input-number')?.value === '18'`);
      await page.press("Escape");
      await page.waitForNoDialog();
    },
  ],
  [
    "a command can have F5, which reloads a page",
    async () => {
      await page.clickButton("Settings", { label: true });
      await page.clickButton("Shortcuts");
      await page.clickButton(texts.en.shortcuts.changeOf.replace("{{command}}", "New request"), { label: true });
      await page.waitFor("the keys awaited", `document.activeElement?.matches('.shortcut-capture')`);
      await page.press("F5");
      await saved('new_request = "F5"', 'send_request = "Ctrl+J"');
      await page.press("Escape");
      await page.waitForNoDialog();
      await page.press("F5");
      await page.waitForTabs(["New request 1", "New request 2", "New request 3*"]);
      await page.clickButton("Close New request 3", { label: true });
      await page.waitForTabs(["New request 1", "New request 2*"]);
      await page.clickButton("New request 1");
    },
  ],
  [
    "with a dialog open the title bar still works, and nothing else does",
    async () => {
      await page.clickButton("Settings", { label: true });
      await page.waitForDialog("Appearance");
      // What a person's click lands on: a script's own click would reach an inert button too.
      const under = (selector) =>
        `(() => { const b = document.querySelector('${selector}').getBoundingClientRect(); return !!document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)?.closest('${selector}'); })()`;
      expect(await driver.evaluate(under(".window-control-close")), "the window's close is blocked");
      for (const selector of [".title-bar-search", "[data-item=requests]", ".tab-close"]) expect(!(await driver.evaluate(under(selector))), `${selector} is not blocked`);
      await driver.evaluate("document.querySelector('.window-control-close').focus()");
      await page.press("Escape");
      await page.waitForNoDialog();
      await page.clickButton("Settings", { label: true });
      await page.waitForDialog("Appearance");
      await driver.evaluate("document.querySelector('.window-control-close').click()");
      await page.waitForDialog(texts.en.discard.confirm);
      await page.press("Escape");
      await page.waitForNoDialog();
      await page.clickButton("Settings", { label: true });
      await page.waitForDialog("Appearance");
    },
  ],
  [
    "the side panel goes to the right and back, and the regions keep their sizes",
    async () => {
      // The regions in the order they are seen, under the title bar, with the width of the fixed ones.
      const regions = `(() => {
        const box = (selector) => document.querySelector(selector)?.getBoundingClientRect();
        const bar = box('.title-bar');
        const seen = [['activity', box('.activity-bar')], ['panel', box('.sidebar')], ['main', box('.main')]].filter(([, b]) => b && b.width > 0);
        const placed = bar.top === 0 && bar.width === innerWidth && seen.every(([, b]) => Math.abs(b.top - bar.bottom) < 1);
        return (placed ? '' : 'misplaced ') + seen.sort(([, a], [, b]) => a.left - b.left).map(([name, b]) => name === 'main' ? name : name + ' ' + Math.round(b.width)).join(', ');
      })()`;
      const arranged = (expected) => page.waitFor(`the regions as: ${expected}`, `${regions} === '${expected}'`, 5_000);
      await arranged("activity 48, panel 280, main");
      await page.clickButton(texts.en.settings.sidebarRight);
      await arranged("main, panel 280, activity 48");
      await saved('sidebar = "right"');
      await page.press("Escape");
      await page.waitForNoDialog();
      await page.shot("10-panel-right");
      await page.press("B", { ctrl: true });
      await arranged("main, activity 48");
      await page.press("B", { ctrl: true });
      await arranged("main, panel 280, activity 48");
      await page.clickButton("Settings", { label: true });
      await page.waitForDialog("Appearance");
      await page.clickButton(texts.en.settings.sidebarLeft);
      await arranged("activity 48, panel 280, main");
    },
  ],
  [
    "Spanish replaces English everywhere, the editor's own texts too",
    async () => {
      await page.clickButton("Appearance");
      await page.select("Language", "es");
      await page.waitForDialog("Apariencia");
      await saved('language = "es"');
      await page.clickButton("Cerrar los ajustes", { label: true });
      await page.waitForNoDialog();
      await page.waitForTabs(["Petición nueva 1*", "Petición nueva 2"]);
      await page.waitForEditor('{"name": "ana", "age": 42}');
      expect((await driver.evaluate("document.documentElement.lang")) === "es", "the page does not say it is in Spanish");
      const editor = await page.mark("the editor", `document.querySelector('.tab-panel:not([hidden]) .cm-content')`);
      await driver.pressKey(editor, "F", { ctrl: true });
      await page.waitFor("the search in Spanish", `document.querySelector('.cm-search input[name=search]')?.placeholder === 'Buscar'`);
      await page.accessible("a request with its search, in the dark theme");
      await page.shot("06-request-dark-spanish");
      await page.press("Escape");
    },
  ],
  [
    "closing a tab asks before it loses what is written",
    async () => {
      await page.clickButton("Cerrar Petición nueva 2", { label: true });
      await page.waitForTabs(["Petición nueva 1*"]);
      await page.clickButton("Cerrar Petición nueva 1", { label: true });
      await page.waitForDialog("Se perderá lo escrito en «Petición nueva 1».");
      await page.accessible("the question before closing");
      await page.clickButton("Mantener abierto");
      await page.waitForNoDialog();
      await page.waitForTabs(["Petición nueva 1*"]);
    },
  ],
  [
    "closing the window asks too, and then the app ends",
    async () => {
      await page.clickButton("Cerrar", { label: true });
      await page.waitForDialog("Se perderá lo escrito en «Petición nueva 1».");
      // The answer closes the window under the call that gave it, which may then never return.
      await Promise.race([page.clickButton("Cerrar y perderlo").catch(() => {}), sleep(5_000)]);
      await ends(15_000);
      await driver.quit();
    },
  ],
  [
    "the settings come back when the app starts again",
    async () => {
      ({ driver, page } = await start());
      await page.waitFor("the welcome screen in Spanish", `document.querySelector('.welcome-text')?.textContent.startsWith('Un cliente HTTP')`);
      await page.waitFor("the dark theme", `document.documentElement.dataset.theme === 'dark'`);
      expect((await driver.evaluate(attribute("[data-item=requests]", "aria-label"))) === "Peticiones", "the activity bar is not in Spanish");
      await page.accessible("the welcome screen in the dark theme");
      await page.shot("07-welcome-dark-spanish");
    },
  ],
  [
    "an answer of 100 MB opens, scrolls and is searched, and the window goes on",
    async () => {
      // The page answers every question at once, all the while: it is never busy for long.
      const evaluate = driver.evaluate;
      let slowest = 0;
      driver.evaluate = async (expression) => {
        const from = performance.now();
        const value = await evaluate.call(driver, expression);
        slowest = Math.max(slowest, performance.now() - from);
        return value;
      };
      const lines = `[...document.querySelectorAll('.body-line')].map((line) => Number(line.textContent))`;
      const whole = `[...document.querySelectorAll('.body-row')].every((row) => row.textContent.includes('"id"'))`;
      const at = (what, first) => page.waitFor(what, `${lines}[0] === ${first} && ${whole}`);
      const timed = async (what, run) => {
        const from = performance.now();
        await run();
        log(`${what}: ${Math.round(performance.now() - from)} ms`);
      };
      await page.press("F5");
      await page.waitForTabs(["Petición nueva 1*"]);
      await timed("opened", async () => {
        await page.sendTo(`${server.address}/big`);
        await page.waitForAnswer("200 OK");
        await at("the first rows", 1);
      });
      await page.waitFor("its size", `/1\\d\\d(,\\d)?\\sMB/.test(document.querySelector('.answer-detail').textContent)`);
      const view = await page.inFront(".body-view");
      await driver.pressKey(view, "End");
      await page.waitFor("the last row", `${lines}.at(-1) === ${LINES} && ${whole}`);
      expect((await driver.evaluate(`document.querySelectorAll('.body-row').length`)) < 100, "rows out of sight are in the page");
      await driver.evaluate(`(() => { const view = document.querySelector('.body-view'); view.scrollTop = view.scrollHeight / 2; })()`);
      const middle = await page.waitFor("rows in the middle", `Math.abs(${lines}[0] - ${LINES / 2}) < 2000 && ${whole} && ${lines}[0]`);
      // A turn of the wheel moves by rows, however long the body is.
      await driver.evaluate(`(() => { const view = document.querySelector('.body-view'); view.dispatchEvent(new WheelEvent('wheel', { deltaY: 10, deltaMode: 1, cancelable: true })); })()`);
      await at("ten rows further", middle + 10);
      await driver.pressKey(view, "Home");
      await at("the first rows again", 1);
      await timed("searched to the last line", async () => {
        await page.searchFor(NEEDLE);
        await page.waitFor("the match in the last row", `document.querySelector('.body-mark')?.textContent === ${JSON.stringify(NEEDLE)} && ${lines}.at(-1) === ${LINES}`);
      });
      await timed("searched for what is not there", async () => {
        await page.searchFor("nobody wrote this");
        await page.waitFor("that it is not there", `document.querySelector('.body-search-outcome').textContent === 'No está'`);
      });
      await page.searchFor("user 777777", { shift: true });
      await page.waitFor("a match found backwards", `document.querySelector('.body-mark')?.closest('.body-row').textContent.includes('"id": 0777777')`);
      driver.evaluate = evaluate;
      log(`the page took ${Math.round(slowest)} ms at the most to answer`);
      expect(slowest < 1_000, `the page was busy for ${Math.round(slowest)} ms`);
      await page.accessible("a big answer in the dark theme");
      await page.shot("13-big-answer-dark-spanish");
      // Its file goes away with its tab. Only Windows shows that there is one.
      const files = () => readdirSync(temporary).filter((name) => name.startsWith(".tmp"));
      if (windows) expect(files().length === 1, `the body's file: ${files().join(", ") || "none"}`);
      await page.sendTo(`${server.address}/endless`);
      await page.waitForAnswer("Descargando");
      await page.clickButton("Cancelar");
      await page.waitForAnswer("Cancelada");
      for (const deadline = Date.now() + 5_000; server.cut() === 0; await sleep(50)) expect(Date.now() < deadline, "the server was not told that nobody waits");
      expect(files().length === 0, `the earlier body's file is still there: ${files().join(", ")}`);
      expect(server.asked("/big") === 1 && server.asked("/endless") === 1, "a request was sent twice");
      await page.clickButton("Cerrar Petición nueva 1", { label: true });
      await page.waitForDialog("Se perderá lo escrito en «Petición nueva 1».");
      await page.clickButton("Cerrar y perderlo");
      await page.waitForNoDialog();
    },
  ],
  [
    "the tab in front is in sight, however many there are",
    async () => {
      const inSight = `(() => { const t = document.querySelector('.tab[data-active=true]').getBoundingClientRect(), s = document.querySelector('.tab-strip').getBoundingClientRect(); return t.left >= s.left && t.right <= s.right; })()`;
      for (let count = 1; count <= 15; count += 1) {
        await page.press("F5");
        await page.waitFor(`${count} tabs`, `document.querySelectorAll('[role=tab][id^=tab-]').length === ${count}`);
      }
      await page.waitFor("the new tab in sight", inSight);
      await driver.evaluate("document.querySelector('.tab-strip').scrollTo({ left: 0 })");
      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), "pestaña anterior");
      await page.press("Enter");
      await page.waitForNoDialog();
      await page.waitFor("the previous tab in front and in sight", `document.querySelector('.tab[data-active=true]').textContent.includes('14') && ${inSight}`);
      await page.shot("08-many-tabs");
    },
  ],
  [
    "a page that fails says so, and its window can be closed",
    async () => {
      // Drawing the tabs throws from now on, whatever is drawn next.
      await driver.evaluate(`(() => { const find = Array.prototype.find; Array.prototype.find = function (...args) { if (this[0]?.body !== undefined && this[0]?.number !== undefined) throw new Error("broken by the smoke test"); return find.apply(this, args); }; })()`);
      await page.press("B", { ctrl: true });
      await page.waitFor("the page saying it failed", `document.querySelector('.crashed')?.textContent.includes('ha dejado de funcionar')`);
      await page.accessible("the page that failed");
      await page.shot("09-failed");
      await Promise.race([page.clickButton("Cerrar SpelaionAPI").catch(() => {}), sleep(5_000)]);
      await ends(5_000);
      await driver.quit();
      ({ driver, page } = await start());
      await page.waitFor("the welcome screen", "document.querySelector('.welcome')");
    },
  ],
  [
    "a page that no longer answers does not hold its window",
    async () => {
      if (!driver.askToClose) {
        log("NOT TESTED here: this driver cannot close a window from outside the page");
        return;
      }
      // Busy for ever: it hears nothing. Only the system can close its window then.
      await driver.evaluate("(() => { setTimeout(() => { for (;;); }, 100); })()");
      await sleep(500);
      driver.askToClose();
      await sleep(2_000);
      expect(!(await driver.ended()), "the window did not wait for its page");
      await ends(10_000);
    },
  ],
];

let failed = null;
for (const [name, run] of steps) {
  log(`── ${name}`);
  try {
    await run();
  } catch (error) {
    failed = error;
    log(`FAILED: ${name}: ${error.stack ?? error}`);
    await page.shot("failure").catch((e) => log(`no screenshot: ${e.message}`));
    break;
  }
}
await driver.quit().catch(() => {});
server.close();
// WebView2 lets go of its profile a moment after the app ends.
for (const deadline = Date.now() + 15_000; ; await sleep(500)) {
  try {
    rmSync(top, { recursive: true, force: true });
    break;
  } catch (error) {
    if (Date.now() < deadline) continue;
    log(`${top} was not removed: ${error.message}`);
    break;
  }
}
log(failed ? "the smoke test failed" : `every step passed (${steps.length})`);
process.exit(failed ? 1 : 0);
