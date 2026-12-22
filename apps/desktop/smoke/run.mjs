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
//   SMOKE_WEBDRIVER_PORT  the port tauri-driver listens on (default 4454)
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { cdp, webdriver } from "./drivers.mjs";
import { Page } from "./page.mjs";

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

const top = mkdtempSync(join(tmpdir(), "spelaionapi-smoke-"));
const personal = join(top, "personal");
const settingsFile = join(personal, "api", "settings.toml");
// English and the light theme whatever this machine's are, with a comment of the person's that
// must survive every save.
mkdirSync(join(personal, "api"), { recursive: true });
writeFileSync(settingsFile, '# kept by the smoke test\nschema_version = 1\n\n[appearance]\nlanguage = "en"\ntheme = "light"\n');

async function start() {
  const env = { ...process.env, SPELAION_USER_DIR: personal, WEBVIEW2_USER_DATA_FOLDER: join(top, "webview") };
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
      for (const deadline = Date.now() + 15_000; !(await driver.ended()); await sleep(200)) {
        expect(Date.now() < deadline, "the app did not end");
      }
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
