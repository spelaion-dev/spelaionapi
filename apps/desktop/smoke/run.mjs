// The smoke test: the real app, built with its page inside (`npm run smoke:build`), driven as a
// person would, on Windows (WebView2 over CDP) and Linux (WebKitGTK over WebDriver). It checks
// what no unit test sees: that the window starts, that the page and the commands agree, and that
// a setting reaches the file and comes back.
//
// It never touches the person's own folder: the app gets a temporary `SPELAION_USER_DIR` and
// WebView2 profile. Screenshots and the log are left in `smoke/out`. On Windows nothing is shown on
// the screen, unless the build was asked to (`offscreen.mjs`).
//
//   npm run smoke
//   SMOKE_APP             the built app (default: target/debug/spelaionapi-desktop[.exe])
//   SMOKE_TAURI_DRIVER    tauri-driver (default: on PATH)
//   SMOKE_NATIVE_DRIVER   WebKitWebDriver, when it is not on PATH
//   SMOKE_WEBDRIVER_PORT  the port tauri-driver listens on (default 4454), and the next one
import { appendFileSync, chmodSync, closeSync, existsSync, mkdirSync, mkdtempSync, openSync, readdirSync, readFileSync, rmSync, truncateSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { setTimeout as sleep } from "node:timers/promises";
import { cdp, programs, webdriver } from "./drivers.mjs";
import { Page } from "./page.mjs";
import { quickest } from "./rounds.mjs";
import { ELSEWHERE, EVENTS, forbidden, hostilePage, LINES, MANY, mute, NEEDLE, PICTURE, serve, proxyThatWants, proxyTo, WORDS } from "./server.mjs";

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

/** Keeps `file` from being deleted until what it gives is called. Elsewhere than on Windows it is
 *  `folder` that loses nothing. */
const keep = (file, folder = resolve(file, "..")) => {
  if (windows) {
    // libuv's `UV_FS_O_EXLOCK`: nobody else can open it.
    const held = openSync(file, 0x10000000);
    return () => closeSync(held);
  }
  chmodSync(folder, 0o555);
  return () => chmodSync(folder, 0o755);
};

if (!existsSync(app)) {
  console.error(`${app} is not there: run "npm run smoke:build" first.`);
  process.exit(2);
}

const textsIn = (locale) => JSON.parse(readFileSync(join(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8"));
const texts = { en: textsIn("en"), es: textsIn("es") };

const top = mkdtempSync(join(tmpdir(), "spelaionapi-smoke-"));
const personal = join(top, "personal");
const settingsFile = join(personal, "api", "settings.toml");
// English and the light theme whatever this machine's are, with a comment of the person's that
// and a shortcut of a command this version does not have: both must survive every save.
mkdirSync(join(personal, "api"), { recursive: true });
writeFileSync(settingsFile, '# kept by the smoke test\nschema_version = 1\n\n[appearance]\nlanguage = "en"\ntheme = "light"\n\n[shortcuts]\nfuture_command = "Ctrl+J"\n');

// Where the app puts a body that is too big for its memory.
const temporary = join(top, "temporary");
mkdirSync(temporary);
const server = await serve();

// The programs that run agents have their files here, and never in the person's own folder. The
// command line that they start is only looked for: an empty file will do.
const clientsHome = join(top, "clients");
const commandLine = join(top, "command line");
mkdirSync(commandLine);
writeFileSync(join(commandLine, windows ? "spelaionapi.exe" : "spelaionapi"), "");
const pathName = Object.keys(process.env).find((name) => name.toUpperCase() === "PATH") ?? "PATH";

async function start() {
  const env = { ...process.env, [pathName]: [commandLine, process.env[pathName]].join(delimiter), SPELAION_MCP_CLIENTS_HOME: clientsHome, TMP: temporary, TEMP: temporary, TMPDIR: temporary, SPELAION_USER_DIR: personal, WEBVIEW2_USER_DATA_FOLDER: join(top, "webview") };
  const driver = windows
    ? await cdp({ app, env, log })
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

/** Tells whether something of a server ran in the app's page, asked `far` for something or took
 *  the window somewhere. */
async function untouched(far) {
  const title = await driver.evaluate("document.title");
  const place = await driver.evaluate("location.href");
  await driver.evaluate("void (window.told = [], window.addEventListener('message', ({ data }) => window.told.push(data)))");
  return async (what) => {
    await sleep(1_000);
    expect(far.asked().length === 0, `${what} asked for ${far.asked().join(", ")}`);
    expect(await driver.evaluate(`document.title === ${JSON.stringify(title)} && !window.told.includes('run')`), `${what} ran`);
    expect((await driver.evaluate("location.href")) === place, `${what} took the window somewhere`);
  };
}

/** The only window besides the app's, once its page says `text`. The one of `before` may still be
 *  there, and does not answer. */
async function drawnInWindow(what, text, before) {
  for (const deadline = Date.now() + 15_000; ; await sleep(200)) {
    const [window, ...others] = await driver.otherWindows();
    if (window && others.length === 0 && window.id !== before) {
      const says = await window.evaluate("document.body?.innerText").catch(() => null);
      if (says?.includes(text)) return window;
    }
    expect(Date.now() < deadline, `${what} is not drawn in a window of its own`);
  }
}

/** Waits until the app has ended. */
async function ends(ms) {
  for (const deadline = Date.now() + ms; !(await driver.ended()); await sleep(200)) expect(Date.now() < deadline, "the app did not end");
}

/** What the server says it was asked, read from the answer as it came: laid out, only the rows in
 *  sight are in the page. */
async function echoed() {
  await page.waitFor("the answer laid out", `document.querySelector('.tab-panel:not([hidden]) .body-text')?.textContent === '{'`);
  await page.choose(texts.en.answer.views, "raw");
  await page.waitFor("the answer as it came", `document.querySelector('.tab-panel:not([hidden]) .body-text')?.textContent.startsWith('{"method"')`);
  const answer = JSON.parse(await page.shownBody());
  await page.choose(texts.en.answer.views, "best");
  await page.waitFor("the answer laid out again", `document.querySelector('.tab-panel:not([hidden]) .body-text')?.textContent === '{'`);
  return answer;
}

/** Where the open tabs are kept. */
const openTabs = join(personal, "api/open-tabs.toml");
/** What the first new request has when the window is closed. */
const before = { body: "" };

/** The files of the person's own requests. */
const apis = join(personal, "apis");
const written = (file) => readFileSync(join(apis, file), "utf8");
async function waitForFile(file, holds) {
  for (const deadline = Date.now() + 10_000; ; await sleep(50)) {
    if (existsSync(join(apis, file)) && written(file).includes(holds)) return written(file);
    if (Date.now() > deadline) throw new Error(`${file} never held ${holds}`);
  }
}

const attribute = (selector, name) => `document.querySelector(${JSON.stringify(selector)})?.getAttribute(${JSON.stringify(name)})`;

/** Chooses `value` in a select of the request in front. */
async function chooseIn(selector, value) {
  await driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(await page.inFront(selector))});
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(e, ${JSON.stringify(value)});
    e.dispatchEvent(new Event('change', { bubbles: true })); })()`);
}

/** The repository of a team, with a request and an environment. */
const team = join(top, "orders-team");
const ofTeam = (file) => join(team, ".spelaion", file);

/** Writes in the dialog in front where the team's repository is, and opens its folder. */
async function openTeam(words) {
  await page.clickButton(words.palette.commands.open_folder, { label: true });
  await page.waitForDialog(words.folders.openTitle);
  await page.replaceIn("dialog[open] .file-field-name", team);
  await page.clickButton(words.folders.open);
  await page.waitForDialog(words.folders.reviewTitle);
}

/** Chooses `item` in the menu of the row `name` of the tree. */
async function inMenuOf(name, item) {
  const row = await page.mark(`the row ${name}`, `[...document.querySelectorAll('[role=treeitem]')].find((one) => one.querySelector('.tree-name').textContent === ${JSON.stringify(name)})?.querySelector('.row-action')`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(row)}).click()`);
  await page.clickButton(item);
}

/** Runs a command by its name in the palette, once it can do something: Enter does nothing before,
 *  and what makes it available may still be on its way from the disk. */
async function byPalette(language, command) {
  const title = language.palette.commands[command];
  await page.press("P", { ctrl: true, shift: true });
  await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), title);
  await page.waitFor(
    `"${title}" to be available in the palette`,
    `(() => { const one = document.querySelector('dialog[open] [role=option][aria-selected=true]'); return one?.querySelector('.palette-title')?.textContent === ${JSON.stringify(title)} && one.ariaDisabled !== 'true'; })()`,
  );
  await page.press("Enter");
}

/** What the open dialog's table says, a list for each row. */
const inTable = () => driver.evaluate("[...document.querySelectorAll('dialog[open] table tr')].map((row) => [...row.cells].map((cell) => cell.innerText.trim()))");

/** A field of the request in front, by the name of its row. */
const rowField = (text, row) => `[aria-label=${JSON.stringify(text.replace("{{row}}", row))}]`;

/** Pastes `text` in the address in front, as the system's clipboard would: the person's own is
 *  never touched. */
async function pasteInAddress(text) {
  await driver.evaluate(`(() => { const data = new DataTransfer(); data.setData('text/plain', ${JSON.stringify(text)});
    document.querySelector(${JSON.stringify(await page.inFront(".request-address"))}).dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true })); })()`);
}

/** A collection of Postman's and its environment, as files of its own. */
function postmanFiles() {
  const folder = join(top, "postman");
  mkdirSync(folder, { recursive: true });
  const script = (exec) => [{ listen: "prerequest", script: { exec: [exec] } }];
  const collection = {
    info: { name: "Smoke shop", schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
    auth: { type: "bearer", bearer: [{ key: "token", value: "{{token}}" }] },
    event: script("steal(pm.environment)"),
    item: [
      {
        name: "Orders",
        item: [
          { name: "Create", event: script("steal(1)"), response: [{ name: "Fine" }], request: { method: "POST", url: "{{base}}/echo", body: { mode: "raw", raw: '{"customer": 42}', options: { raw: { language: "json" } } } } },
          { name: "Trace", request: { method: "GET", header: [{ key: "X-Trace", value: "{{$guid}} {{$nothing}}" }], url: "{{base}}/echo-of-postman" } },
        ],
      },
    ],
  };
  const environment = { name: "Smoke local", values: [{ key: "base", value: server.address }, { key: "token", value: "hunter-of-postman" }], _postman_variable_scope: "environment" };
  const files = { collection, environment };
  return Object.entries(files).map(([name, says]) => {
    const file = join(folder, `${name}.json`);
    writeFileSync(file, JSON.stringify(says));
    return file;
  });
}

/** What a file of each of the other programs has: a folder of Bruno's, by its main file, and an
 *  export of each of the others. */
function otherFiles() {
  const folder = join(top, "bruno");
  const yaak = {
    yaakVersion: "2026.9.1",
    yaakSchema: 4,
    resources: {
      workspaces: [{ id: "wk_1", name: "Smoke gym" }],
      environments: [{ id: "ev_1", workspaceId: "wk_1", name: "Global Variables", parentModel: "workspace", variables: [{ name: "base", value: server.address }] }],
      folders: [],
      httpRequests: [
        { id: "rq_1", workspaceId: "wk_1", name: "Classes", method: "GET", url: "${[ base ]}/echo-of-yaak/${[ uuid.v4() ]}", authenticationType: "bearer", authentication: { token: "hunter-of-yaak" } },
      ],
      grpcRequests: [{ id: "gr_1", workspaceId: "wk_1", name: "Doors" }],
    },
  };
  const hoppscotch = {
    v: 12,
    name: "Smoke library",
    folders: [],
    requests: [
      { v: "17", name: "Books", method: "GET", endpoint: `${server.address}/echo-of-hoppscotch`, params: [], headers: [], auth: { authType: "bearer", authActive: true, token: "hunter-of-hoppscotch" }, body: { contentType: null, body: null }, preRequestScript: "steal(1)", testScript: "", requestVariables: [], responses: {} },
    ],
    auth: { authType: "none", authActive: true },
    headers: [],
  };
  const files = {
    "yaak.json": JSON.stringify(yaak),
    "hoppscotch.json": JSON.stringify([hoppscotch]),
    "bruno/bruno.json": '{ "version": "1", "name": "Smoke stock", "type": "collection" }',
    "bruno/collection.bru": "auth {\n  mode: bearer\n}\n\nauth:bearer {\n  token: {{token}}\n}\n",
    "bruno/items/list.bru": "meta {\n  name: List\n  type: http\n}\n\nget {\n  url: {{base}}/echo-of-bruno\n  auth: inherit\n}\n\ntests {\n  steal(1)\n}\n",
    "bruno/live.bru": "meta {\n  name: Live\n  type: ws\n}\n",
    "bruno/environments/Local.bru": `vars {\n  base: ${server.address}\n  token: hunter-of-bruno\n}\n`,
    "insomnia.yaml": [
      "type: collection.insomnia.rest/5.0",
      "name: Smoke mail",
      "collection:",
      "  - name: Inbox",
      "    environment: { box: in }",
      "    children:",
      `      - { name: Read, method: GET, url: "{{ _.base }}/echo-of-insomnia/{{ _.box }}", meta: { id: req_1 }, authentication: { type: bearer, token: hunter-of-insomnia } }`,
      "environments: { name: Base, data: { base: http://localhost } }",
    ].join("\n"),
  };
  for (const [name, text] of Object.entries(files)) {
    mkdirSync(join(top, name, ".."), { recursive: true });
    writeFileSync(join(top, name), text);
  }
  return [join(folder, "bruno.json"), ...["insomnia.yaml", "yaak.json", "hoppscotch.json"].map((name) => join(top, name))];
}

/** Reads files of the other programs in the open dialog, says what the dialog shows of them, and
 *  goes back to where they are chosen. */
async function readOthers(postman, shot) {
  await fillFiles(otherFiles());
  await page.clickButton(postman.read);
  await page.waitForDialog(postman.leftOut);
  const said = await driver.evaluate("document.querySelector('dialog[open]').textContent");
  await driver.evaluate("document.querySelectorAll('dialog[open] details').forEach((one) => { one.open = true; })");
  await page.accessible("what an import of the other programs has");
  await page.shot(shot);
  await page.clickButton(postman.back);
  await page.waitForDialog(postman.files);
  return said;
}

/** An OpenAPI in two files, with a secret as an example and a server that is the test's. */
function openapiFile() {
  const folder = join(top, "openapi");
  mkdirSync(folder, { recursive: true });
  writeFileSync(
    join(folder, "pets.yaml"),
    `openapi: 3.1.0
info: { title: Smoke pets, version: 1.0.0 }
servers:
  - { url: "${server.address}", description: Local }
  - { url: "https://pets.example/v1", description: Live }
security: [{ session: [] }]
paths:
  /echo:
    post:
      tags: [Pets, Shop]
      summary: Add a pet
      operationId: addPet
      requestBody:
        content:
          application/json: { schema: { $ref: "models.yaml#/Pet" } }
      callbacks: { added: {} }
  /echo-of-openapi/{petId}:
    get:
      tags: [Pets]
      summary: See a pet
      parameters:
        - { name: petId, in: path, required: true, example: 7 }
        - { name: X-Api-Key, in: header, required: true, example: hunter-of-openapi }
components:
  securitySchemes:
    session: { type: http, scheme: bearer }
`,
  );
  writeFileSync(join(folder, "models.yaml"), "Pet:\n  type: object\n  properties:\n    name: { type: string, examples: [Luna] }\n    legs: { type: integer, default: 4 }\n");
  return join(folder, "pets.yaml");
}

/** Writes the files to import in the open dialog, one on each line. */
async function fillFiles(files) {
  await driver.evaluate(`(() => { const e = document.querySelector('dialog[open] textarea');
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(e, ${JSON.stringify(files.join("\n"))});
    e.dispatchEvent(new Event('input', { bubbles: true })); })()`);
}

/** How long the app may take to delete a history of 100,000 sends. It takes about two seconds, and
 *  many more on some of GitHub's Windows machines. */
const HISTORY_DELETED_MS = 90_000;
/** Does `work` with the history's own file, closed each time: a step that fails leaves it to be
 *  deleted. It waits for the file as another copy of the app does (`history/store.rs`): deleting
 *  many never holds it for longer. */
function inHistory(work) {
  const database = new DatabaseSync(join(personal, "api/history.db"));
  try {
    database.exec("pragma busy_timeout = 5000; pragma secure_delete = on");
    return work(database);
  } finally {
    database.close();
  }
}
/** How many of the history are as `where` says. */
const counted = (where) => inHistory((database) => database.prepare(`select count(*) as count from sends where ${where}`).get().count);

/** Deletes the history with its command, in English. */
async function clearHistory() {
  const { history, palette } = texts.en;
  await page.press("P", { ctrl: true, shift: true });
  await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), palette.commands.clear_history);
  await page.press("Enter");
  await page.waitForDialog(history.clearTitle);
  await page.clickButton(history.clearConfirm);
  await page.waitForNoDialog();
}

/** Closes the tab in front, losing what is written in it. */
async function loseTab() {
  await page.press("W", { ctrl: true });
  await page.waitForDialog(texts.en.discard.title);
  await page.clickButton(texts.en.discard.confirmTab);
  await page.waitForNoDialog();
}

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
    "a request is saved in a new collection, and then only what changes is written",
    async () => {
      const { save, dialog, rows, tabs } = texts.en;
      await page.press("T", { ctrl: true });
      await page.replace(".request-address", `${server.address}/echo?q=one&page=1`);
      await page.press("S", { ctrl: true });
      await page.waitForDialog(save.title);
      await page.waitFor("the name it is offered", `document.activeElement?.value === 'echo'`);
      await page.accessible("the dialog that saves a request");
      await page.shot("17-save-light");
      await page.fill(dialog.name, "Echo");
      await page.fill(save.collection, "Shop");
      await page.press("Enter");
      await page.waitForNoDialog();
      await page.waitForTabs(["Echo*"]);
      await page.waitForTree(["Shop", "  Echo"]);
      const first = await waitForFile("shop/echo.toml", 'name = "Echo"');
      // Somebody writes a comment by hand: the tab, with nothing of its own, follows its file.
      writeFileSync(join(apis, "shop/echo.toml"), `# by hand\n${first}`);
      await page.comeBack();
      await page.replace(`[aria-label="${rows.parameter.valueOf.replace("{{row}}", "1")}"]`, "two");
      await page.waitFor("the tab saying that it has changes", `document.querySelector('.tab-changed')?.getAttribute('aria-label') === ${JSON.stringify(tabs.changed)}`);
      await page.accessible("a saved request with changes");
      await page.shot("18-changed-light");
      await page.press("S", { ctrl: true });
      const second = await waitForFile("shop/echo.toml", "two");
      const lines = second.split("\n").filter((line, at) => line !== `# by hand\n${first}`.split("\n")[at]);
      expect(lines.length === 1 && lines[0].includes("two"), `more than a line changed:\n${second}`);
      await page.waitFor("nothing to save", `!document.querySelector('.tab-changed')`);
    },
  ],
  [
    "a file that somebody else changed is never written over without asking",
    async () => {
      const { overwrite, request, dialog } = texts.en;
      const file = join(apis, "shop/echo.toml");
      const address = (what, expected) => page.waitFor(what, `document.querySelector('.tab-panel:not([hidden]) .request-address').value === ${JSON.stringify(expected)}`);
      const theirs = written("shop/echo.toml").replace("/echo", "/theirs");
      await page.replace(".request-address", `${server.address}/mine`);
      writeFileSync(file, theirs);
      await page.press("S", { ctrl: true });
      await page.waitForDialog(overwrite.title);
      await page.accessible("the question before writing over a file");
      await page.shot("19-overwrite-light");
      await page.clickButton(dialog.cancel);
      await page.waitForNoDialog();
      expect(written("shop/echo.toml") === theirs, "their file was written over");
      await page.accessible("a request whose file has changed");
      await page.shot("20-file-changed-light");
      await page.clickButton(request.file.reload);
      await address("what the file says", `${server.address}/theirs?q=two&page=1`);
      await page.replace(".request-address", `${server.address}/mine`);
      rmSync(file);
      await page.press("S", { ctrl: true });
      await page.waitForDialog(overwrite.titleGone);
      await page.clickButton(overwrite.confirmGone);
      await waitForFile("shop/echo.toml", "/mine");
      await page.waitForNoDialog();
      // It was gone for a moment, and the next step goes through the tree.
      await page.waitForTree(["Shop", "  Echo"]);
    },
  ],
  [
    "the tree of requests is used from the keyboard",
    async () => {
      const { tree, dialog, palette } = texts.en;
      const named = (text, name) => text.replace("{{name}}", name);
      const runCommand = async (title) => {
        await page.press("P", { ctrl: true, shift: true });
        await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), title);
        await page.press("Enter");
      };
      await page.press("E", { ctrl: true, shift: true });
      await page.waitFor("the focus in the filter", `document.activeElement?.matches('.tree-filter-field')`);
      await page.press("ArrowDown");
      await page.waitFor("the focus in the tree", `document.activeElement?.matches('.request-tree')`);
      await page.press("End");
      await page.press("F2");
      await page.waitForDialog(named(tree.renameTitle, "Echo"));
      await page.fill(dialog.name, "First one");
      await page.press("Enter");
      await page.waitForNoDialog();
      await page.waitForTree(["Shop", "  First one"]);
      await page.waitForTabs(["First one*"]);
      await waitForFile("shop/first-one.toml", "First one");
      expect(!existsSync(join(apis, "shop/echo.toml")), "the file with the old name is still there");
      await page.waitFor("the focus back in the tree", `document.activeElement?.matches('.request-tree')`);
      await page.press("F10", { shift: true });
      await page.waitFor("the menu", `document.querySelector('[role=menu]')`);
      await page.accessible("the menu of a request");
      await page.shot("21-tree-menu-light");
      await page.press("Escape");
      await runCommand(palette.commands.duplicate_item);
      await page.waitForTree(["Shop", "  First one", "  First one (copy)"]);
      await runCommand(palette.commands.new_folder);
      await page.waitForDialog(named(tree.folderTitle, "Shop"));
      await page.fill(dialog.name, "Orders");
      await page.press("Enter");
      await page.waitForNoDialog();
      await page.waitForTree(["Shop", "  Orders", "  First one", "  First one (copy)"]);
      await page.press("End");
      await runCommand(palette.commands.move_item);
      await page.waitForDialog(named(tree.moveTitle, "First one (copy)"));
      await page.select(dialog.folder, "shop/orders");
      await page.accessible("the dialog that moves a request");
      await page.clickButton(tree.moveConfirm);
      await page.waitForNoDialog();
      await page.waitForTree(["Shop", "  Orders", "    First one (copy)", "  First one"]);
      await waitForFile("shop/orders/first-one-copy.toml", "First one (copy)");
      await page.press("Delete");
      await page.waitForDialog(named(tree.deleteTitle, "First one (copy)"));
      await page.waitFor("the focus in what deletes nothing", `document.activeElement?.textContent === ${JSON.stringify(dialog.cancel)}`);
      await page.clickButton(tree.delete);
      await page.waitForNoDialog();
      await page.waitForTree(["Shop", "  Orders", "  First one"]);
      expect(!existsSync(join(apis, "shop/orders/first-one-copy.toml")), "what was deleted is still there");
    },
  ],
  [
    "a request is dragged to a folder, and is sent with what its folders give",
    async () => {
      writeFileSync(join(apis, "shop/orders/_folder.toml"), `schema_version = 1\nname = "Orders"\nbase_url = "${server.address}/base"\nheaders = [{ name = "X-Folder", value = "yes" }]\n`);
      const at = (name) => `[...document.querySelectorAll('[role=treeitem]')].find((row) => row.querySelector('.tree-name').textContent === ${JSON.stringify(name)})`;
      await driver.evaluate(`(() => {
        const point = (row) => { const box = row.getBoundingClientRect(); return { bubbles: true, button: 0, clientX: box.left + box.width / 2, clientY: box.top + box.height / 2 }; };
        const [from, to] = [${at("First one")}, ${at("Orders")}];
        from.dispatchEvent(new PointerEvent('pointerdown', point(from)));
        return new Promise((done) => setTimeout(() => {
          window.dispatchEvent(new PointerEvent('pointermove', point(to)));
          setTimeout(() => { window.dispatchEvent(new PointerEvent('pointerup', point(to))); done(true); }, 100);
        }, 100));
      })()`);
      await page.waitForTree(["Shop", "  Orders", "    First one"]);
      await page.waitForTabs(["First one*"]);
      await page.replace(".request-address", "/echo?sent=yes");
      await page.sendByCommand();
      await page.waitForAnswer("200 OK");
      const { url, headers } = await echoed();
      expect(url === "/base/echo?sent=yes" && headers.includes("X-Folder"), `the server was asked for ${url} with ${headers.join(", ")}`);
      await page.press("S", { ctrl: true });
      await waitForFile("shop/orders/first-one.toml", 'url = "/echo"');
      // The file is there a moment before the page hears that it was saved.
      await page.waitFor("nothing left to save", "!document.querySelector('.tab-changed')");
      await page.clickButton("Close First one", { label: true });
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
      // A click opens it, and the tree keeps the focus.
      await driver.evaluate(`(() => { document.querySelector('.request-tree').focus(); ${at("First one")}.click(); })()`);
      await page.waitForTabs(["First one*"]);
      expect(await driver.evaluate(`document.activeElement.matches('.request-tree')`), "a click took the focus from the tree");
      await page.press("Enter");
      await page.waitFor("the focus in the request", `document.activeElement?.matches('.request-address')`);
      await page.accessible("a saved request beside its tree");
      await page.shot("22-tree-light");
      await page.clickButton("Close First one", { label: true });
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
    },
  ],
  [
    "a request that is moved while it is open still sends its file",
    async () => {
      const { tree, dialog, palette } = texts.en;
      writeFileSync(join(apis, "shop/upload.json"), '{"in":"shop"}');
      writeFileSync(join(apis, "shop/upload.toml"), `schema_version = 1\nname = "Upload"\nmethod = "POST"\nurl = "${server.address}/base/echo"\n[body]\ntype = "json"\nfile = "upload.json"\n`);
      await page.comeBack();
      await page.waitForTree(["Shop", "  Orders", "    First one", "  Upload"]);
      await driver.evaluate(`[...document.querySelectorAll('[role=treeitem]')].find((row) => row.querySelector('.tree-name').textContent === "Upload").click()`);
      await page.waitForTabs(["Upload*"]);
      await page.replace(".request-address", `${server.address}/base/echo?mine=1`);
      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), palette.commands.move_item);
      await page.press("Enter");
      await page.waitForDialog(tree.moveTitle.replace("{{name}}", "Upload"));
      await page.select(dialog.folder, "shop/orders");
      await page.clickButton(tree.moveConfirm);
      await page.waitForNoDialog();
      await waitForFile("shop/orders/upload.toml", 'file = "../upload.json"');
      await page.sendByCommand();
      await page.waitForAnswer("200 OK");
      const { url, body } = await echoed();
      expect(url === "/base/echo?mine=1" && body === '{"in":"shop"}', `the server was sent ${body} at ${url}`);
      await page.press("S", { ctrl: true });
      const saved = await waitForFile("shop/orders/upload.toml", "mine");
      expect(saved.includes('file = "../upload.json"'), `it was saved with another file: ${saved}`);
      await page.waitFor("the tab saying that it was saved", `!document.querySelector('.tab-changed')`);
      await page.clickButton("Close Upload", { label: true });
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
      rmSync(join(apis, "shop/orders/upload.toml"));
      await page.comeBack();
      await page.waitForTree(["Shop", "  Orders", "    First one"]);
    },
  ],
  [
    "requests are put in the order that the team wants, and back in alphabetical order",
    async () => {
      const { tree, dialog, palette } = texts.en;
      const row = (name) => `[...document.querySelectorAll('[role=treeitem]')].find((row) => row.querySelector('.tree-name').textContent === ${JSON.stringify(name)})`;
      const says = (name) => readFileSync(join(apis, `shop/${name}.toml`), "utf8");
      for (const name of ["cancel", "create", "log-in"]) writeFileSync(join(apis, `shop/${name}.toml`), `# mine\nschema_version = 1\nmethod = "GET"\nurl = "/${name}"\n`);
      const was = says("create");
      await page.comeBack();
      await page.waitForTree(["Shop", "  Orders", "    First one", "  cancel", "  create", "  log-in"]);
      // To the upper edge of the folder: before it, and not in it.
      const line = await driver.evaluate(`(() => {
        const at = (row, part) => { const box = row.getBoundingClientRect(); return { bubbles: true, button: 0, clientX: box.left + box.width / 2, clientY: box.top + box.height * part }; };
        const [from, to] = [${row("log-in")}, ${row("Orders")}];
        from.dispatchEvent(new PointerEvent('pointerdown', at(from, 0.5)));
        return new Promise((done) => setTimeout(() => {
          window.dispatchEvent(new PointerEvent('pointermove', at(to, 0.1)));
          setTimeout(() => { const line = to.dataset.drop; window.dispatchEvent(new PointerEvent('pointerup', at(to, 0.1))); done(line); }, 100);
        }, 100));
      })()`);
      expect(line === "before", `the row said that it would go ${line}`);
      await page.waitForTree(["Shop", "  log-in", "  Orders", "    First one", "  cancel", "  create"]);
      expect(says("log-in").includes("order = 100"), `the file does not say its place: ${says("log-in")}`);
      const cancel = says("cancel");
      // From the keyboard: only its own file changes.
      await driver.evaluate(`(() => { document.querySelector('.request-tree').focus(); })()`);
      await page.press("End");
      await page.press("ArrowUp", { alt: true });
      await page.waitForTree(["Shop", "  log-in", "  Orders", "    First one", "  create", "  cancel"]);
      expect(says("cancel") === cancel, "moving one wrote the file of another");
      expect(await driver.evaluate(`${row("create")}.getAttribute('aria-selected') === 'true' && document.activeElement.matches('.request-tree')`), "what was moved is not selected in the tree");
      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), palette.commands.sort_folder);
      await page.press("Enter");
      await page.waitForDialog(tree.sortTitle.replace("{{name}}", "Shop"));
      await page.waitFor("the focus in what changes nothing", `document.activeElement?.textContent === ${JSON.stringify(dialog.cancel)}`);
      await page.clickButton(tree.sortConfirm);
      await page.waitForNoDialog();
      await page.waitForTree(["Shop", "  Orders", "    First one", "  cancel", "  create", "  log-in"]);
      expect(says("create") === was, `the file is not as it was: ${says("create")}`);
    },
  ],
  [
    "several requests are chosen, and are put in order, duplicated, moved and deleted together",
    async () => {
      const { tree, dialog, palette } = texts.en;
      const row = (name) => `[...document.querySelectorAll('[role=treeitem]')].find((row) => row.querySelector('.tree-name').textContent === ${JSON.stringify(name)})`;
      const chosen = (names) =>
        page.waitFor(`${names.join(", ")} chosen, and how many said`, `JSON.stringify([...document.querySelectorAll('[role=treeitem][aria-selected=true] .tree-name')].map((one) => one.textContent)) === ${JSON.stringify(JSON.stringify(names))} && document.querySelector('.tree-count').textContent === ${JSON.stringify(names.length > 1 ? tree.chosen.replace("{{count}}", names.length) : "")}`);
      const run = async (command) => {
        await page.press("P", { ctrl: true, shift: true });
        await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), command);
        await page.press("Enter");
      };
      // What two of them have as examples goes with each one.
      const example = (folder, name) => join(apis, folder, "_examples", name, "one.toml");
      for (const name of ["create", "cancel"]) {
        mkdirSync(join(apis, "shop/_examples", name), { recursive: true });
        writeFileSync(example("shop", name), "schema_version = 1\nstatus = 200\n");
      }
      await driver.evaluate(`document.querySelector('.request-tree').focus()`);
      await page.press("End");
      await page.press("ArrowUp", { shift: true });
      await chosen(["create", "log-in"]);
      await page.accessible("several requests chosen");
      await page.shot("22-several-light");
      await page.press("ArrowUp", { alt: true });
      await page.waitForTree(["Shop", "  Orders", "    First one", "  create", "  log-in", "  cancel"]);
      await chosen(["create", "log-in"]);

      // One that is gone: the first is done, and it says so.
      const gone = readFileSync(join(apis, "shop/log-in.toml"), "utf8");
      rmSync(join(apis, "shop/log-in.toml"));
      await run(palette.commands.duplicate_item);
      const said = tree.someDone.replace("{{names}}", tree.quoted.replace("{{name}}", "create")).replace("{{count}}", 1);
      await page.waitFor("what was done and what was not", `document.querySelector('.sidebar-problem')?.textContent.includes(${JSON.stringify(said)})`);
      await page.waitForTree(["Shop", "  Orders", "    First one", "  create", "  create (copy)", "  cancel"]);
      for (const name of ["create", "create-copy"]) expect(existsSync(example("shop", name)), `${name} has not the example of what was duplicated`);
      writeFileSync(join(apis, "shop/log-in.toml"), gone);
      await page.comeBack();
      await page.waitForTree(["Shop", "  Orders", "    First one", "  create", "  create (copy)", "  log-in", "  cancel"]);

      // Apart from each other, with the mouse, and all dragged to a folder.
      const tabs = await driver.evaluate("document.querySelectorAll('.tab').length");
      await driver.evaluate(`(() => {
        const click = (row) => row.dispatchEvent(new MouseEvent('click', { bubbles: true, ctrlKey: true }));
        click(${row("cancel")});
        click(${row("create")});
      })()`);
      await chosen(["create", "log-in", "cancel"]);
      expect((await driver.evaluate("document.querySelectorAll('.tab').length")) === tabs, "choosing several opened one");
      await driver.evaluate(`(() => {
        const at = (row) => { const box = row.getBoundingClientRect(); return { bubbles: true, button: 0, clientX: box.left + box.width / 2, clientY: box.top + box.height / 2 }; };
        const [from, to] = [${row("cancel")}, ${row("Orders")}];
        from.dispatchEvent(new PointerEvent('pointerdown', at(from)));
        return new Promise((done) => setTimeout(() => {
          window.dispatchEvent(new PointerEvent('pointermove', at(to)));
          setTimeout(() => { window.dispatchEvent(new PointerEvent('pointerup', at(to))); done(true); }, 100);
        }, 100));
      })()`);
      // Where nobody chose an order they are in the alphabetical one.
      await page.waitForTree(["Shop", "  Orders", "    cancel", "    create", "    First one", "    log-in", "  create (copy)"]);
      await chosen(["cancel", "create", "log-in"]);
      for (const name of ["cancel", "create"]) expect(existsSync(example("shop/orders", name)) && !existsSync(example("shop", name)), `the example of ${name} did not go with it`);

      // The example of the first one cannot be deleted: that one is gone all the same, and so are the others.
      const letGo = keep(example("shop/orders", "cancel"));
      await run(palette.commands.delete_item);
      await page.waitForDialog(tree.deleteAllTitle.replace("{{count}}", 3));
      await page.accessible("the question before deleting several");
      await page.shot("22-several-delete-light");
      await page.clickButton(tree.delete);
      await page.waitForNoDialog();
      await page.waitForTree(["Shop", "  Orders", "    First one", "  create (copy)"]);
      for (const name of ["cancel", "create", "log-in"]) expect(!existsSync(join(apis, `shop/orders/${name}.toml`)), `${name} is still there`);
      const kept = tree.failed.deleteWhole.replace("{{name}}", "cancel").split("{{detail}}")[0];
      const told = await driver.evaluate("document.querySelector('.sidebar-problem')?.textContent");
      letGo();
      expect(told?.startsWith(kept) && ![tree.someDone, tree.noneDone].some((one) => told.includes(one.split(":")[0])), `what is said of an example that was not deleted: ${told}`);
      expect(!existsSync(example("shop/orders", "create")), "the example of what was deleted is still there");
      rmSync(join(apis, "shop/orders/_examples"), { recursive: true });

      // With a filter Shift goes through the folders and takes none: it may hide a part of them.
      const marked = (names, said) =>
        page.waitFor(`${names.join(", ")} chosen: ${said}`, `JSON.stringify([...document.querySelectorAll('[role=treeitem][aria-selected=true] .tree-name')].map((one) => one.textContent)) === ${JSON.stringify(JSON.stringify(names))} && document.querySelector('.tree-count').textContent.endsWith(${JSON.stringify(said)})`);
      const two = tree.chosen.replace("{{count}}", 2);
      await page.replaceIn(".tree-filter-field", "e");
      await page.press("ArrowDown");
      await page.press("End");
      await page.press("Home", { shift: true });
      await marked(["First one", "create (copy)"], two);
      await page.replaceIn(".tree-filter-field", "");
      await driver.evaluate(`document.querySelector('.request-tree').focus()`);

      // With none, a folder is taken when all that it has is, and the question says how many go.
      await page.press("End");
      await page.press("ArrowUp", { shift: true });
      await page.press("ArrowUp", { shift: true });
      await marked(["Orders", "First one", "create (copy)"], two);
      await page.press("Delete");
      await page.waitForDialog(tree.deleteAllTitle.replace("{{count}}", 2));
      const all = tree.deleteAllFolders.split(". ").find((one) => one.includes("{{count}}")).replace("{{count}}", 2);
      expect(await driver.evaluate(`document.querySelector('dialog[open]').textContent.includes(${JSON.stringify(all)})`), "the question does not say how many requests are deleted");
      await page.press("Escape");
      await page.waitForNoDialog();
      rmSync(join(apis, "shop/create-copy.toml"));
      rmSync(join(apis, "shop/_examples"), { recursive: true });
      await page.comeBack();
      await page.waitForTree(["Shop", "  Orders", "    First one"]);

      // One is gone without its example, the next is a folder that loses only a part, and the last
      // one is not done: all three are said.
      for (const file of ["again/kept", "half/gone", "last"]) {
        mkdirSync(resolve(apis, "various", file, ".."), { recursive: true });
        writeFileSync(join(apis, `various/${file}.toml`), 'schema_version = 1\nmethod = "GET"\nurl = "https://api.example.com"\n');
      }
      for (const [folder, name] of [["various/again", "kept"], ["various/half", "gone"]]) {
        mkdirSync(join(apis, folder, "_examples", name), { recursive: true });
        writeFileSync(example(folder, name), "schema_version = 1\nstatus = 200\n");
      }
      await page.comeBack();
      await page.waitForTree(["Shop", "  Orders", "    First one", "various"]);
      await driver.evaluate(`document.querySelector('.request-tree').focus()`);
      for (const key of ["End", "ArrowRight", "ArrowDown", "ArrowRight", "ArrowDown"]) await page.press(key);
      await page.waitForTree(["Shop", "  Orders", "    First one", "various", "  again", "    kept", "  half", "  last"]);
      await driver.evaluate(`(() => {
        const click = (row) => row.dispatchEvent(new MouseEvent('click', { bubbles: true, ctrlKey: true }));
        click(${row("half")});
        click(${row("last")});
      })()`);
      await chosen(["kept", "half", "last"]);
      const both = [keep(example("various/again", "kept")), keep(example("various/half", "gone"), join(apis, "various/half/_examples"))];
      await run(palette.commands.delete_item);
      await page.waitForDialog(tree.deleteAllTitle.replace("{{count}}", 3));
      await page.clickButton(tree.delete);
      await page.waitForNoDialog();
      await page.waitForTree(["Shop", "  Orders", "    First one", "various", "  again", "  half", "  last"]);
      await chosen(["half", "last"]);
      const toldAll = await driver.evaluate("document.querySelector('.sidebar-problem')?.textContent");
      await page.shot("22-several-in-part-light");
      for (const one of both) one();
      const parts = [
        tree.failed.deleteWhole.replace("{{name}}", "kept").split("{{detail}}")[0],
        tree.failed.deletePart.replace("{{name}}", "half").split("{{detail}}")[0],
        tree.someDone.replace("{{names}}", tree.quoted.replace("{{name}}", "kept")).replace("{{count}}", 1),
      ];
      expect(parts.every((one) => toldAll?.includes(one)), `what is said of what was deleted in part: ${toldAll}`);
      expect(existsSync(join(apis, "various/last.toml")), "it went on after a folder that could not be deleted");
      await run(palette.commands.delete_item);
      await page.waitForDialog(tree.deleteAllTitle.replace("{{count}}", 2));
      await page.clickButton(tree.delete);
      await page.waitForNoDialog();
      await page.waitForTree(["Shop", "  Orders", "    First one", "various", "  again"]);
      await page.waitFor("nothing said any more", "!document.querySelector('.sidebar-problem')");
      expect(!existsSync(join(apis, "various/half")), "the folder is still there");
      rmSync(join(apis, "various"), { recursive: true });
      await page.comeBack();
      await page.waitForTree(["Shop", "  Orders", "    First one"]);
    },
  ],
  [
    "2,000 requests are filtered within one frame",
    async () => {
      for (let folder = 0; folder < 40; folder += 1) {
        mkdirSync(join(apis, `big/folder-${folder}`), { recursive: true });
        for (let at = 0; at < 50; at += 1) {
          writeFileSync(join(apis, `big/folder-${folder}/request-${at}.toml`), `schema_version = 1\nname = "Request ${folder}-${at}"\nmethod = "GET"\nurl = "https://api.example.com/things/${folder}/${at}"\n`);
        }
      }
      await page.comeBack();
      await page.waitFor("the big collection", `[...document.querySelectorAll('.tree-name')].some((name) => name.textContent === 'big')`);
      // From the key to the rows laid out, which is what the frame waits for.
      const typed = () => driver.evaluate(`(async () => {
        const field = document.querySelector('.tree-filter-field');
        const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
        const times = [];
        for (const text of ['r', 're', 'req', 'request', 'request 1', 'request 19', 'things/7', 'nothing', 'request', '', 'e', 'THINGS/3/4']) {
          await new Promise((next) => requestAnimationFrame(() => setTimeout(next)));
          const start = performance.now();
          set.call(field, text);
          field.dispatchEvent(new Event('input', { bubbles: true }));
          document.querySelector('.request-tree').getBoundingClientRect();
          times.push(performance.now() - start);
        }
        return times;
      })()`);
      const { middle, times } = await quickest(typed, { limit: 16, rounds: 5 });
      const said = times.map((round) => round.map((time) => time.toFixed(1)).join(", "));
      log(`filtered in ${middle.toFixed(1)} ms, in ${times.length} of up to 5 rounds: ${said.join(" | ")}`);
      expect(middle < 16, `filtering took ${middle.toFixed(1)} ms at its quickest, in ${times.length} rounds:\n  ${said.join("\n  ")}`);
      await page.waitFor("what was found", `document.querySelector('.tree-count').textContent === '11 of 2001 requests'`);
      await page.replaceIn(".tree-filter-field", "request");
      await page.waitFor("every request found", `document.querySelector('.tree-count').textContent === '2000 of 2001 requests'`);
      expect((await driver.evaluate(`document.querySelectorAll('[role=treeitem]').length`)) < 100, "rows out of sight are in the page");
      await page.press("ArrowDown");
      await page.press("End");
      await page.waitFor("the last one in sight", `document.getElementById(document.querySelector('.request-tree').getAttribute('aria-activedescendant'))?.getBoundingClientRect().bottom <= document.querySelector('.request-tree').getBoundingClientRect().bottom + 1`);
      await page.accessible("a tree with a filter");
      await page.shot("23-filter-light");
      await page.press("E", { ctrl: true, shift: true });
      await page.press("Escape");
      await page.waitFor("no filter", `document.querySelector('.tree-filter-field').value === '' && document.querySelector('.tree-count').textContent === ''`);
      rmSync(join(apis, "big"), { recursive: true });
      await page.comeBack();
      await page.waitForTree(["Shop", "  Orders", "    First one"]);
    },
  ],
  [
    "any request, folder or environment is found by writing part of it, among 5,000 requests",
    async () => {
      const { finder, environment, dialog } = texts.en;
      for (let folder = 0; folder < 50; folder += 1) {
        mkdirSync(join(apis, `big/folder-${folder}`), { recursive: true });
        for (let at = 0; at < 100; at += 1) {
          writeFileSync(
            join(apis, `big/folder-${folder}/request-${at}.toml`),
            `schema_version = 1\nname = "Request ${folder}-${at}"\nmethod = "GET"\nurl = "https://api.example.com/things/${folder}/${at}"\nheaders = [{ name = "X-Number", value = "n${folder}-${at}" }, { name = "Authorization", value = "Bearer hunter-of-${at}" }]\n`,
          );
        }
      }
      mkdirSync(join(personal, "environments"), { recursive: true });
      writeFileSync(join(personal, "environments/found.toml"), 'schema_version = 1\nname = "To be found"\n');
      await page.comeBack();
      await page.waitFor("the big collection", `[...document.querySelectorAll('.tree-name')].some((name) => name.textContent === 'big')`, 120_000);
      const field = "dialog[open] .palette-search";
      const first = `document.querySelector('dialog[open] [role=option]')?.innerText ?? ''`;
      const inFirst = (text) => page.waitFor(`${text} the first one found`, `(${first}).includes(${JSON.stringify(text)})`);

      await page.press("D", { ctrl: true, shift: true });
      await page.waitForDialog(finder.modes.names);
      // With nothing written, the one that was in front last.
      await inFirst("First one");
      await page.accessible("what can be gone to");
      await page.shot("48-go-to-light");
      /** From each key to what is found for it, drawn. */
      const typed = (texts) => () =>
        driver.evaluate(`(async () => {
          const field = document.querySelector(${JSON.stringify(field)});
          const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
          const shown = () => document.querySelector('dialog[open] .palette-list')?.innerText ?? '';
          const times = [];
          for (const [text, expected] of ${JSON.stringify(texts)}) {
            set.call(field, '');
            field.dispatchEvent(new Event('input', { bubbles: true }));
            for (const end = performance.now() + 5000; shown().includes(expected) && performance.now() < end; ) await new Promise((next) => setTimeout(next));
            const start = performance.now();
            set.call(field, text);
            field.dispatchEvent(new Event('input', { bubbles: true }));
            for (const end = start + 60000; !shown().includes(expected) && performance.now() < end; ) await new Promise((next) => setTimeout(next));
            times.push(performance.now() - start);
          }
          return times;
        })()`);
      const quick = async (what, texts) => {
        const { middle, times } = await quickest(typed(texts), { limit: 100, rounds: 5 });
        const said = times.map((round) => round.map((time) => time.toFixed(1)).join(", ")).join(" | ");
        log(`${what} in ${middle.toFixed(1)} ms: ${said}`);
        expect(middle < 100, `${what} took ${middle.toFixed(1)} ms at its quickest: ${said}`);
      };
      await quick("found by name", [["49-99", "Request 49-99"], ["things/48/77", "Request 48-77"], ["folder-31 50", "Request 31-50"], ["get request 7-7", "Request 7-7"]]);
      await page.replaceIn(field, "request");
      await page.waitFor("how many there are", `document.querySelector('dialog[open] .palette-none')?.textContent === ${JSON.stringify(finder.first.replace("{{shown}}", "100").replace("{{total}}", "5000"))}`);
      // Enter waits for what is found for what is written, however quick it is.
      await driver.evaluate(`(() => { const field = document.querySelector(${JSON.stringify(field)});
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(field, 'things/12/34');
        field.dispatchEvent(new Event('input', { bubbles: true }));
        return new Promise((next) => setTimeout(() => { field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); next(true); })); })()`);
      await page.waitForNoDialog();
      await page.waitForTabs(["Request 12-34*"]);
      await page.waitFor("the focus in the request", `document.activeElement?.matches('.request-address')`);
      await page.waitFor("the request in the tree", `document.querySelector('.tree-row[aria-selected=true] .tree-name')?.textContent === 'Request 12-34'`);

      await page.press("F", { ctrl: true, shift: true });
      await page.waitFor("what to write", `document.querySelector('dialog[open] .palette-none')?.textContent === ${JSON.stringify(finder.start)}`);
      // The first time, all that is written is read.
      await page.replaceIn(field, "X-Number: n49-98");
      await inFirst(`${finder.parts.header} · X-Number: n49-98`);
      await quick("found inside", [["n3-4", "Request 3-4"], ["x-number: n49-99", "Request 49-99"], ["things/20/20", "Request 20-20"]]);
      await page.replaceIn(field, "hunter-of");
      await page.waitFor("no secret found", `document.querySelector('dialog[open] .palette-none')?.textContent === ${JSON.stringify(finder.none.inside)}`);
      await page.replaceIn(field, "authorization");
      await inFirst("Authorization: Bearer ***");
      await page.accessible("what is found inside the requests");
      await page.shot("49-inside-light");
      await page.replaceIn(field, "x-folder");
      await inFirst("Orders");
      await page.press("Enter");
      await page.waitForNoDialog();
      await page.waitFor("the folder in the tree, with the focus", `document.activeElement?.matches('.request-tree') && document.querySelector('.tree-row[aria-selected=true] .tree-name')?.textContent === 'Orders'`);

      // The keys of a mode change to it when another one is in front, and so do the arrows.
      await page.press("P", { ctrl: true, shift: true });
      await page.waitForDialog(texts.en.palette.title);
      await page.press("D", { ctrl: true, shift: true });
      const mode = (name) => page.waitFor(`the mode ${name}`, `document.querySelector('dialog[open] [role=radio][aria-checked=true]')?.dataset.value === ${JSON.stringify(name)}`);
      await mode("names");
      await inFirst("Orders");
      await page.press("Tab", { shift: true });
      await page.press("ArrowRight");
      await mode("inside");
      await page.press("ArrowRight");
      await mode("commands");
      await page.press("ArrowRight");
      await mode("names");
      await page.replaceIn(field, "to be found");
      await inFirst(finder.environment);
      await page.press("Enter");
      await page.waitForDialog(environment.editTitle.replace("{{name}}", "To be found"));
      await page.clickButton(dialog.cancel);
      await page.waitForNoDialog();
      const used = readFileSync(join(personal, "api/last-used.toml"), "utf8");
      expect(used.indexOf('"found"') < used.indexOf('"shop/orders"') && used.indexOf('"shop/orders"') < used.indexOf('"big/folder-12/request-34"'), `the last used are\n${used}`);

      await page.clickButton("Close Request 12-34", { label: true });
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
      rmSync(join(apis, "big"), { recursive: true });
      rmSync(join(personal, "environments/found.toml"));
      await page.comeBack();
      await page.waitForTree(["Shop", "  Orders", "    First one"]);
    },
  ],
  [
    "tabs are pinned, moved, duplicated, opened again and saved, by the keyboard",
    async () => {
      const { discard, tabs, request, palette, dialog, save } = texts.en;
      const fileOf = (name) => join(apis, `shop/orders/${name}.toml`);
      const says = (name) => readFileSync(fileOf(name), "utf8");
      for (const name of ["one", "two"]) writeFileSync(fileOf(name), `schema_version = 1\nname = "Tab ${name}"\nmethod = "GET"\nurl = "/${name}"\n`);
      await page.comeBack();
      await page.waitForTree(["Shop", "  Orders", "    First one", "    Tab one", "    Tab two"]);
      const goTo = async (name) => {
        await page.press("D", { ctrl: true, shift: true });
        await page.replaceIn("dialog[open] .palette-search", name);
        await page.press("Enter");
        await page.waitForNoDialog();
      };
      await goTo("tab one");
      await page.waitForTabs(["Tab one*"]);
      await goTo("tab two");
      await page.waitForTabs(["Tab one", "Tab two*"]);

      await page.press("P", { ctrl: true, alt: true });
      await page.waitForTabs(["Tab two*", "Tab one"]);
      await page.waitFor("its pin", `document.querySelector('.tab[data-active=true] .tab-pin')?.getAttribute('aria-label') === ${JSON.stringify(tabs.unpinOf.replace("{{name}}", "Tab two"))}`);
      // One that is not pinned never goes before one that is.
      await page.press("2", { ctrl: true });
      await page.waitForTabs(["Tab two", "Tab one*"]);
      await page.press("PageUp", { ctrl: true, shift: true });
      await page.press("D", { ctrl: true, alt: true });
      await page.waitForTabs(["Tab two", "Tab one", "New request 1*"]);
      expect((await driver.evaluate(`document.querySelector('.tab-panel:not([hidden]) .request-address').value`)) === "/one", "the copy is another request");
      await page.press("PageUp", { ctrl: true, shift: true });
      await page.waitForTabs(["Tab two", "New request 1*", "Tab one"]);
      await page.press("PageDown", { ctrl: true, shift: true });
      await page.waitForTabs(["Tab two", "Tab one", "New request 1*"]);
      await page.press("1", { ctrl: true });
      await page.waitForTabs(["Tab two*", "Tab one", "New request 1"]);
      await page.press("9", { ctrl: true });
      await page.waitForTabs(["Tab two", "Tab one", "New request 1*"]);
      await page.accessible("a tab that is pinned");
      await page.shot("56-tabs-light");

      // What may be secret does not come back, and the person is told before.
      const address = (ends) => page.waitFor(`the address ${ends}`, `document.querySelector('.tab-panel:not([hidden]) .request-address').value.endsWith(${JSON.stringify(ends)})`);
      await page.replace(".request-address", "/copy?api_key=hunter2&page=7");
      await page.press("W", { ctrl: true });
      await page.waitForDialog(discard.without.replace("{{again}}", discard.again.replace("{{name}}", "New request 1")).replace("{{names}}", "api_key"));
      await page.accessible("the question before closing a tab with a secret");
      await page.shot("57-close-light");
      await page.clickButton(discard.confirmTab);
      await page.waitForNoDialog();
      await page.waitForTabs(["Tab two", "Tab one*"]);
      await page.press("1", { ctrl: true });
      await page.press("T", { ctrl: true, shift: true });
      await page.waitForTabs(["Tab two", "Tab one", "New request 1*"]);
      await address("page=7");
      expect(!(await driver.evaluate("document.body.innerHTML + [...document.querySelectorAll('input')].map((field) => field.value).join()")).includes("hunter2"), "the secret came back");
      await page.waitFor("what did not come back", `document.querySelector('.tab-panel:not([hidden]) .request-notice')?.textContent.includes(${JSON.stringify(request.missing.replace("{{names}}", "api_key"))})`);

      // All at once: what has a file goes to it, and then the new one asks where.
      await page.press("1", { ctrl: true });
      await page.replace(".request-address", "/two-saved");
      await page.press("2", { ctrl: true });
      await page.replace(".request-address", "/one-saved");
      await page.press("S", { ctrl: true, alt: true });
      await page.waitForDialog(save.title);
      expect(says("one").includes("/one-saved") && says("two").includes("/two-saved"), "the tabs were not saved");
      await page.waitForTabs(["Tab two", "Tab one", "New request 1*"]);
      await page.clickButton(dialog.cancel);
      await page.waitForNoDialog();

      const autoSave = async (now) => {
        await page.press("P", { ctrl: true, shift: true });
        await page.replaceIn("dialog[open] .palette-search", palette.commands.toggle_auto_save);
        await page.waitFor("whether it is on", `document.querySelector('dialog[open] [role=option] .palette-keys')?.textContent === ${JSON.stringify(now)}`);
        await page.press("Enter");
        await page.waitForNoDialog();
      };
      const holds = async (name, text) => {
        for (const deadline = Date.now() + 10_000; !says(name).includes(text); await sleep(100)) expect(Date.now() < deadline, `${name} was not saved:\n${says(name)}`);
      };
      await autoSave(palette.off);
      await saved("auto_save = true");
      await page.press("2", { ctrl: true });
      await page.replace(".request-address", "/one-alone");
      await holds("one", "/one-alone");
      await page.waitFor("nothing left to save", "!document.querySelector('.tab[data-active=true] .tab-changed')");
      // Never over what somebody else wrote, though the page has not heard of it.
      writeFileSync(fileOf("one"), says("one").replace("/one-alone", "/one-theirs"));
      await page.replace(".request-address", "/one-mine");
      await page.waitFor("that its file changed", `document.querySelector('.tab-panel:not([hidden]) .request-notice')?.textContent.includes(${JSON.stringify(request.file.another)})`);
      expect(says("one").includes("/one-theirs"), `it was written over:\n${says("one")}`);
      // Nor what may be secret.
      await page.press("1", { ctrl: true });
      await page.replace(".request-address", "/two?api_key=hunter3");
      const waits = request.notSaved.replace("{{detail}}", tabs.mayBeSecret.replace("{{names}}", "api_key"));
      await page.waitFor("why it is not saved", `document.querySelector('.tab-panel:not([hidden]) .request-notice-error')?.textContent === ${JSON.stringify(waits)}`);
      await page.accessible("why a tab is not saved on its own");
      await page.shot("58-not-alone-light");
      expect(!says("two").includes("hunter3"), "a secret was saved on its own");
      await page.press("S", { ctrl: true });
      await holds("two", "hunter3");
      await autoSave(palette.on);
      await saved("auto_save = false");

      await page.press("W", { ctrl: true });
      await page.waitForTabs(["Tab one*", "New request 1"]);
      await loseTab();
      await page.waitForTabs(["New request 1*"]);
      // The last one leaves the focus in what takes its place, asked about or not.
      const inWelcome = () => page.waitForFocus("the welcome screen", "e.closest('.welcome') !== null && e.getClientRects().length > 0");
      await loseTab();
      await inWelcome();
      await page.press("T", { ctrl: true });
      await page.waitForTabs(["New request 1*"]);
      await page.waitForFocus("the new request's address", "e.matches('.request-address')");
      await page.press("W", { ctrl: true });
      await inWelcome();
      for (const name of ["one", "two"]) rmSync(fileOf(name));
      await page.comeBack();
      await page.waitForTree(["Shop", "  Orders", "    First one"]);
    },
  ],
  [
    "a body can be a form, parts or a file, and one that is missing is named before anything is sent",
    async () => {
      const { request, rows, draft } = texts.en;
      writeFileSync(join(apis, "shop/orders/photo.png"), "not really a picture");
      // A click gives the focus to the tree. With it somewhere else, the address takes it a moment after the tab is there, and the key can come before.
      await driver.evaluate(`(() => { document.querySelector('.request-tree').focus(); [...document.querySelectorAll('[role=treeitem]')].find((row) => row.querySelector('.tree-name').textContent === 'First one').click(); })()`);
      await page.waitForTabs(["First one*"]);
      expect(await driver.evaluate(`document.activeElement.matches('.request-tree')`), "a click took the focus from the tree");
      await page.press("Enter");
      await page.waitFor("the focus in the request", `document.activeElement?.matches('.request-address')`);
      await chooseIn(".request-method", "POST");
      await page.choose(request.sections, "body");
      await chooseIn(".request-kind", "form");
      await page.replace(rowField(rows.field.nameOf, 1), "a b");
      await page.replace(rowField(rows.field.valueOf, 1), "1&2");
      await page.accessible("the body as a form");
      await page.shot("24-form-light");
      await page.sendByCommand();
      await page.waitForAnswer("200 OK");
      expect((await echoed()).body === "a+b=1%262", "the form did not arrive as it was written");
      await chooseIn(".request-kind", "multipart");
      await page.replace(rowField(rows.part.nameOf, 1), "title");
      await page.replace(rowField(rows.part.valueOf, 1), "Me");
      await page.replace(rowField(rows.part.nameOf, 2), "photo");
      await chooseIn(rowField(rows.part.kindOf, 2), "file");
      await page.replace(rowField(rows.part.fileOf, 2), "gone.png");
      await page.sendByCommand();
      await page.waitFor("the missing file named", `document.querySelector('.tab-panel:not([hidden]) .request-refused')?.textContent === ${JSON.stringify(draft.bodyFile.notThere.replace("{{file}}", "gone.png"))}`);
      await page.accessible("a body in parts, with a file that is not there");
      await page.shot("25-parts-light");
      const before = server.asked("/base/echo");
      await page.replace(rowField(rows.part.fileOf, 2), "photo.png");
      await page.sendByCommand();
      await page.waitFor("the file sent", `!document.querySelector('.tab-panel:not([hidden]) .request-refused')`);
      await page.waitForAnswer("200 OK");
      const { body } = await echoed();
      expect(server.asked("/base/echo") === before + 1, "a request with a missing file was sent");
      expect(body.includes('name="title"\r\n\r\nMe\r\n') && body.includes('name="photo"; filename="photo.png"') && body.includes("not really a picture"), `the parts did not arrive as they were written:\n${body}`);
      await page.press("S", { ctrl: true });
      expect((await waitForFile("shop/orders/first-one.toml", 'type = "multipart"')).includes('file = "photo.png"'), "the parts are not in the file");
      // Bigger than anything that is kept in memory: the file is sent as it is read.
      const big = join(top, "big.bin");
      writeFileSync(big, "");
      truncateSync(big, 1024 ** 3);
      await chooseIn(".request-kind", "file");
      await page.replace(".file-field-name", big);
      await page.accessible("the body in a file");
      await page.shot("26-file-light");
      await page.replace(".request-address", `${server.address}/count`);
      const memory = driver.mostMemory?.();
      await page.sendByCommand();
      await page.waitForAnswer("200 OK");
      expect((await page.shownBody()) === `${1024 ** 3} bytes`, "the big file did not arrive whole");
      if (memory === undefined) log("NOT TESTED here: how much memory the app needed for it");
      else {
        const more = (driver.mostMemory() - memory) / 1024 ** 2;
        log(`1 GB was sent with ${more.toFixed(0)} MB more of memory`);
        expect(more < 64, `sending 1 GB took ${more.toFixed(0)} MB more of memory`);
      }
      rmSync(big);
      await loseTab();
    },
  ],
  [
    "the rows of a table are moved, say what they are for, and are written as text without losing anything",
    async () => {
      const { request, rows } = texts.en;
      const file = "shop/orders/first-one.toml";
      const inFront = ".tab-panel:not([hidden])";
      const names = (expected) => page.waitFor(`the rows ${expected}`, `[...document.querySelectorAll('${inFront} .rows-field-name')].map((field) => field.value).join('|') === ${JSON.stringify(expected)}`);
      const focused = (label) => page.waitFor(`the focus in "${label}"`, `document.activeElement?.getAttribute('aria-label') === ${JSON.stringify(label)}`);
      const lines = (expected) => page.waitFor(`the text ${expected}`, `[...document.querySelectorAll('${inFront} .rows-text .cm-line')].map((line) => line.textContent).join('\\n') === ${JSON.stringify(expected)}`);
      const inDark = async (screen, shot) => {
        await driver.evaluate(`document.documentElement.dataset.theme = 'dark'`);
        await page.accessible(`${screen}, in the dark theme`);
        await page.shot(`${shot}-dark`);
        await driver.evaluate(`document.documentElement.dataset.theme = 'light'`);
      };
      await driver.evaluate(`[...document.querySelectorAll('[role=treeitem]')].find((row) => row.querySelector('.tree-name').textContent === 'First one').click()`);
      await page.waitForTabs(["First one*"]);
      await page.choose(request.sections, "body");
      await names("title|photo|");

      await page.replace(rowField(rows.part.descriptionOf, 2), "Of its cover");
      await driver.pressKey(await page.inFront(rowField(rows.part.moveOf, 2)), "ArrowUp");
      await names("photo|title|");
      await focused(rows.part.moveOf.replace("{{row}}", "1"));
      await page.press("ArrowUp");
      await names("photo|title|");
      await page.accessible("parts that can be moved");
      await page.shot("70-parts-light");
      await inDark("parts that can be moved", "70-parts");

      await page.choose(rows.editedAs, "text");
      await lines("# Of its cover\nphoto: < photo.png\ntitle: Me");
      const editor = await page.inFront(".rows-text .cm-content");
      await driver.typeInto(editor, "// off: no");
      await driver.pressKey(editor, "Enter");
      await driver.typeInto(editor, "long:");
      await driver.pressKey(editor, "Enter");
      await driver.typeInto(editor, "| one");
      await driver.pressKey(editor, "Enter");
      await driver.typeInto(editor, "| two");
      await driver.pressKey(editor, "Enter");
      const text = "// off: no\nlong:\n| one\n| two\n# Of its cover\nphoto: < photo.png\ntitle: Me";
      await lines(text);
      await page.accessible("the parts as text");
      await page.shot("71-parts-text-light");
      await inDark("the parts as text", "71-parts-text");
      await page.choose(rows.editedAs, "table");
      await names("off|long|photo|title|");
      const field = (label, row) => driver.evaluate(`document.querySelector('${inFront} ${rowField(label, row)}').value`);
      expect((await field(rows.part.descriptionOf, 3)) === "Of its cover" && (await field(rows.part.fileOf, 3)) === "photo.png", "the photo is not as it was");
      expect(await driver.evaluate(`document.querySelector('${inFront} ${rowField(rows.part.valueOf, 2)}').readOnly`), "a value of two lines can be written in a field of one");
      await page.choose(rows.editedAs, "text");
      await lines(text);
      await page.choose(rows.editedAs, "table");

      // Dragged from its grip to the upper half of the first row.
      await driver.evaluate(`(() => {
        const at = (selector) => document.querySelector('${inFront} ' + selector).getBoundingClientRect();
        const grip = document.querySelector(${JSON.stringify(await page.inFront(rowField(rows.part.moveOf, 4)))});
        const [from, to] = [grip.getBoundingClientRect(), at('[data-row-index="0"]')];
        const tell = (target, type, y) => target.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, clientX: from.left + 4, clientY: y }));
        tell(grip, 'pointerdown', from.top + 4);
        window.dragging = (type) => tell(window, type, to.top + 4);
      })()`);
      await page.settled();
      await driver.evaluate("window.dragging('pointermove')");
      await page.waitFor("where the row would land", `document.querySelector('${inFront} [data-row-index="0"]').dataset.drop === 'before'`);
      await page.shot("72-parts-dragged-light");
      await driver.evaluate("window.dragging('pointerup')");
      await names("title|off|long|photo|");
      await page.press("S", { ctrl: true });
      const kept = await waitForFile(file, 'description = "Of its cover"');
      const order = ["title", "off", "long", "photo"].map((name) => kept.indexOf(`name = "${name}"`));
      expect(order.every((at, index) => at > (order[index - 1] ?? 0)), `the rows are not in the file in their order:\n${kept}`);
      expect(kept.includes("enabled = false") && kept.includes("photo.png"), `the file lost something:\n${kept}`);

      // The address and the text of its parameters are the same thing too.
      await page.choose(request.sections, "parameters");
      await page.choose(rows.editedAs, "text");
      await page.replace(".request-address", `${server.address}/echo?tag=a+b&tag=%26`);
      await lines("tag: a b\ntag: &");
      const query = await page.inFront(".rows-text .cm-content");
      await driver.typeInto(query, "page: 1 & 2");
      await driver.pressKey(query, "Enter");
      await page.waitFor("the text in the address", `document.querySelector('${inFront} .request-address').value === ${JSON.stringify(`${server.address}/echo?page=1%20%26%202&tag=a+b&tag=%26`)}`);
      await page.accessible("the parameters as text");
      await page.shot("73-parameters-text-light");
      await page.choose(rows.editedAs, "table");
      await names("page|tag|tag|");
      await page.shot("74-parameters-light");
      await loseTab();
    },
  ],
  [
    "a cURL command is pasted as a request, and a request is copied as one without its secrets",
    async () => {
      const { request, curl, code, tabs, palette } = texts.en;
      const address = (what, expected) => page.waitFor(what, `document.querySelector('.tab-panel:not([hidden]) .request-address').value === ${JSON.stringify(expected)}`);
      await page.press("T", { ctrl: true });
      await page.waitForTabs(["New request 1*"]);
      await pasteInAddress(`curl '${server.address}/echo?page=1' \\\n  -H 'Authorization: Bearer hunter2' \\\n  --data-raw '{"password": "hunter3", "it'\\''s": "ñ"}' \\\n  -H 'Content-Type: application/json' --insecure --compressed`);
      await address("the command as a request", `${server.address}/echo?page=1`);
      await page.waitForTabs(["New request 1*"]);
      await page.waitFor("what was left out", `[...document.querySelectorAll('.tab-panel:not([hidden]) .request-notice li')].map((item) => item.textContent).join('|') === ${JSON.stringify(`--insecure ${curl.why.unsafe}`)}`);
      await page.accessible("a request made from a command");
      await page.shot("27-pasted-light");
      expect(server.asked("/echo") === 0, "pasting a command sent something");
      await page.sendByCommand();
      await page.waitForAnswer("200 OK");
      const { method, headers, body } = await echoed();
      expect(method === "POST" && headers.includes("Bearer hunter2") && body === `{"password": "hunter3", "it's": "ñ"}`, `the server got ${method} ${headers.join(" ")} ${body}`);
      // Beside one that has something, it opens another. This one is not a command.
      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), palette.commands.paste_curl);
      await page.press("Enter");
      await page.waitForDialog(curl.pasteTitle);
      await driver.typeInto(await page.field(curl.command), "wget https://a.test");
      await page.clickButton(curl.pasteConfirm);
      await page.waitFor("why it is not read", `document.querySelector('dialog[open] .dialog-error')?.textContent === ${JSON.stringify(curl.not.anotherCommand)}`);
      await page.accessible("the dialog that takes a command");
      await page.shot("28-paste-light");
      await page.press("Escape");
      await page.waitForNoDialog();
      await pasteInAddress("curl https://a.test/two");
      await page.waitForTabs(["New request 1", "New request 2*"]);
      await address("the second command", "https://a.test/two");
      await loseTab();
      await page.waitForTabs(["New request 1*"]);

      // What the person has in the clipboard is not the test's to change.
      await driver.evaluate(`Object.defineProperty(navigator.clipboard, 'writeText', { configurable: true, value: async (text) => { window.copiedBySmoke = text; } })`);
      await driver.evaluate(`document.querySelector('.tab').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 300, clientY: 60 }))`);
      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.mark("the menu's item", `[...document.querySelectorAll('[role=menuitem]')].find((item) => item.textContent === ${JSON.stringify(tabs.copyCurl)})`))}).click()`);
      await page.waitForDialog(curl.copyTitle);
      const shown = "document.querySelector('dialog[open] textarea').value";
      await page.waitFor("the command", `${shown}.includes('curl')`);
      await driver.evaluate(`document.querySelector('dialog[open] [data-value=bash]').click()`);
      await page.waitFor("the command for Bash", `${shown}.startsWith(${JSON.stringify(`curl '${server.address}/echo?page=1' \\\n`)})`);
      expect(!(await driver.evaluate(shown)).includes("hunter"), "a secret is in the copy");
      await page.waitFor("what was hidden", `document.querySelector('dialog[open] .field-help').textContent.includes('Authorization, password')`);
      await page.accessible("the dialog that copies a request");
      await page.shot("29-copy-light");
      await page.clickButton(curl.copy);
      await page.waitFor("that it was copied", `document.querySelector('dialog[open] .dialog-done').textContent === ${JSON.stringify(curl.copied)}`);
      const command = await driver.evaluate("window.copiedBySmoke");
      expect(command.includes("--header 'Authorization: Bearer HIDDEN'") && command.includes(`"it'\\''s": "ñ"`), `what was copied is\n${command}`);
      await driver.evaluate(`document.querySelector('dialog[open] input[type=checkbox]').click()`);
      await page.waitFor("the command with its secrets", `${shown}.includes('hunter2') && ${shown}.includes('hunter3')`);
      await page.press("Escape");
      await page.waitForNoDialog();

      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), palette.commands.copy_as_code);
      await page.press("Enter");
      await page.waitForDialog(code.title);
      await page.waitFor("the code in Python", `${shown}.startsWith('import requests')`);
      await page.waitFor("what was hidden from the code", `document.querySelector('dialog[open] .field-help').textContent.includes('Authorization, password')`);
      expect(!(await driver.evaluate(shown)).includes("hunter"), "a secret is in the code");
      await page.accessible("the dialog that copies a request as code");
      await page.shot("30-code-light");
      for (const [language, start] of [
        ["go", "package main"],
        ["http", "POST /echo?page=1 HTTP/1.1"],
        ["agent", "Send this HTTP request once"],
        // Written for this system's shell.
        ["wget", "--output-document=-"],
      ]) {
        await driver.evaluate(`(() => { const e = document.querySelector('dialog[open] select');
          Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(e, ${JSON.stringify(language)});
          e.dispatchEvent(new Event('change', { bubbles: true })); })()`);
        await page.waitFor(`the code for ${language}`, `${shown}.includes(${JSON.stringify(start)})`);
      }
      await page.clickButton(curl.copy);
      await page.waitFor("that the code was copied", `document.querySelector('dialog[open] .dialog-done').textContent === ${JSON.stringify(curl.copied)}`);
      expect((await driver.evaluate("window.copiedBySmoke")).includes("--output-document=-"), "the code was not copied");
      await page.press("Escape");
      await page.waitForNoDialog();
      await page.choose(request.sections, "headers");
      await loseTab();
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
    },
  ],
  [
    "a request is sent in an environment, which asks for its secret and before a change",
    async () => {
      const { request, environment, variables, ask, dialog, inEnvironment, palette, tree } = texts.en;
      const file = join(personal, "environments/shop.toml");
      const picker = (name) => page.waitFor(`the environment ${name}`, `document.querySelector('.tab-panel:not([hidden]) .environment-name')?.textContent === ${JSON.stringify(name)}`);
      const refused = (text) => page.waitFor("why it is not sent", `document.querySelector('.tab-panel:not([hidden]) .request-refused')?.textContent === ${JSON.stringify(text)}`);
      const variable = (name, worth) =>
        page.waitFor(`${name} worth ${worth}`, `[...document.querySelectorAll('.tab-panel:not([hidden]) .rows tbody tr')].some((row) => row.cells[0].textContent === ${JSON.stringify(name)} && row.cells[1].textContent === ${JSON.stringify(worth)})`);
      const choosePlace = async (row, value) =>
        driver.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(rowField(environment.placeOf, row))});
          Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(e, ${JSON.stringify(value)});
          e.dispatchEvent(new Event('change', { bubbles: true })); })()`);
      const secret = async () => {
        await page.waitForDialog(ask.secretsTitle);
        await page.fill("token", "hunter2");
      };

      await page.press("T", { ctrl: true });
      await page.replace(".request-address", "{{base}}/guarded?token={{token}}");
      await picker(environment.none);
      await page.choose(request.sections, "variables");
      await variable("base", variables.none);
      await page.sendByCommand();
      await refused(texts.en.draft.variable.replace("{{name}}", "base"));
      await page.press("E", { ctrl: true });
      await page.waitFor("the menu", `document.querySelector('[role=menu]')`);
      await page.clickButton(environment.new);
      await page.waitForDialog(environment.newTitle);
      await page.fill(dialog.name, "Shop");
      await page.press("Enter");
      await page.waitForDialog(environment.editTitle.replace("{{name}}", "Shop"));
      await page.select(environment.type, "prod");
      await page.replaceIn(rowField(environment.nameOf, 1), "base");
      await page.replaceIn(rowField(environment.valueOf, 1), server.address);
      await page.replaceIn(rowField(environment.nameOf, 2), "token");
      // Never the keychain: this machine's is the person's.
      await choosePlace(2, "prompt");
      await page.accessible("the dialog of an environment");
      await page.shot("32-environment-light");
      const press = (selector) => driver.evaluate(`document.querySelector('dialog[open] .field-group ${selector}').click()`);
      await press("summary");
      await press("input[type=checkbox]");
      await page.waitFor("what not verifying means", `document.querySelector('dialog[open] .field-group .field-error')?.textContent === ${JSON.stringify(texts.en.unverified.why)}`);
      await page.accessible("the certificates of an environment");
      await page.shot("37-certificates-light");
      await press("input[type=checkbox]");
      await page.clickButton(environment.save);
      await page.waitForNoDialog();
      const said = readFileSync(file, "utf8");
      expect(said.includes('env = "prod"') && said.includes('secret = "prompt"'), `the environment is\n${said}`);
      await variable("base", server.address);
      await variable("token", variables.secret.replace("{{reference}}", "prompt"));
      await page.accessible("the variables of a request");
      await page.choose(request.sections, "preview");
      const seen = `document.querySelector('.tab-panel:not([hidden]) .answer-page')?.textContent`;
      await page.waitFor("what would be sent", `${seen}?.includes(${JSON.stringify(`${server.address}/guarded?token={{token}}`)}) && ${seen}.includes('User-Agent')`);
      await page.accessible("what a request would send");
      await page.shot("50-preview-light");
      await page.choose(request.sections, "headers");
      await page.waitFor("the headers that the app adds", `[...document.querySelectorAll('.tab-panel:not([hidden]) .rows-caption')].some((one) => one.textContent === ${JSON.stringify(texts.en.preview.also)})`);
      await page.accessible("the headers that go with a request");
      expect(server.asked("/guarded") === 0, "seeing what would be sent sent it");

      await page.sendByCommand();
      await secret();
      await page.accessible("the question for a secret");
      await page.shot("33-secret-light");
      expect(server.asked("/guarded") === 0, "it was sent before its secret was typed");
      await page.press("Enter");
      await page.waitForNoDialog();
      await page.waitForAnswer("200 OK");
      const { url } = await echoed();
      expect(url === "/guarded?token=hunter2", `the server was asked for ${url}`);

      await chooseIn(".request-method", "DELETE");
      await page.sendByCommand();
      await secret();
      await page.press("Enter");
      await page.waitForDialog(ask.confirm.replace("{{method}}", "DELETE"));
      await page.waitFor("the focus in what sends nothing", `document.activeElement?.textContent === ${JSON.stringify(ask.dismiss)}`);
      await page.accessible("the question before a change in production");
      await page.shot("34-confirm-light");
      await page.press("Escape");
      await page.waitForNoDialog();
      expect(server.asked("/guarded") === 1, "it was sent without a yes");
      await page.sendByCommand();
      await secret();
      await page.press("Enter");
      await page.waitForDialog(ask.confirm.replace("{{method}}", "DELETE"));
      // Somebody else changes where it goes, after it was asked about.
      writeFileSync(file, said.replace(server.address, `${server.address}/elsewhere`));
      await page.clickButton(ask.confirm.replace("{{method}}", "DELETE"));
      await refused(inEnvironment.changed);
      writeFileSync(file, said);
      await page.sendByCommand();
      await secret();
      await page.press("Enter");
      await page.waitForDialog(ask.confirm.replace("{{method}}", "DELETE"));
      await page.clickButton(ask.confirm.replace("{{method}}", "DELETE"));
      await page.waitForNoDialog();
      await page.waitForAnswer("200 OK");
      expect(server.asked("/guarded") === 2 && server.asked("/elsewhere/guarded") === 0, "it was not sent once, where it was asked about");
      expect(!readFileSync(file, "utf8").includes("hunter"), "a secret is in the environment's file");

      // Its cookies are kept only after a yes, which is not given: the keychain is the person's.
      const { cookies } = texts.en;
      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), palette.commands.show_cookies);
      await page.press("Enter");
      await page.waitForDialog(cookies.title.replace("{{name}}", "Shop"));
      const keeps = `[...document.querySelectorAll('dialog[open] label')].find((one) => one.textContent === ${JSON.stringify(cookies.keep)})?.control`;
      await page.waitFor("whether its cookies are kept", `${keeps}?.checked === false`);
      await page.accessible("the choice of keeping cookies");
      await page.shot("54-keep-cookies-light");
      await driver.evaluate(`${keeps}.click()`);
      await page.waitForDialog(cookies.keepTitle.replace("{{name}}", "Shop"));
      await page.accessible("the question before cookies are kept");
      await page.shot("54-keep-cookies-ask-light");
      await page.press("Escape");
      await page.waitForDialog(cookies.title.replace("{{name}}", "Shop"));
      await page.waitFor("that they are not kept", `${keeps}?.checked === false`);
      expect(!existsSync(join(personal, "api/cookies")), "cookies are kept without a yes");
      await page.press("Escape");
      await page.waitForNoDialog();

      // Its server is not verified: it is said before it is sent, and of the send itself.
      const marks = (where, count) => page.waitFor(`${count} marks in ${where}`, `document.querySelectorAll('.tab-panel:not([hidden]) ${where} .unverified-mark').length === ${count}`);
      await marks(".answer-bar", 0);
      writeFileSync(file, `${said.replace(server.address, server.address.replace("http:", "https:"))}\n[tls]\nverify = false\n`);
      await chooseIn(".request-method", "GET");
      await page.sendByCommand();
      await page.waitForDialog(ask.secretsTitle);
      await page.waitFor("what is not verified, before its secret is typed", `document.querySelector('dialog[open]').textContent.includes(${JSON.stringify(texts.en.unverified.why)})`);
      await page.fill("token", "hunter2");
      await page.press("Enter");
      await page.waitForNoDialog();
      // That server has no TLS: what fails is marked too.
      await marks(".answer-bar", 1);
      await page.waitFor("the failure", `document.querySelector('.tab-panel:not([hidden]) .answer-problem')`);
      await marks(".answer-bar", 1);
      await page.accessible("a send that is not verified");
      await page.shot("36-unverified-light");
      writeFileSync(file, said);

      await page.press("E", { ctrl: true });
      await page.waitFor("the menu", `document.querySelector('[role=menu]')`);
      await page.accessible("the menu of the environments");
      await page.shot("35-environments-light");
      await page.press("Escape");
      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), palette.commands.delete_environment);
      await page.press("Enter");
      await page.waitForDialog(tree.deleteTitle.replace("{{name}}", "Shop"));
      await page.clickButton(tree.delete);
      await picker(environment.none);
      expect(!existsSync(file), "the environment is still there");
      await loseTab();
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
    },
  ],
  [
    "an environment is copied without its secrets, looked through, and seen beside the others",
    async () => {
      const { environment, dialog } = texts.en;
      const ofEnvironments = (name) => join(personal, "environments", `${name}.toml`);
      const says = (name, type, variables) => writeFileSync(ofEnvironments(name.toLowerCase()), `schema_version = 1\nname = "${name}"\nenv = "${type}"\n\n[variables]\n${variables.join("\n")}\n`);
      mkdirSync(join(personal, "environments"), { recursive: true });
      says("Local", "dev", ['base = "http://127.0.0.1:8080"', 'page = "1"', 'region = "eu-west-1"', 'token = { secret = "prompt" }']);
      says("Staging", "staging", ["# Where the shop is tried", 'base = "https://staging.shop.test"', 'password = "hunter2"', 'page = "1"', 'item10 = "ten"', 'item9 = "nine"', 'token = { secret = "prompt" }']);
      const original = readFileSync(ofEnvironments("staging"), "utf8");
      await page.press("T", { ctrl: true });
      await page.comeBack();
      const openMenu = async () => {
        await page.press("E", { ctrl: true });
        await page.waitFor("the menu", `document.querySelector('[role=menu]')`);
      };
      await openMenu();
      const staging = await page.mark("the environment", `[...document.querySelectorAll('[role=menuitemradio]')].find((one) => one.textContent.includes('Staging'))`);
      await driver.evaluate(`document.querySelector(${JSON.stringify(staging)}).click()`);
      await page.waitFor("the environment chosen", `document.querySelector('.tab-panel:not([hidden]) .environment-name')?.textContent === 'Staging'`);

      await openMenu();
      await page.accessible("the menu of an environment that can be copied");
      await page.shot("90-environment-menu-light");
      await page.clickButton(environment.duplicate.replace("{{name}}", "Staging"));
      await page.waitForDialog(environment.duplicateTitle.replace("{{name}}", "Staging"));
      await page.waitForFocus("the copy's name", `e.value === ${JSON.stringify(texts.en.tree.copyName.replace("{{name}}", "Staging"))}`);
      for (const help of [environment.copySecretsHelp, environment.copyWritten]) await page.waitForDialog(help.replace("{{names}}", "password"));
      expect(await driver.evaluate("document.querySelector('dialog[open] input[type=checkbox]').checked === false"), "the secrets go with the copy unless the person says no");
      await page.accessible("the question before an environment is copied");
      await page.shot("91-duplicate-light");
      await page.fill(dialog.name, "Smoke test copy");
      await page.press("Enter");
      await page.waitForDialog(environment.editTitle.replace("{{name}}", "Smoke test copy"));
      const copy = readFileSync(ofEnvironments("smoke-test-copy"), "utf8");
      expect(!copy.includes("hunter2") && copy.includes('password = { secret = "keychain" }') && copy.includes('env = "staging"') && !copy.includes("#"), `the copy is\n${copy}`);
      expect(readFileSync(ofEnvironments("staging"), "utf8") === original, "the one that was copied has changed");
      // Nobody has that entry of the keychain: it is only looked for. Linux's machine has no
      // keychain, and what cannot be looked for is not said to be missing.
      if (process.platform !== "linux") {
        await page.waitForDialog(environment.missing.replace("{{names}}", "password"));
        expect(await driver.evaluate(`document.querySelector(${JSON.stringify(rowField(environment.valueOf, 5))}).placeholder === ${JSON.stringify(environment.lacking)}`), "its row does not say that it is missing");
      }
      await page.accessible("a copy that lacks a secret");
      await page.shot("92-copy-lacks-light");

      const names = () => driver.evaluate("[...document.querySelectorAll('dialog[open] .rows tbody tr')].map((row) => row.querySelector('input').value).filter((name) => name !== '')");
      const seen = async (expected, what) => {
        const now = await names();
        expect(JSON.stringify(now) === JSON.stringify(expected), `${what}: ${now.join(", ")}`);
      };
      const field = "dialog[open] .tree-filter-field";
      const found = (count) => page.waitForDialog(environment.found.replace("{{count}}", count).replace("{{total}}", 6));
      const place = () => driver.evaluate(`document.querySelector(${JSON.stringify(field)}).getBoundingClientRect().top`);
      const wasAt = await place();
      await page.replaceIn(field, "IT em");
      await found(2);
      expect((await place()) === wasAt, "the field moves while it is written in");
      await seen(["item10", "item9"], "what is looked for");
      await page.accessible("the variables that are looked for");
      await page.shot("93-search-variables-light");
      // Neither key does what it does in the rest of the dialog, which is still there.
      await page.press("Enter");
      await page.press("Escape");
      await page.waitFor("nothing looked for", `document.querySelector(${JSON.stringify(field)})?.value === ''`);
      const sort = async (way) => {
        await page.clickButton(texts.en.rows.name);
        await page.waitFor(`the names ${way}`, `document.querySelector('dialog[open] thead th').ariaSort === ${JSON.stringify(way)}`);
      };
      await sort("ascending");
      await seen(["base", "item9", "item10", "page", "password", "token"], "the names in order");
      await sort("descending");
      await seen(["token", "password", "page", "item10", "item9", "base"], "the names the other way round");
      await page.accessible("the variables in order");
      await page.shot("94-sorted-variables-light");
      expect((await page.walk("the dialog of an environment")) > 20, "Tab does not go through the whole dialog");
      await page.replaceIn(rowField(environment.valueOf, 3), "2");
      await page.clickButton(environment.save);
      await page.waitForNoDialog();
      const after = readFileSync(ofEnvironments("smoke-test-copy"), "utf8");
      expect(after === copy.replace('page = "1"', 'page = "2"'), `more than what was written has changed:\n${after}`);

      await byPalette(texts.en, "compare_environments");
      await page.waitForDialog(environment.compareTitle);
      await page.waitFor("the columns", "document.querySelectorAll('dialog[open] thead th').length === 4");
      const table = await inTable();
      const row = (name) => JSON.stringify(table.find(([first]) => first === name)?.slice(1));
      expect(table[0].slice(1).every((head, at) => head.startsWith(["Local", "Smoke test copy", "Staging"][at])), `the columns are ${table[0].join(", ")}`);
      expect(row("region") === JSON.stringify(["eu-west-1", environment.notThere, environment.notThere]), `the region is ${row("region")}`);
      expect(row("token") === JSON.stringify(Array(3).fill(environment.secretAsked)), `the token is ${row("token")}`);
      if (process.platform !== "linux") expect(JSON.parse(row("password"))[1] === environment.secretMissing, `the password is ${row("password")}`);
      expect(!JSON.stringify(table).includes("hunter2"), "a secret is shown");
      await page.accessible("the environments beside each other");
      await page.shot("95-compare-light");
      await page.walk("the environments beside each other");
      await page.clickButton(dialog.close);
      await page.waitForNoDialog();
      for (const name of ["local", "staging", "smoke-test-copy"]) rmSync(ofEnvironments(name));
      await page.comeBack();
      await openMenu();
      await page.clickButton(environment.none);
      await page.press("W", { ctrl: true });
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
    },
  ],
  [
    "variables and headers are completed while they are written, and one is seen and changed in its place, among 1,000",
    async () => {
      const { request, environment, variables, dialog, palette, rows, auth, codeMirror, ask } = texts.en;
      const file = join(personal, "environments/thousand.toml");
      const many = Array.from({ length: 1_000 }, (_, n) => `var-${String(n).padStart(4, "0")} = "value ${n}"\n`).join("");
      mkdirSync(join(personal, "environments"), { recursive: true });
      writeFileSync(file, `schema_version = 1\nname = "Thousand"\n[variables]\nhost = "${server.address}"\npassword = "hunter3"\ntoken = { secret = "prompt" }\n${many}`);
      const front = (selector) => `document.querySelector(${JSON.stringify(`.tab-panel:not([hidden]) ${selector}`)})`;
      const choices = "[...document.querySelectorAll('.completions [role=option]')]";
      const offered = (what, count) => page.waitFor(what, `${choices}.length === ${count} && ${choices}[0].ariaSelected === 'true'`);
      const holds = (selector, text) => page.waitFor(`${text} in ${selector}`, `${front(selector)}?.value === ${JSON.stringify(text)} && !document.querySelector('.completions')`);
      const type = async (selector, text) => driver.typeInto(await page.inFront(selector), text);
      const runCommand = async (title) => {
        await page.press("P", { ctrl: true, shift: true });
        await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), title);
        await page.press("Enter");
      };
      const card = (text) => page.waitFor(`the card saying ${text}`, `document.querySelector('.variable-card')?.textContent.includes(${JSON.stringify(text)})`);
      const noCard = () => page.waitFor("no card", "!document.querySelector('.variable-card')");

      await page.comeBack();
      await page.press("T", { ctrl: true });
      await page.press("E", { ctrl: true });
      await page.waitFor("the environment in the menu", `[...document.querySelectorAll('[role=menuitemradio]')].some((one) => one.textContent.includes('Thousand'))`);
      await driver.evaluate(`[...document.querySelectorAll('[role=menuitemradio]')].find((one) => one.textContent.includes('Thousand')).click()`);
      await page.waitFor("the environment", `${front(".environment-name")}?.textContent === 'Thousand'`);

      // The address, from the keyboard. What is not in sight is counted.
      await page.replace(".request-address", "{{");
      await offered("the first ones", 50);
      await page.waitFor("how many there are", `document.querySelector('.completions-more')?.textContent.includes('1125')`);
      await page.accessible("the list of variables");
      await type(".request-address", "ho");
      await offered("the one with that name", 1);
      await page.shot("55-variables-light");
      await page.press("Enter");
      await holds(".request-address", "{{host}}");
      await type(".request-address", "/echo?p={{pass");
      await offered("a variable that may be a secret", 1);
      expect(!(await driver.evaluate("document.querySelector('.completions').textContent")).includes("hunter"), "the list shows what may be a secret");
      await page.press("Escape");
      await page.waitFor("the list closed", "!document.querySelector('.completions')");
      // What is made up when it is sent is offered after a dollar, with what it could be.
      await page.replace(".request-address", "{{host}}/echo?id={{$gui");
      await offered("what makes up an id", 1);
      await page.press("Enter");
      await holds(".request-address", "{{host}}/echo?id={{$guid}}");
      // The parameters have it too.
      await page.waitFor("its color", `document.querySelectorAll('.tab-panel:not([hidden]) .code-variable').length === 3 && ${front(".code-variable-without")} === null`);
      await page.replace(".request-address", "{{host}}/{{nobody}}");
      await page.waitFor("the one without a value, in another color", `document.querySelectorAll('.tab-panel:not([hidden]) .code-variable').length === 2 && ${front(".code-variable-without")}?.textContent === '{{nobody}}'`);
      await page.waitFor("the same, said", `(${front(".request-address")}.getAttribute('aria-describedby') ?? '').split(' ').some((id) => document.getElementById(id)?.textContent === ${JSON.stringify(variables.without.replace("{{names}}", "nobody"))})`);
      // What is colored is over what is written, letter over letter.
      const apart = await driver.evaluate(`(() => { const field = ${front(".request-address")}; const drawn = ${front(".variable-field-text")};
        const canvas = document.createElement('canvas').getContext('2d'); const style = getComputedStyle(field); canvas.font = style.font;
        const left = field.getBoundingClientRect().left + parseFloat(style.borderLeftWidth) + parseFloat(style.paddingLeft);
        const box = drawn.getBoundingClientRect();
        return Math.max(Math.abs(box.left - left), Math.abs(box.width - canvas.measureText(field.value).width)); })()`);
      expect(apart < 1, `the colors are ${apart} px away from what is written`);
      await page.accessible("an address with variables");
      await page.shot("56-variable-colors-light");

      // One without a value is given one from its card, without leaving the address.
      await driver.evaluate(`(() => { const field = ${front(".request-address")}; field.focus(); field.setSelectionRange(12, 12); })()`);
      await page.press(".", { ctrl: true });
      await card(variables.none);
      await page.waitFor("the focus in the card", `document.activeElement?.closest('.variable-card')`);
      await page.accessible("the card of a variable");
      await page.shot("57-variable-card-light");
      await page.press("Escape");
      await noCard();
      await page.waitFor("the focus back in the address", `document.activeElement === ${front(".request-address")}`);
      await page.press(".", { ctrl: true });
      await page.clickButton(variables.give);
      await driver.typeInto(await page.mark("the value's field", "document.querySelector('.variable-card input')"), "echo");
      await page.press("Enter");
      await noCard();
      expect(readFileSync(file, "utf8").includes('nobody = "echo"'), "the value is not in the environment's file");
      await page.waitFor("every variable with a value", `!${front(".code-variable-without")}`);

      // The pointer on one shows it, and leaving takes it away.
      const point = (name) => driver.evaluate(`(() => { const box = [...document.querySelectorAll('.tab-panel:not([hidden]) .code-variable')].find((one) => one.textContent === ${JSON.stringify(name)})?.getBoundingClientRect();
        ${front(".request-address")}.dispatchEvent(new MouseEvent('mousemove', { bubbles: true, clientX: box ? box.left + 5 : 0, clientY: box ? box.top + 5 : 0 })); })()`);
      await point("{{host}}");
      await card(server.address);
      await point("");
      await noCard();
      await driver.evaluate(`(() => { const field = ${front(".request-address")}; const box = field.getBoundingClientRect(); field.setSelectionRange(0, 4); field.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: box.left + 20, clientY: box.top + 5 })); })()`);
      await page.waitFor("the menu of the field", `document.querySelector('[role=menu]')?.textContent.includes(${JSON.stringify(variables.see.replace("{{name}}", "host"))})`);
      await page.accessible("the menu of a field");
      await page.press("Escape");

      // A header, by its name and by what it usually says.
      await page.choose(request.sections, "headers");
      const [name, value] = [rowField(rows.header.nameOf, 1), rowField(rows.header.valueOf, 1)];
      await type(name, "content-ty");
      await offered("the header with that name", 1);
      await page.press("Tab");
      await holds(name, "Content-Type");
      await type(value, "text/pl");
      await offered("what it usually says", 1);
      await page.shot("58-headers-light");
      await page.press("Enter");
      await holds(value, "text/plain");
      await type(rowField(rows.header.nameOf, 2), "X-Trace");
      await type(rowField(rows.header.valueOf, 2), "trace-{{var-0999");
      await offered("a variable in a header", 1);
      await page.press("Enter");
      await holds(rowField(rows.header.valueOf, 2), "trace-{{var-0999}}");

      // What is written becomes a variable, and its name takes its place.
      await type(rowField(rows.header.nameOf, 3), "X-Team");
      const third = rowField(rows.header.valueOf, 3);
      await type(third, "red $5 team");
      const makeVariable = async (name) => {
        await driver.evaluate(`(() => { const field = ${front(third)}; field.focus(); field.setSelectionRange(0, 6); })()`);
        await runCommand(palette.commands.make_variable);
        await page.waitForDialog(variables.makeTitle);
        await page.fill(dialog.name, name);
      };
      // Makes it, does `meanwhile` while the app has not answered to `command`, and lets it go on.
      // It ends once the page has the answer, however long that takes, and has done what it does
      // with it at once.
      const whileHeld = async (command, meanwhile) => {
        await driver.evaluate(`void (() => {
          const real = window.realFetch = window.fetch;
          window.isHeld = window.isAnswered = false;
          window.fetch = async (...asked) => {
            if (window.isHeld || !String(asked[0]).includes('${command}')) return real.apply(window, asked);
            window.isHeld = true;
            await new Promise((go) => { window.letGo = go; });
            const answer = await real.apply(window, asked);
            for (const how of ['json', 'text', 'arrayBuffer']) {
              const read = answer[how].bind(answer);
              answer[how] = async () => { const said = await read(); setTimeout(() => { window.isAnswered = true; }); return said; };
            }
            return answer;
          };
        })()`);
        await page.press("Enter");
        await page.waitFor(`${command} to be asked for`, "window.isHeld === true");
        await meanwhile();
        await driver.evaluate("void window.letGo()");
        await page.waitFor(`the answer to ${command}`, "window.isAnswered === true");
        await driver.evaluate("new Promise((next) => requestAnimationFrame(() => setTimeout(() => { window.fetch = window.realFetch; next(true); })))");
      };
      const cancel = async () => {
        await page.clickButton(dialog.cancel);
        await page.waitForNoDialog();
      };
      const lost = (name) => variables.notWritten.replace("{{name}}", name).replace("{{written}}", `{{${name}}}`);
      const isLostSaid = `[...document.querySelectorAll('.notice')].some((one) => one.textContent.includes(${JSON.stringify(lost("zzz"))}))`;
      // Cancelled while it is being saved, the variable is there and the window says so. The text
      // stays, and so does the focus where the person went.
      await makeVariable("zzz");
      await whileHeld("save_environment", async () => {
        await cancel();
        await driver.evaluate(`${front(rowField(rows.header.nameOf, 3))}.focus()`);
      });
      await page.waitFor("that the variable was not written", isLostSaid);
      await holds(third, "red $5 team");
      expect(await driver.evaluate(`document.activeElement === ${front(rowField(rows.header.nameOf, 3))}`), "the text took the focus from another field");
      // A `$` alone would start a variable of the computer.
      expect(readFileSync(file, "utf8").includes('zzz = "red $$5"'), "the variable was not made");
      // Before it is saved, nothing is made, and there is nothing to say.
      await driver.evaluate(`void (() => {
        const real = window.unwatchedFetch = window.fetch;
        window.saved = [];
        window.fetch = (...asked) => {
          if (String(asked[0]).includes('save_environment')) window.saved.push(String(asked[1]?.body));
          return real.apply(window, asked);
        };
      })()`);
      const isSaved = (name) => driver.evaluate(`window.saved.some((one) => one.includes(${JSON.stringify(name)}))`);
      const isNotMade = async () => expect(!(await isSaved("yyy")) && !readFileSync(file, "utf8").includes("yyy"), "a variable was made after it was cancelled");
      await makeVariable("yyy");
      await whileHeld("open_environment", cancel);
      await isNotMade();
      await holds(third, "red $5 team");
      expect(!(await driver.evaluate("document.querySelector('.notice') !== null")), "something is said of what was cancelled before it was made");
      // The text changes under the dialog: it is not written over, and the dialog says so.
      await makeVariable("xxx");
      await whileHeld("save_environment", async () => {
        await driver.evaluate(`(() => { const field = ${front(third)}; Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(field, 'blue team'); field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
      });
      await page.waitFor("that the variable was not written", `document.querySelector('dialog[open] .dialog-error')?.textContent.includes(${JSON.stringify(lost("xxx"))})`);
      // This one was made later and the same way, and it is saved. So the one that was cancelled
      // would be too by now, however long the app waits before it saves one.
      expect(await isSaved("xxx"), "what is saved is not seen, so nothing was tried");
      await isNotMade();
      await driver.evaluate("void (window.fetch = window.unwatchedFetch)");
      await cancel();
      await holds(third, "blue team");
      await page.replace(third, "red $5 team");
      await driver.evaluate(`(() => { const field = ${front(third)}; field.focus(); field.setSelectionRange(0, 6); })()`);
      await runCommand(palette.commands.make_variable);
      await page.waitForDialog(variables.makeTitle);
      await page.waitFor("the name it is offered", "document.activeElement?.value === 'x-team'");
      await page.accessible("the dialog that makes a variable");
      await page.shot("59-make-variable-light");
      await page.fill(dialog.name, "host");
      await page.waitFor("that the name is taken", `document.querySelector('dialog[open] .field-error')?.textContent === ${JSON.stringify(variables.exists.replace("{{name}}", "host"))}`);
      await page.fill(dialog.name, "color");
      // As on a busy machine, where a frame can come before React draws: the text has to change
      // all the same. What is asked for inside one waits for a real one.
      await driver.evaluate(`void (() => {
        const real = window.realFrame = window.requestAnimationFrame;
        let inside = false;
        window.requestAnimationFrame = (act) => {
          if (inside) return real.call(window, act);
          inside = true;
          try { act(performance.now()); } finally { inside = false; }
          return 0;
        };
      })()`);
      await page.press("Enter");
      await page.waitForNoDialog();
      await driver.evaluate("void (window.requestAnimationFrame = window.realFrame)");
      await holds(third, "{{color}} team");

      // The authentication: which variable has the secret is seen, and what it is, never.
      await page.choose(request.sections, "auth");
      await chooseIn(`[aria-label="${auth.kind}"]`, "bearer");
      await type(".request-auth .field input", "{{tok");
      await offered("the secret, by its name", 1);
      await page.press("Enter");
      await holds(".request-auth .field input", "{{token}}");
      await page.press(".", { ctrl: true });
      await card(variables.secret.replace("{{reference}}", "prompt"));
      await page.waitFor("the way to where it is", `document.querySelector('.variable-card button')?.textContent === ${JSON.stringify(variables.editEnvironment)}`);
      await page.press("Escape");

      // A signature has several: each one that is a secret is seen by its variable alone.
      const kind = `[aria-label="${auth.kind}"]`;
      const signs = (at) => `.request-auth .field:nth-of-type(${at}) input`;
      await chooseIn(kind, "aws");
      for (const [at, text] of ["{{token}}", "typed-by-hand", "{{token}}", "eu-west-1", "s3"].entries()) {
        await type(signs(at + 1), text);
        if (text.startsWith("{{")) await page.press("Escape");
        await holds(signs(at + 1), text);
      }
      await page.waitFor("only what is typed hidden", `[...document.querySelectorAll('.tab-panel:not([hidden]) .request-auth .field input')].map((one) => one.type).join() === 'text,password,text,text,text'`);
      for (const theme of ["dark", "light"]) {
        await driver.evaluate(`document.documentElement.dataset.theme = '${theme}'`);
        await page.accessible(`what signs a request, in the ${theme} theme`);
        await page.shot(`90-auth-aws-${theme}`);
      }
      // Another type keeps what was written for it.
      await chooseIn(kind, "bearer");
      await holds(".request-auth .field input", "{{token}}");

      // The parameters, and the body.
      await page.choose(request.sections, "parameters");
      await type(rowField(rows.parameter.nameOf, 1), "page");
      await type(rowField(rows.parameter.valueOf, 1), "{{var-0007");
      await offered("a variable in a parameter", 1);
      await page.press("Enter");
      await holds(rowField(rows.parameter.valueOf, 1), "{{var-0007}}");
      await chooseIn(".request-method", "POST");
      await page.choose(request.sections, "body");
      await page.write('{"id": {{var-0042');
      await page.waitFor("the editor's list", `document.querySelector('.cm-tooltip-autocomplete li[aria-selected]')?.textContent.startsWith('var-0042')`);
      expect((await driver.evaluate("document.querySelector('.cm-tooltip-autocomplete ul').ariaLabel")) === codeMirror.Completions, "the editor's list has not its name");
      await page.accessible("the editor's list of variables");
      await page.shot("60-editor-variables-light");
      await page.press("Enter");
      await page.write("}");
      await page.waitForEditor('{"id": {{var-0042}}}');
      await page.waitFor("the variable colored in the editor", `${front(".cm-content .code-variable")}?.textContent === '{{var-0042}}'`);
      await page.sendByCommand();
      await page.waitForDialog(ask.secretsTitle);
      await page.fill("token", "hunter2");
      await page.press("Enter");
      await page.waitForNoDialog();
      await page.waitForAnswer("200 OK");
      const sent = await echoed();
      const header = (name) => sent.headers[sent.headers.findIndex((one) => one.toLowerCase() === name) + 1];
      expect(sent.url === "/echo?page=value%207" && sent.body === '{"id": value 42}', `the server got ${sent.url} ${sent.body}`);
      expect(header("x-trace") === "trace-value 999" && header("x-team") === "red $5 team" && header("content-type") === "text/plain", `the server got ${sent.headers.join(", ")}`);

      // Writing is as quick with them all: from the letter to what it draws, the list too.
      const typed = () => driver.evaluate(`(async () => {
        const field = ${front(".request-address")};
        const times = [];
        field.focus();
        for (const text of ['{{', 'v', 'a', 'r', '-', '0', '1', '2', '3']) {
          await new Promise((next) => requestAnimationFrame(() => setTimeout(next)));
          field.setSelectionRange(field.value.length, field.value.length);
          const start = performance.now();
          document.execCommand('insertText', false, text);
          field.getBoundingClientRect();
          times.push(performance.now() - start);
        }
        return times;
      })()`);
      const { middle, times } = await quickest(
        async () => {
          await page.replace(".request-address", "{{host}}/echo?q=");
          return typed();
        },
        { limit: 16, rounds: 5 },
      );
      const said = times.map((round) => round.map((time) => time.toFixed(1)).join(", ")).join(" | ");
      log(`a letter took ${middle.toFixed(1)} ms among 1,000 variables: ${said}`);
      expect(middle < 16, `a letter took ${middle.toFixed(1)} ms among 1,000 variables: ${said}`);
      await offered("what is left after so many letters", 1);
      await page.press("Escape");

      rmSync(file);
      await page.press("E", { ctrl: true });
      await page.waitFor("the menu", `document.querySelector('[role=menu]')`);
      await page.clickButton(environment.none);
      await page.waitFor("no environment", `${front(".environment-name")}?.textContent === ${JSON.stringify(environment.none)}`);
      await loseTab();
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
    },
  ],
  [
    "a body is laid out with its variables, and what is wrong in its JSON is marked before it is sent",
    async () => {
      const { request, palette } = texts.en;
      const front = (selector) => `document.querySelector(${JSON.stringify(`.tab-panel:not([hidden]) ${selector}`)})`;
      const said = (line, column, what) => request.wrongJson.place.replace("{{line}}", line).replace("{{column}}", column).replace("{{what}}", request.wrongJson[what]);
      const marked = (text, what) => page.waitFor(`${text} marked`, `${front(".code-wrong")}?.textContent === ${JSON.stringify(text)} && ${front(".code-editor-note")}?.textContent === ${JSON.stringify(what)}`);
      const clear = async () => {
        await driver.evaluate(`${front(".cm-content")}.focus()`);
        await page.press("A", { ctrl: true });
        await page.press("Delete");
        await page.waitForEditor("");
      };
      // Whole, as a person puts a long text: a driver may write it letter by letter, and the editor
      // closes a tag that is typed. The clipboard is not touched.
      const paste = (text) => driver.evaluate(`(() => { const data = new DataTransfer(); data.setData('text/plain', ${JSON.stringify(text)});
        ${front(".cm-content")}.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true })); })()`);
      // The keys of the command, to what has the focus.
      const layOut = () => driver.evaluate(`document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'F', shiftKey: true, altKey: true, bubbles: true, cancelable: true }))`);

      await page.press("T", { ctrl: true });
      await chooseIn(".request-method", "POST");
      await page.choose(request.sections, "body");
      await page.write('{"id":{{id}},"n":12345678901234567890.10,"a":[1,2]}');
      const laidOut = '{\n  "id": {{id}},\n  "n": 12345678901234567890.10,\n  "a": [\n    1,\n    2\n  ]\n}';
      await layOut();
      await page.waitForEditor(laidOut);
      await sleep(700);
      expect(!(await driver.evaluate(`Boolean(${front(".code-wrong")} ?? ${front(".code-editor-note")})`)), "a variable without quotes is marked");
      await page.shot("61-laid-out-light");
      await page.press("Z", { ctrl: true });
      await page.waitForEditor('{"id":{{id}},"n":12345678901234567890.10,"a":[1,2]}');

      await clear();
      await page.write('{"a": 1,}');
      await marked("}", said(1, 9, "lastComma"));
      const described = `document.getElementById(${front(".cm-content")}.getAttribute('aria-describedby'))?.textContent`;
      await page.waitFor("the same, said", `${front(".cm-content")}.getAttribute('aria-invalid') === 'true' && ${described} === ${JSON.stringify(said(1, 9, "lastComma"))}`);
      await page.accessible("a body that is wrong");
      await page.shot("62-wrong-json-light");
      // The command says it at once, and goes there.
      await layOut();
      await page.waitFor("what is wrong, said at once", `${front(".code-editor-note")}?.getAttribute('role') === 'alert'`);
      await page.write("0");
      await page.waitForEditor('{"a": 1,0}');
      await clear();
      await page.waitFor("nothing wrong with nothing", `!${front(".code-editor-note")} && !${front(".code-wrong")}`);

      // One of 1 MB, from the palette. The window answers meanwhile.
      const rows = 20_000;
      await paste(`[${Array(rows).fill('{"id":{{id}},"text":"one, two {three} and four"}').join(",")}]`);
      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), palette.commands.format_body);
      const from = Date.now();
      await page.press("Enter");
      await page.waitFor("1 MB laid out", `${front(".cm-content")}.textContent.includes('"text": "one, two {three} and four"')`);
      log(`1 MB was laid out in ${Date.now() - from} ms`);
      await sleep(700);
      expect(!(await driver.evaluate(`Boolean(${front(".code-editor-note")})`)), "a body of 1 MB with variables is marked");

      await clear();
      await page.choose(request.sections, "body");
      await chooseIn(".request-kind", "xml");
      await paste('<a id="{{id}}"><b>{{name}}</b></a>');
      await layOut();
      await page.waitForEditor('<a id="{{id}}">\n  <b>{{name}}</b>\n</a>');
      await paste("<c>");
      await layOut();
      await page.waitFor("that the XML is wrong", `${front(".code-editor-note")}?.textContent === ${JSON.stringify(texts.en.answer.notFormatted.malformed)}`);

      // With only the response in sight, the editor comes back to be laid out.
      await clear();
      await paste("<a><b>1</b></a>");
      await page.sendTo(`${server.address}/echo`);
      await page.waitFor("the response", `Boolean(${front(".answer-part")})`);
      await page.press("M", { ctrl: true, alt: true });
      await page.waitFor("only the response", `${front(".request-parts")}.hidden`);
      await layOut();
      await page.waitFor("the editor in sight", `!${front(".request-parts")}.hidden`);
      await page.waitForEditor("<a>\n  <b>1</b>\n</a>");
      await loseTab();
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
    },
  ],
  [
    "a network profile is made, a request goes through it, its password is asked for, and an error says which step failed",
    async () => {
      const { ask, dialog, environment, answer, networkProfiles, palette, send } = texts.en;
      const file = join(personal, "environments/inner.toml");
      const profile = join(personal, "tunnels/office.toml");
      const picker = (name) => page.waitFor(`the environment ${name}`, `document.querySelector('.tab-panel:not([hidden]) .environment-name')?.textContent === ${JSON.stringify(name)}`);
      const proxy = await proxyTo(server.address, "hunter4");
      const runCommand = async (title) => {
        await page.press("P", { ctrl: true, shift: true });
        await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), title);
        await page.press("Enter");
      };
      const press = async (label) => driver.evaluate(`document.querySelector(${JSON.stringify(await page.field(label))}).click()`);
      const hop = (text) => networkProfiles[text].replace("{{number}}", "1");
      mkdirSync(join(personal, "environments"), { recursive: true });
      writeFileSync(file, `schema_version = 1\nname = "Inner"\n`);

      await runCommand(palette.commands.network_profiles);
      await page.waitForDialog(networkProfiles.title);
      await page.clickButton(networkProfiles.new);
      await page.waitForDialog(networkProfiles.newTitle);
      await page.fill(dialog.name, "office");
      await page.clickButton(networkProfiles.create);
      const isAtItsHost = "document.activeElement?.getAttribute('aria-invalid') === 'true'";
      await page.waitFor("the focus in what is missing", isAtItsHost);
      await page.accessible("a network profile that lacks something");
      await page.clickButton(hop("removeHop"), { label: true });
      await press(networkProfiles.throughProxy);
      await page.fill(networkProfiles.host, "127.0.0.1");
      await page.fill(networkProfiles.port, String(proxy.port));
      await page.fill(networkProfiles.proxyUser, "me");
      await page.accessible("a new network profile");
      await page.shot("90-new-network-profile-light");
      // Never the keychain: this machine's is the person's.
      await page.clickButton(networkProfiles.create);
      await page.waitForDialog(networkProfiles.title);
      expect(readFileSync(profile, "utf8") === `schema_version = 1\n\n[proxy]\ntype = "socks5"\nhost = "127.0.0.1"\nport = ${proxy.port}\nuser = "me"\n`, `the profile is\n${readFileSync(profile, "utf8")}`);
      await page.clickButton(networkProfiles.done);
      await page.waitForNoDialog();
      await driver.evaluate("window.dispatchEvent(new Event('focus'))");
      await page.press("T", { ctrl: true });
      await page.replace(".request-address", "http://inside.test/inner");
      await page.press("E", { ctrl: true });
      await page.waitFor("the environment in the menu", `[...document.querySelectorAll('[role=menuitemradio]')].some((one) => one.textContent.includes('Inner'))`);
      await driver.evaluate(`[...document.querySelectorAll('[role=menuitemradio]')].find((one) => one.textContent.includes('Inner')).click()`);
      await picker("Inner");
      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), texts.en.palette.commands.edit_environment);
      await page.press("Enter");
      await page.waitForDialog(environment.editTitle.replace("{{name}}", "Inner"));
      await page.select(environment.tunnel, "office");
      await page.accessible("the network profile of an environment");
      await page.shot("38-network-profile-light");
      await page.clickButton(environment.save);
      await page.waitForNoDialog();
      expect(readFileSync(file, "utf8").includes('tunnel = "office"'), "the environment does not have its network profile");

      await page.sendByCommand();
      await page.waitForDialog(ask.passwordTitle);
      await page.accessible("the question for the password of a proxy");
      await page.shot("39-route-password-light");
      expect(server.asked("/inner") === 0, "it was sent before the password was typed");
      await page.press("Escape");
      await page.waitForNoDialog();
      await page.waitForAnswer(answer.cancelled);
      await page.sendByCommand();
      await page.waitForDialog(ask.passwordTitle);
      await page.fill(ask.password, "hunter4");
      await page.press("Enter");
      await page.waitForNoDialog();
      await page.waitForAnswer("200 OK");
      expect(server.asked("/inner") === 1 && proxy.names.join() === "inside.test", `the proxy was asked for ${proxy.names.join()}`);
      await page.sendByCommand();
      await page.waitFor("the second one", `document.querySelector('.tab-panel:not([hidden]) .answer-bar')?.textContent.includes('200 OK')`);
      await page.waitForNoDialog();
      proxy.close();

      // The first step is a port where nobody listens. What somebody else wrote in the file stays.
      writeFileSync(profile, `# Ours\n${readFileSync(profile, "utf8")}`);
      const edit = networkProfiles.editNamed.replace("{{name}}", "office");
      const title = networkProfiles.editTitle.replace("{{name}}", "office");
      await runCommand(palette.commands.network_profiles);
      await page.clickButton(edit, { label: true });
      await page.waitForDialog(title);
      await press(networkProfiles.throughProxy);
      await page.clickButton(networkProfiles.addHop);
      await page.fill(networkProfiles.host, "127.0.0.1");
      await page.fill(networkProfiles.port, String(proxy.port));
      await page.fill(networkProfiles.user, "me");
      await page.accessible("a hop of a network profile");
      await page.shot("91-network-profile-hop-light");
      await page.clickButton(networkProfiles.save);
      await page.waitForDialog(networkProfiles.title);
      expect(readFileSync(profile, "utf8") === `# Ours\nschema_version = 1\n\n[[hops]]\nhost = "127.0.0.1"\nport = ${proxy.port}\nuser = "me"\nauth = ["agent"]\n`, `the profile is\n${readFileSync(profile, "utf8")}`);
      await page.accessible("the network profiles");
      await page.shot("92-network-profiles-light");
      // An environment goes through it: it is not deleted.
      await page.clickButton(edit, { label: true });
      await page.waitForDialog(title);
      await page.clickButton(networkProfiles.delete);
      await page.waitFor("who goes through it", `document.querySelector('dialog[open]').textContent.includes(${JSON.stringify(networkProfiles.inUse.replace("{{name}}", "office").replace("{{environments}}", "Inner"))})`);
      await page.press("Escape");
      await page.clickButton(networkProfiles.done);
      await page.waitForNoDialog();
      expect(existsSync(profile), "a network profile that is used was deleted");
      await page.sendByCommand();
      const step = send.route.hop.replace("{{hop}}", "1").replace("{{host}}", "127.0.0.1");
      await page.waitFor("the step that failed", `document.querySelector('.tab-panel:not([hidden]) .answer-problem')?.textContent.includes(${JSON.stringify(send.route.other.replace("{{step}}", step))})`);
      await page.accessible("a network profile that fails");
      await page.shot("47-route-failed-light");
      rmSync(file);
      await runCommand(palette.commands.network_profiles);
      await page.clickButton(edit, { label: true });
      await page.waitForDialog(title);
      await page.clickButton(networkProfiles.delete);
      await page.waitForDialog(networkProfiles.deleteTitle);
      await page.accessible("the question before a network profile is deleted");
      await page.clickButton(networkProfiles.deleteConfirm);
      await page.waitForDialog(networkProfiles.title);
      expect(!existsSync(profile), "the network profile is still there");
      await page.clickButton(networkProfiles.done);
      await page.waitForNoDialog();
      await page.press("E", { ctrl: true });
      await page.waitFor("the menu", `document.querySelector('[role=menu]')`);
      await page.clickButton(environment.none);
      await picker(environment.none);
      await loseTab();
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
    },
  ],
  [
    "Settings says which proxy to go by, its password is asked for, and an answer says which way it went",
    async () => {
      const { ask, answer, settings, problems } = texts.en;
      const inAnswer = (text) => page.waitFor(text, `document.querySelector('.tab-panel:not([hidden]) .answer-page')?.textContent.includes(${JSON.stringify(text)})`);
      const openSettings = async () => {
        await page.clickButton("Settings", { label: true });
        await page.waitForDialog(settings.category.appearance);
        await page.clickButton(settings.category.proxy);
        await page.waitForDialog(settings.proxyProfileHelp);
      };
      const closeSettings = async () => {
        await page.press("Escape");
        await page.waitForNoDialog();
      };
      const write = async (label, text) => {
        await page.fill(label, text);
        await page.press("Enter");
      };
      const proxy = await proxyTo(server.address, "hunter4");
      await openSettings();
      await page.accessible("the system's proxy in Settings");
      await page.shot("64-settings-proxy-light");
      await page.clickButton(settings.proxyModeOwn);
      await saved("[proxy]", 'mode = "own"');
      await page.select(settings.proxyType, "socks5");
      await saved('type = "socks5"');
      // A whole address is not a host, and what it has may be a password: it is never written.
      await write(settings.proxyHost, "me:hunter4@127.0.0.1");
      await page.waitForDialog(problems.notProxyHost);
      await page.accessible("a proxy that is refused");
      expect(!readFileSync(settingsFile, "utf8").includes("hunter4"), "a password was written in the settings");
      await write(settings.proxyHost, "127.0.0.1");
      await saved('host = "127.0.0.1"');
      await write(settings.proxyPort, String(proxy.port));
      await saved(`port = ${proxy.port}`);
      await write(settings.proxyUser, "me");
      await saved('user = "me"');
      await page.fill(settings.proxySkip, "localhost, *.corp");
      await driver.evaluate("document.activeElement.blur()");
      await saved('"*.corp"');
      await page.accessible("the person's own proxy in Settings");
      await page.shot("65-settings-own-proxy-light");
      await closeSettings();

      await page.press("T", { ctrl: true });
      await page.sendTo("http://inside.test/proxied");
      await page.waitForDialog(ask.proxyText.replace("{{host}}", `127.0.0.1:${proxy.port}`).replace("{{user}}", "me"));
      expect(server.asked("/proxied") === 0, "it was sent before the password was typed");
      await page.fill(ask.password, "hunter4");
      await page.press("Enter");
      await page.waitForNoDialog();
      await page.waitForAnswer("200 OK");
      expect(server.asked("/proxied") === 1 && proxy.names.join() === "inside.test", `the proxy was asked for ${proxy.names.join()}`);
      await page.choose(answer.sections, "timings");
      await inAnswer(answer.way.own.replace("{{address}}", `socks5://127.0.0.1:${proxy.port}`));
      await page.accessible("which way an answer went");
      await page.shot("66-way-light");
      await page.choose(answer.sections, "body");
      proxy.close();

      // One that does not take a password as it is: it is said, and nobody is asked for it.
      const other = await proxyThatWants("Negotiate", "NTLM");
      await openSettings();
      await page.select(settings.proxyType, "http");
      await saved('type = "http"');
      await write(settings.proxyPort, String(other.port));
      await saved(`port = ${other.port}`);
      await closeSettings();
      await page.sendByCommand();
      await page.waitForAnswer(answer.failedIn.route);
      await inAnswer(texts.en.send.proxy.asksOtherwise.replace("{{proxy}}", `127.0.0.1:${other.port}`).replace("{{ways}}", "Negotiate, NTLM"));
      await page.shot("68-proxy-other-way-light");
      expect(!/proxy-authorization|\/proxied/i.test(other.heard()), `the proxy was told ${other.heard()}`);
      other.close();

      // With none, the name means nothing here.
      await openSettings();
      await page.clickButton(settings.proxyModeNone);
      await saved('mode = "none"');
      await closeSettings();
      await page.sendByCommand();
      await page.waitForAnswer(answer.failedIn.dns);
      await inAnswer(answer.way.directly);
      await openSettings();
      await page.clickButton(settings.proxyModeSystem);
      await saved('mode = "system"');
      await closeSettings();
      await loseTab();
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
    },
  ],
  [
    "a collection is copied as a script for k6, which says how much it sends and that it is to production",
    async () => {
      const { k6, tree, curl, environment } = texts.en;
      const file = join(personal, "environments/loaded.toml");
      const folder = join(apis, "loaded");
      const picker = (name) => page.waitFor(`the environment ${name}`, `document.querySelector('.tab-panel:not([hidden]) .environment-name')?.textContent === ${JSON.stringify(name)}`);
      mkdirSync(folder, { recursive: true });
      mkdirSync(join(personal, "environments"), { recursive: true });
      writeFileSync(join(folder, "_folder.toml"), 'schema_version = 1\nname = "Loaded"\nbase_url = "{{base}}"\n[auth]\ntype = "bearer"\ntoken = "{{token}}"\n');
      writeFileSync(join(folder, "one.toml"), 'schema_version = 1\nname = "One"\nmethod = "GET"\nurl = "/loaded"\nheaders = [{ name = "X-Api-Key", value = "hunter2" }]\n');
      writeFileSync(join(folder, "two.toml"), 'schema_version = 1\nname = "Two"\nmethod = "GET"\nurl = "/{{nothing}}"\n');
      writeFileSync(join(folder, "three.toml"), 'schema_version = 1\nname = "Three"\nmethod = "GET"\nurl = "/loaded"\n[auth]\ntype = "aws"\naccess_key = "{{token}}"\nsecret_key = "{{token}}"\nregion = "eu-west-1"\nservice = "s3"\n');
      writeFileSync(file, `schema_version = 1\nname = "Loaded shop"\nenv = "prod"\n[variables]\nbase = "${server.address}"\ntoken = { secret = "prompt" }\n`);
      await page.comeBack();
      await page.press("T", { ctrl: true });
      await page.press("E", { ctrl: true });
      await page.waitFor("the environment in the menu", `[...document.querySelectorAll('[role=menuitemradio]')].some((one) => one.textContent.includes('Loaded shop'))`);
      await driver.evaluate(`[...document.querySelectorAll('[role=menuitemradio]')].find((one) => one.textContent.includes('Loaded shop')).click()`);
      await picker("Loaded shop");

      const row = await page.mark("the collection", `[...document.querySelectorAll('[role=treeitem]')].find((one) => one.querySelector('.tree-name').textContent === 'Loaded')`);
      await driver.evaluate(`document.querySelector(${JSON.stringify(row)}).dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 120, clientY: 160 }))`);
      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.mark("the menu's item", `[...document.querySelectorAll('[role=menuitem]')].find((item) => item.textContent === ${JSON.stringify(tree.copyK6)})`))}).click()`);
      await page.waitForDialog(k6.title.replace("{{name}}", "Loaded"));
      const shown = "document.querySelector('dialog[open] textarea').value";
      const where = "document.querySelector('dialog[open] .k6-where').textContent";
      await page.waitFor("the script", `${shown}.includes('iterations: 1,')`);
      await page.waitFor("that it goes to production", `${where}.includes('Loaded shop') && ${where}.includes(${JSON.stringify(environment.types.prod)}) && ${where}.includes('Requests in all: 1, to ${server.address}')`);
      const leftOut = "[...document.querySelectorAll('dialog[open] li')].map((one) => one.textContent)";
      await page.waitFor("what is not in it", `${leftOut}.some((one) => one.startsWith('Two: ')) && ${leftOut}.includes(${JSON.stringify(k6.leftOutOne.replace("{{name}}", "Three").replace("{{why}}", k6.signedForAws))})`);
      await page.fill(k6.times, "none");
      await page.waitFor("nothing to copy", `${shown} === '' && document.querySelector('dialog[open] .button-primary').disabled`);
      await page.fill(k6.times, "20");
      await page.waitFor("the other script", `${shown}.includes('iterations: 20,') && ${where}.includes('Requests in all: 20,')`);
      const script = await driver.evaluate(shown);
      expect(!script.includes("hunter") && script.includes("__ENV") && script.includes("API_TOKEN"), `the script is\n${script}`);
      await page.accessible("the dialog that copies a collection for k6");
      await page.shot("77-k6-light");
      await driver.evaluate(`Object.defineProperty(navigator.clipboard, 'writeText', { configurable: true, value: async (text) => { window.copiedBySmoke = text; } })`);
      await page.clickButton(curl.copy);
      await page.waitFor("that it was copied", `document.querySelector('dialog[open] .dialog-done').textContent === ${JSON.stringify(curl.copied)}`);
      expect((await driver.evaluate("window.copiedBySmoke")) === script, "another script was copied");
      expect(server.asked("/loaded") === 0, "copying it sent something");
      await page.press("Escape");
      await page.waitForNoDialog();

      rmSync(file);
      rmSync(folder, { recursive: true });
      await page.press("E", { ctrl: true });
      await page.waitFor("the menu", `document.querySelector('[role=menu]')`);
      await page.clickButton(environment.none);
      await picker(environment.none);
      await page.comeBack();
      // Nothing was written in it: it closes without asking.
      await page.press("W", { ctrl: true });
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
    },
  ],
  [
    "redirects are followed and shown, with no credential for another server, and cookies are seen, written and deleted",
    async () => {
      const { request, answer, cookies, palette, dialog, rows } = texts.en;
      const headerOf = (sent, name) => sent.headers.find((_, at) => sent.headers[at - 1]?.toLowerCase() === name && at % 2 === 1);
      const detail = (text) => page.waitFor(`the detail ${text}`, `document.querySelector('.tab-panel:not([hidden]) .answer-detail')?.textContent.startsWith(${JSON.stringify(text)})`);
      const inAnswer = (text) => page.waitFor(text, `document.querySelector('.tab-panel:not([hidden]) .answer-page')?.textContent.includes(${JSON.stringify(text)})`);
      await page.press("T", { ctrl: true });
      await page.sendTo(`${server.address}/login`);
      await page.waitForAnswer("200 OK");
      const home = await echoed();
      expect(home.url === "/home?code=1" && headerOf(home, "cookie") === "sid=minted", `the server was sent ${JSON.stringify(home)}`);
      await detail(`${answer.redirects} (1)`);
      await page.choose(answer.sections, "timings");
      await inAnswer(`${server.address}/home?code=1`);
      await page.accessible("what was followed");
      await page.shot("44-redirects-light");
      await page.choose(answer.sections, "body");

      await page.choose(request.sections, "headers");
      await page.replaceIn(rowField(rows.header.nameOf, 1), "X-Own");
      await page.replaceIn(rowField(rows.header.valueOf, 1), "only-for-the-first");
      await page.sendTo(`${server.address}/away`);
      await page.waitFor("the other server's answer", `document.querySelector('.tab-panel:not([hidden]) .answer')?.textContent.includes('/there')`);
      const there = await echoed();
      expect(there.url === "/there" && !JSON.stringify(there).includes("only-for-the-first") && !JSON.stringify(there).includes("minted"), `the other server was sent ${JSON.stringify(there)}`);
      await page.choose(answer.sections, "timings");
      await inAnswer(answer.hopElsewhere);
      await page.choose(answer.sections, "body");

      await page.choose(request.sections, "options");
      await chooseIn(".request-auth select", "stay");
      await page.accessible("the options of a request");
      await page.shot("45-options-light");
      await page.sendByCommand();
      await page.waitForAnswer("302 Found");
      expect(server.asked("/there") === 1, "a redirect was followed after it was turned off");

      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), palette.commands.show_cookies);
      await page.press("Enter");
      await page.waitForDialog(cookies.titleOfNone);
      const listed = "document.querySelector('dialog[open] .rows')?.textContent ?? ''";
      await page.waitFor("the cookie", `${listed}.includes('sid')`);
      expect(!(await driver.evaluate(listed)).includes("minted"), "the value of a cookie is seen before it is asked for");
      await page.clickButton(cookies.showOf.replace("{{name}}", "sid"), { label: true });
      await page.waitFor("its value", `${listed}.includes('minted')`);
      await page.accessible("the cookies of an environment");
      await page.shot("46-cookies-light");
      await page.clickButton(cookies.deleteOf.replace("{{name}}", "sid"), { label: true });
      await page.waitFor("no cookies", `document.querySelector('dialog[open] .dialog-text')?.textContent === ${JSON.stringify(cookies.empty)}`);
      await page.waitFor("the focus still in the dialog", `document.activeElement?.closest('dialog[open]') !== null`);

      // One is written by hand, from what was pasted, and it is changed.
      const { hostname } = new URL(server.address);
      await page.clickButton(cookies.add);
      await page.waitForDialog(cookies.addTitle);
      await page.replaceIn(await page.field(cookies.paste), "not a cookie");
      await page.clickButton(cookies.fill);
      await page.waitForDialog(cookies.problem.notSetCookie);
      await page.replaceIn(await page.field(cookies.paste), "Set-Cookie: hand=first; Path=/; HttpOnly");
      await page.clickButton(cookies.fill);
      await page.replaceIn(await page.field(cookies.host), `http://${hostname}`);
      await page.accessible("the form of a cookie");
      await page.shot("46-cookie-form-light");
      await page.clickButton(cookies.save);
      await page.waitForDialog(cookies.problem.notDomain);
      await page.replaceIn(await page.field(cookies.host), hostname);
      await page.clickButton(cookies.save);
      await page.waitFor("the cookie by hand", `${listed}.includes('hand')`);
      expect(!(await driver.evaluate(listed)).includes("first"), "the value of a cookie is seen before it is asked for");
      await page.replaceIn(`dialog[open] [aria-label=${JSON.stringify(cookies.filter)}]`, "nobody");
      await page.waitForDialog(cookies.noneFound);
      await page.replaceIn(`dialog[open] [aria-label=${JSON.stringify(cookies.filter)}]`, "HAN");
      await page.waitFor("the one that is found", `${listed}.includes('hand')`);
      await page.clickButton(cookies.editOf.replace("{{name}}", "hand"), { label: true });
      await page.waitForDialog(cookies.editTitle.replace("{{name}}", "hand"));
      await page.replaceIn(await page.field(rows.value), "second");
      await page.clickButton(cookies.save);
      await page.waitFor("the list again", `${listed}.includes('hand')`);
      await page.clickButton(dialog.close);
      await page.waitForNoDialog();
      await page.sendTo(`${server.address}/echo`);
      await page.waitForAnswer("200 OK");
      const byHand = await echoed();
      expect(headerOf(byHand, "cookie") === "hand=second", `the server was sent ${JSON.stringify(byHand)}`);
      await loseTab();
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
    },
  ],
  [
    "how long a send may take is written in a request, or is what its folder says",
    async () => {
      const { request, options, send, draft, answer, problems } = texts.en;
      const folder = join(apis, "pace/_folder.toml");
      const start = '# Ours.\nschema_version = 1\nname = "Slow"\nmethod = "GET"\nurl = "/slow"\n\n[options]   # of a tape\n';
      mkdirSync(join(apis, "pace"), { recursive: true });
      writeFileSync(folder, `schema_version = 1\nname = "Pace"\nbase_url = "${server.address}"\n[options]\ntimeout = 20\n`);
      writeFileSync(join(apis, "pace/slow.toml"), `${start}connect_timeout = 9   # seconds\nfollow_redirects = false\n`);
      await page.comeBack();
      await page.waitFor("the slow request", `[...document.querySelectorAll('.tree-name')].some((name) => name.textContent === 'Pace')`);
      await driver.evaluate(`(() => { const row = (name) => [...document.querySelectorAll('[role=treeitem]')].find((one) => one.querySelector('.tree-name').textContent === name);
        if (row('Slow')) row('Slow').click(); else { row('Pace').click(); setTimeout(() => row('Slow')?.click(), 300); } })()`);
      await page.waitFor("the request", `document.querySelector('.tab-panel:not([hidden]) .request-address')?.value === '/slow'`);
      await page.choose(request.sections, "options");

      const [connect, whole] = [2, 3].map((at) => `.request-auth .field:nth-child(${at})`);
      const says = (field, text) => page.waitFor(`${field} to say ${text}`, `document.querySelector(${JSON.stringify(`${field} p`)})?.textContent === ${JSON.stringify(text)}`);
      await page.waitFor("the time that the request says", `document.querySelector('${connect} input').value === '9' && document.querySelector('${connect} p') === null`);
      await says(whole, options.timeInherited.replace("{{seconds}}", "20").replace("{{file}}", folder));
      for (const theme of ["light", "dark"]) {
        await driver.evaluate(`document.documentElement.dataset.theme = '${theme}'`);
        await page.accessible(`how long a send may take, in the ${theme} theme`);
        await page.shot(`83-times-${theme}`);
      }

      // What is no time is told beside its field: nothing is saved with it, nor sent.
      const file = written("pace/slow.toml");
      await page.replace(`${whole} input`, "1.5");
      await says(whole, options.noTime);
      for (const theme of ["dark", "light"]) {
        await driver.evaluate(`document.documentElement.dataset.theme = '${theme}'`);
        await page.accessible(`a time that is none, in the ${theme} theme`);
        await page.shot(`84-no-time-${theme}`);
      }
      await page.sendByCommand();
      await page.waitFor("why it is not sent", `document.querySelector('.tab-panel:not([hidden])').textContent.includes(${JSON.stringify(draft.noTime)})`);
      await page.press("S", { ctrl: true });
      const why = request.notSaved.replace("{{detail}}", problems.setting.replace("{{field}}", "options.timeout").replace("{{problem}}", problems.noTime));
      await page.waitFor("why it is not saved", `document.querySelector('.tab-panel:not([hidden]) .request-notice-error')?.textContent === ${JSON.stringify(why)}`);
      expect(written("pace/slow.toml") === file && server.asked("/slow") === 0, "a time that is none was saved, or sent");

      // The server takes longer than what is written here, which nobody saved.
      await page.replace(`${whole} input`, "1");
      await page.sendByCommand();
      await page.waitForAnswer(answer.failedIn.wait);
      await page.waitFor("how long it waited", `document.querySelector('.tab-panel:not([hidden]) .answer-problem')?.textContent.includes(${JSON.stringify(send.timedOut.whole.replace("{{seconds}}", "1"))})`);
      expect(server.asked("/slow") === 1, "it was sent again");

      // Saved, the rest of the file is as the person wrote it; without one, it is what is usual.
      await page.replace(`${connect} input`, "");
      await says(connect, options.usualTime.replace("{{seconds}}", "30"));
      await page.press("S", { ctrl: true });
      const now = await waitForFile("pace/slow.toml", "timeout = 1\n");
      expect(now === `${start}follow_redirects = false\ntimeout = 1\n`, `it was saved as:\n${now}`);
      await page.waitFor("nothing left to save", "!document.querySelector('.tab[data-active=true] .tab-changed')");

      // With its folder's, there is time enough.
      await page.replace(`${whole} input`, "");
      await page.sendByCommand();
      await page.waitForAnswer("200 OK");

      // And one that takes the connection and never says a word in it.
      const silent = await mute();
      await page.replace(`${connect} input`, "1");
      await page.sendTo(`https://${silent.address}/`);
      await page.waitForAnswer(answer.failedIn.tls);
      await page.waitFor("how long it tried", `document.querySelector('.tab-panel:not([hidden]) .answer-problem')?.textContent.includes(${JSON.stringify(send.timedOut.connect.replace("{{seconds}}", "1"))})`);
      silent.close();
      await loseTab();
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
      rmSync(join(apis, "pace"), { recursive: true });
      await page.comeBack();
    },
  ],
  [
    "what a folder gives is told again when its file changes, as it is sent",
    async () => {
      const { request, auth, options, answer } = texts.en;
      // Longer than the field, with nowhere to break it.
      const id = "a".repeat(64);
      const folder = join(apis, id, "_folder.toml");
      const gives = (timeout, more) => writeFileSync(folder, `schema_version = 1\nname = "Given"\nbase_url = "${server.address}"\n[options]\ntimeout = ${timeout}\n${more}`);
      const bearer = '[auth]\ntype = "bearer"\ntoken = "{{token}}"\n';
      mkdirSync(join(apis, id), { recursive: true });
      gives(20, `follow_redirects = true\n${bearer}`);
      writeFileSync(join(apis, id, "tape.toml"), 'schema_version = 1\nname = "Tape"\nmethod = "GET"\nurl = "/slow"\n');
      const slow = server.asked("/slow");
      await page.comeBack();
      await page.waitFor("the folder", `[...document.querySelectorAll('.tree-name')].some((name) => name.textContent === 'Given')`);
      await driver.evaluate(`(() => { const row = (name) => [...document.querySelectorAll('[role=treeitem]')].find((one) => one.querySelector('.tree-name').textContent === name);
        if (row('Tape')) row('Tape').click(); else { row('Given').click(); setTimeout(() => row('Tape')?.click(), 300); } })()`);
      await page.waitFor("the request", `document.querySelector('.tab-panel:not([hidden]) .request-address')?.value === '/slow'`);

      const notes = "[...document.querySelectorAll('.tab-panel:not([hidden]) .request-auth p')].map((one) => one.textContent)";
      const says = (what, list) => page.waitFor(what, `JSON.stringify(${notes}) === ${JSON.stringify(JSON.stringify(list))}`);
      const inOptions = (follow, whole) => [
        options[follow ? "inheritedFollow" : "inheritedStay"].replace("{{file}}", folder),
        options.redirectsHelp,
        options.usualTime.replace("{{seconds}}", "30"),
        options.timeInherited.replace("{{seconds}}", String(whole)).replace("{{file}}", folder),
      ];
      await page.choose(request.sections, "options");
      await says("what the folder gives", inOptions(true, 20));
      await page.waitFor("nothing of the path outside", `[...document.querySelectorAll('.tab-panel:not([hidden]) .request-auth p')].every((one) => one.scrollWidth <= one.clientWidth)`);

      // Another program writes the file while the tab shows it. What was said stays until there is something else to say.
      await driver.evaluate(`(() => { const seen = window.smokeSeen = []; window.smokeSees = new MutationObserver(() => seen.push(${notes}));
        window.smokeSees.observe(document.querySelector('.tab-panel:not([hidden]) .request-auth'), { childList: true, characterData: true, subtree: true }); })()`);
      gives(5, "follow_redirects = false\n");
      await page.comeBack();
      await says("what the folder gives now", inOptions(false, 5));
      const seen = await driver.evaluate("(window.smokeSees.disconnect(), window.smokeSeen)");
      expect(seen.length > 0 && seen.every((one) => one.length === 4 && one.every((text) => text !== "")), `it was left with nothing: ${JSON.stringify(seen)}`);

      // The app reads the files again after what is done in it too. And what is told is what is sent.
      gives(1, "follow_redirects = false\n");
      await page.replace(".request-address", "/slow?of=tape");
      await page.press("S", { ctrl: true });
      await waitForFile(`${id}/tape.toml`, "tape");
      await says("what the folder gives after saving", inOptions(false, 1));
      await page.sendByCommand();
      await page.waitForAnswer(answer.failedIn.wait);
      expect(server.asked("/slow") === slow + 1, "it was not sent once");

      await page.choose(request.sections, "auth");
      await says("that no folder says who sends it", [auth.nothingInherited]);
      gives(1, bearer);
      await page.comeBack();
      await says("who sends it now", [auth.inherited.replace("{{kind}}", auth.kinds.bearer).replace("{{file}}", folder)]);

      // One that does not load is told once, and nothing is said of what it gave.
      await page.choose(request.sections, "options");
      await says("what the folder gives, without redirects", [options.nothingInherited, ...inOptions(false, 1).slice(1)]);
      gives(0, "");
      await page.comeBack();
      const wrong = "document.querySelectorAll('.tab-panel:not([hidden]) .request-auth .field-error')";
      await page.waitFor("that the folder does not load, once", `${wrong}.length === 1 && ${wrong}[0].textContent.includes(${JSON.stringify(folder)}) && ${notes}.length === 2`);
      await page.waitFor("nothing of the error outside", `${wrong}[0].scrollWidth <= ${wrong}[0].clientWidth`);
      gives(9, "follow_redirects = true\n");
      await page.comeBack();
      await says("what the folder gives once it loads", inOptions(true, 9));

      await page.press("W", { ctrl: true });
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
      rmSync(join(apis, id), { recursive: true });
      await page.comeBack();
    },
  ],
  [
    "a request says who sends it, and its folder says it for those that do not",
    async () => {
      const { request, auth, dialog, history } = texts.en;
      mkdirSync(join(apis, "team"), { recursive: true });
      writeFileSync(join(apis, "team/_folder.toml"), `schema_version = 1\nname = "Team"\nbase_url = "${server.address}"\n[auth]\ntype = "bearer"\ntoken = "{{token}}"\n`);
      writeFileSync(join(apis, "team/mine.toml"), 'schema_version = 1\nname = "Mine"\nmethod = "GET"\nurl = "/key"\n');
      await page.comeBack();
      await page.waitFor("the request of the team", `[...document.querySelectorAll('.tree-name')].some((name) => name.textContent === 'Team')`);
      await driver.evaluate(`(() => { const row = (name) => [...document.querySelectorAll('[role=treeitem]')].find((one) => one.querySelector('.tree-name').textContent === name);
        if (row('Mine')) row('Mine').click(); else { row('Team').click(); setTimeout(() => row('Mine')?.click(), 300); } })()`);
      await page.waitFor("the request", `document.querySelector('.tab-panel:not([hidden]) .request-address')?.value === '/key'`);
      await page.choose(request.sections, "auth");
      await page.waitFor("who its folder says", `document.querySelector('.request-auth')?.textContent.startsWith('Bearer, from ')`);
      await page.accessible("the authentication that a folder gives");
      await chooseIn(`[aria-label="${auth.kind}"]`, "apiKey");
      await page.replaceIn(".request-auth .field:nth-child(1) input", "X-Team");
      await page.replaceIn(".request-auth .field:nth-child(2) input", "hunter2");
      await page.waitFor("the key hidden", `document.querySelector('.request-auth .field:nth-child(2) input').type === 'password'`);
      await page.accessible("an API key");
      await page.shot("40-authentication-light");
      await page.sendByCommand();
      await page.waitForAnswer("200 OK");
      const { url, headers } = await echoed();
      expect(url === "/key" && headers[headers.indexOf("X-Team") + 1] === "hunter2" && !headers.includes("Authorization"), `the server was asked for ${url} with ${headers.join(", ")}`);

      const rows = "document.querySelectorAll('.history-row')";
      const inFirst = (text) => `document.querySelector('.history-row')?.textContent.includes(${JSON.stringify(text)})`;
      await page.press("H", { ctrl: true, shift: true });
      await page.waitFor("the last send first", `${inFirst("/key")} && ${inFirst("200")}`);
      await page.waitFor("the focus in it", `document.activeElement === ${rows}[0]`);
      await page.waitFor("the one that was not verified, marked", `document.querySelectorAll('.history-row .unverified-mark').length === 1 && !document.querySelector('.history-row .unverified-mark').closest('.history-row').textContent.includes('/key')`);
      await page.waitFor("nothing of the list cut", `(() => { const list = document.querySelector('.history-list'); return list.scrollWidth <= list.clientWidth; })()`);
      await page.accessible("the history");
      await page.shot("41-history-light");
      const database = () => ["", "-wal", "-journal"].map((end) => join(personal, `api/history.db${end}`)).filter(existsSync).map((file) => readFileSync(file, "latin1")).join("");
      expect(database().includes("/key") && !database().includes("hunter") && !database().includes("minted"), "a secret is in the history's file");
      await page.press("Enter");
      await page.waitFor("the request again", `document.querySelector('.tab[data-active=true]').textContent.includes('New request') && document.querySelector('.tab-panel:not([hidden]) .request-address').value.endsWith('/key')`);
      await page.waitForAnswer("200 OK");
      await page.waitFor("when it was sent", `document.querySelector('.tab-panel:not([hidden]) .answer-note')?.textContent.startsWith('From the history')`);
      await page.waitFor("what is missing", `document.querySelector('.tab-panel:not([hidden]) .request-notice')?.textContent.includes('X-Team')`);
      const past = await echoed();
      expect(past.url === "/key" && past.headers[past.headers.indexOf("X-Team") + 1] === "***", `the history has ${past.headers.join(", ")}`);
      await page.accessible("a send of the history in a tab");
      await page.shot("42-past-light");
      expect(server.asked("/key") === 1, "opening it sent it again");
      // Nothing was written in it: it closes without asking.
      await page.press("W", { ctrl: true });
      await page.waitFor("one tab", `document.querySelectorAll('[role=tab][id^=tab-]').length === 1`);
      await loseTab();
      await page.waitFor("no tab", `!document.querySelector('.tab')`);

      const count = await driver.evaluate(`${rows}.length`);
      await driver.evaluate(`${rows}[0].focus()`);
      await page.press("Delete");
      await page.waitFor("one less", `${rows}.length === ${count - 1} && !${inFirst("/key")}`);
      expect(!database().includes("/key"), "what was deleted is still in its file");
      // Asked for without seeing it, while another program has it: that it is still there is said.
      await page.press("E", { ctrl: true, shift: true });
      await page.waitFor("the tree", `document.querySelector('.request-tree')`);
      const notDeleted = texts.en.errors.historyNotDeleted.split("{{")[0];
      const isSaid = `[...document.querySelectorAll('.notice')].some((one) => one.textContent.startsWith(${JSON.stringify(notDeleted)}))`;
      const other = new DatabaseSync(join(personal, "api/history.db"));
      other.exec("begin exclusive");
      await clearHistory();
      await page.waitFor("that it was not deleted", isSaid);
      await page.accessible("a history that could not be deleted");
      other.exec("rollback");
      other.close();
      await page.press("H", { ctrl: true, shift: true });
      await page.waitFor("what is still there", `${rows}.length === ${count - 1} && ${isSaid}`);
      await page.clickButton(history.clear, { label: true });
      await page.waitForDialog(history.clearTitle);
      await page.waitFor("the focus in what deletes nothing", `document.activeElement?.textContent === ${JSON.stringify(dialog.cancel)}`);
      await page.accessible("the question before the history is deleted");
      await page.clickButton(history.clearConfirm);
      await page.waitForNoDialog();
      await page.waitFor("nothing in it", `document.querySelector('aside.sidebar')?.textContent.includes(${JSON.stringify(history.empty)}) && !${isSaid}`);
      await page.accessible("the history with nothing");
      await page.press("E", { ctrl: true, shift: true });
      await page.waitFor("the tree back", `document.querySelector('.request-tree')`);
      rmSync(join(apis, "team"), { recursive: true });
      await page.comeBack();
      await page.waitFor("the team's folder gone", `![...document.querySelectorAll('.tree-name')].some((name) => name.textContent === 'Team')`);
    },
  ],
  [
    "an answer is kept as an example without its secrets, and is seen again with nothing sent",
    async () => {
      const { request, auth, examples, tree } = texts.en;
      mkdirSync(join(apis, "kept"), { recursive: true });
      writeFileSync(join(apis, "kept/_folder.toml"), `schema_version = 1\nname = "Kept"\nbase_url = "${server.address}"\n`);
      writeFileSync(join(apis, "kept/account.toml"), 'schema_version = 1\nname = "Account"\nmethod = "GET"\nurl = "/account"\n');
      await page.comeBack();
      await page.waitFor("the request's folder", `[...document.querySelectorAll('.tree-name')].some((name) => name.textContent === 'Kept')`);
      await driver.evaluate(`(() => { const row = (name) => [...document.querySelectorAll('[role=treeitem]')].find((one) => one.querySelector('.tree-name').textContent === name);
        if (row('Account')) row('Account').click(); else { row('Kept').click(); setTimeout(() => row('Account')?.click(), 300); } })()`);
      await page.waitFor("the request", `document.querySelector('.tab-panel:not([hidden]) .request-address')?.value === '/account'`);
      await page.choose(request.sections, "examples");
      await page.waitFor("that it has none", `document.querySelector('.tab-panel:not([hidden]) .request-section')?.textContent === ${JSON.stringify(examples.none)}`);
      await page.accessible("a request with no examples");
      await page.choose(request.sections, "auth");
      await chooseIn(`[aria-label="${auth.kind}"]`, "apiKey");
      await page.replaceIn(".request-auth .field:nth-child(1) input", "X-Team");
      await page.replaceIn(".request-auth .field:nth-child(2) input", "hunter-of-example");
      await page.sendByCommand();
      await page.waitForAnswer("200 OK");

      const inDialog = "document.querySelector('dialog[open]')";
      await page.clickButton(examples.save.title, { label: true });
      await page.waitForDialog(examples.save.help);
      await page.waitFor("what would be written", `${inDialog}.querySelector('.example-body .body-text')?.textContent === '{'`);
      await page.waitFor("the secret hidden, for good", `[...${inDialog}.querySelectorAll('.rows td')].some((cell) => cell.textContent === ${JSON.stringify(examples.save.ofTheSend)})`);
      expect(!(await driver.evaluate(`${inDialog}.textContent.includes('hunter')`)), "the dialog has the secret");
      await page.accessible("what would be an example");
      await page.shot("85-example-light");
      await page.waitFor("a name for it, chosen whole", `(() => { const field = ${inDialog}.querySelector('[data-autofocus]');
        return field.value === '200 OK' && document.activeElement === field && field.selectionStart === 0 && field.selectionEnd === 6; })()`);
      // One that is nowhere is said to be so, and taken away.
      const isReady = `[...${inDialog}.querySelectorAll('button')].some((one) => one.textContent === ${JSON.stringify(examples.save.confirm)} && one.ariaDisabled !== 'true' && !one.disabled)`;
      const placesOf = (text) => `[...${inDialog}.querySelectorAll('.rows tr')].find((row) => row.querySelector('th')?.textContent === ${JSON.stringify(text)})?.querySelector('td').textContent`;
      await page.replaceIn("dialog[open] .file-field-name", "nobody-has-this");
      await page.press("Enter");
      await page.waitFor("that it is nowhere", `${placesOf("nobody-has-this")} === ${JSON.stringify(examples.save.nowhere)}`);
      await page.clickButton(examples.save.showText.replace("{{text}}", "nobody-has-this"), { label: true });
      await page.waitFor("its button ready", isReady);
      // With a text that is written and not hidden yet, nothing is saved; not from the name either.
      await page.replaceIn("dialog[open] .file-field-name", "/account");
      await page.waitFor("why it cannot be saved", `${inDialog}.textContent.includes(${JSON.stringify(examples.save.notHidden)}) && !(${isReady})`);
      await page.accessible("an example with a text that is not hidden yet");
      await page.replaceIn("dialog[open] [data-autofocus]", "It is there");
      await page.press("Enter");
      await sleep(300);
      expect(!existsSync(join(apis, "kept/_examples")), "it was saved without hiding what was written");
      await driver.evaluate(`${inDialog}.querySelector('.file-field-name').focus()`);
      await page.press("Enter");
      await page.waitFor("the text hidden too, and in how many places", `${placesOf("/account")} === ${JSON.stringify(examples.save.places.replace("{{count}}", "1"))}`);
      await page.waitFor("its button ready", isReady);
      await page.clickButton(examples.save.confirm);
      await page.waitForNoDialog();
      const file = "kept/_examples/account/it-is-there.toml";
      const says = await waitForFile(file, 'name = "It is there"');
      expect(says.includes("•••") && !says.includes("hunter") && !says.includes("/account"), `the example has what was hidden:\n${says}`);

      await page.choose(request.sections, "examples");
      await page.waitFor("the example", `document.querySelector('.tab-panel:not([hidden]) .request-section tbody th')?.textContent === 'It is there'`);
      expect(!(await driver.evaluate(`[...document.querySelectorAll('.tree-name')].some((name) => name.textContent.includes('_examples'))`)), "the tree has the examples as a folder");
      await page.accessible("the examples of a request");
      await page.clickButton(examples.showOf.replace("{{name}}", "It is there"), { label: true });
      const notice = "document.querySelector('.tab-panel:not([hidden]) .example-notice')";
      await page.waitFor("whose answer it is", `${notice}?.textContent.startsWith(${JSON.stringify(examples.shown.replace("{{name}}", "It is there"))})`);
      await page.waitForAnswer("200 OK");
      expect((await page.shownBody()).includes("•••"), "the example is not what is shown");
      await page.accessible("an example in the place of the answer");
      await page.shot("86-example-shown-light");
      await page.clickButton(texts.en.dialog.close);
      await page.waitFor("what the tab got", `${notice} === null && [...document.querySelectorAll('.tab-panel:not([hidden]) .body-text')].some((row) => row.textContent.includes('hunter-of-example'))`);
      expect(server.asked("/account") === 1, "an example was sent");

      await page.clickButton(examples.deleteOf.replace("{{name}}", "It is there"), { label: true });
      await page.waitForDialog(examples.deleteText);
      await page.accessible("the question before an example is deleted");
      await page.clickButton(tree.delete);
      await page.waitForNoDialog();
      await page.waitFor("none left", `document.querySelector('.tab-panel:not([hidden]) .request-section')?.textContent === ${JSON.stringify(examples.none)}`);
      expect(!existsSync(join(apis, file)), "its file is still there");
      await page.waitForFocus("what is left where it was", "e !== document.body && e.getClientRects().length > 0");
      await loseTab();
      rmSync(join(apis, "kept"), { recursive: true });
      await page.comeBack();
      await page.waitFor("the folder gone", `![...document.querySelectorAll('.tree-name')].some((name) => name.textContent === 'Kept')`);
      // Seeing an example is no send. The next step starts with nothing in the history.
      expect(counted("true") === 1, "the history does not have the one send");
      await clearHistory();
      for (const deadline = Date.now() + 10_000; counted("true") > 0; await sleep(50)) expect(Date.now() < deadline, "the history was not deleted");
    },
  ],
  [
    "the history is searched at once among 100,000 sends, and an answer leads to the one before",
    async () => {
      const { answer, history, settings } = texts.en;
      const MANY = 100_000;
      const inFront = ".tab-panel:not([hidden])";
      const rows = "document.querySelectorAll('.history-row')";
      const inBoth = async (screen, shot) => {
        for (const theme of ["light", "dark"]) {
          await driver.evaluate(`document.documentElement.dataset.theme = '${theme}'`);
          await page.accessible(`${screen}, in the ${theme} theme`);
          await page.shot(`${shot}-${theme}`);
        }
        await driver.evaluate(`document.documentElement.dataset.theme = 'light'`);
      };
      await page.press("H", { ctrl: true, shift: true });
      await page.waitFor("nothing in it", `document.querySelector('aside.sidebar')?.textContent.includes(${JSON.stringify(history.empty)})`);
      await page.press("E", { ctrl: true, shift: true });
      // One each half a minute, so the first ones are of 35 days ago.
      const now = Date.now();
      inHistory((database) =>
        database
          .prepare(
            `with recursive n(i) as (select 1 union all select i + 1 from n where i < ?1)
             insert into sends (at_ms, environment, unverified, method, address, outcome, status, total_us, request, ending, body, body_kept)
             select ?2 - (?1 - i) * 30000, 'Staging', 0, iif(i % 3 = 0, 'POST', 'GET'), 'https://api.example.test/v1/users/' || i, 'answered',
               iif(i % 50 = 0, 500, 200), 1000 * (i % 900), '{"method":"GET","address":"https://api.example.test"}', '"Cancelled"', null, '"whole"' from n`,
          )
          .run(MANY, now),
      );

      mkdirSync(join(apis, "people"), { recursive: true });
      writeFileSync(join(apis, "people/_folder.toml"), `schema_version = 1\nname = "People"\nbase_url = "${server.address}"\n`);
      writeFileSync(join(apis, "people/find.toml"), 'schema_version = 1\nname = "Find a person"\nmethod = "GET"\nurl = "/people"\nheaders = [{ name = "X-Api-Key", value = "hunter-in-history" }]\n');
      await page.comeBack();
      const row = (name) => `[...document.querySelectorAll('[role=treeitem]')].find((one) => one.querySelector('.tree-name').textContent === '${name}')`;
      const click = async (name) => driver.evaluate(`document.querySelector(${JSON.stringify(await page.mark(name, row(name)))}).click()`);
      await click("People");
      await click("Find a person");
      await page.waitFor("the request", `document.querySelector('${inFront} .request-address')?.value === '/people'`);
      const answered = async (number) => {
        const { url } = await echoed();
        expect(url === `/people?page=${number}`, `the answer in sight is of ${url}, not of page ${number}`);
      };
      for (const number of [1, 2, 3]) {
        await page.replace(".request-address", `/people?page=${number}`);
        await page.sendByCommand();
        for (const deadline = Date.now() + 10_000; counted(`address like '%/people?page=${number}'`) === 0; await sleep(50)) expect(Date.now() < deadline, `the send ${number} was not kept`);
        await page.waitForAnswer("200 OK");
      }
      await answered(3);

      const step = (label) => `document.querySelector('${inFront} .answer-steps [aria-label=${JSON.stringify(label)}]')`;
      const can = (label, does) => page.waitFor(`"${label}" ${does ? "with" : "without"} somewhere to go`, `${step(label)}.getAttribute('aria-disabled') === ${does ? "null" : "'true'"}`);
      const note = `document.querySelector('${inFront} .answer-note')?.textContent.startsWith('From the history')`;
      const addressOf = async (number, isPast) => {
        await page.waitFor(`the page ${number}`, `(${note} === true) === ${isPast}`);
        await answered(number);
      };
      await can(answer.newer, false);
      await can(answer.older, true);
      await page.press("PageUp", { ctrl: true, alt: true });
      await page.waitFor("one of the history", note);
      await addressOf(2, true);
      await inBoth("the answer before", "75-answer-before");
      // With the button, which keeps the focus at the end of the way.
      await driver.evaluate(`${step(answer.older)}.focus()`);
      await driver.evaluate("document.activeElement.click()");
      await can(answer.older, false);
      await addressOf(1, true);
      expect(await driver.evaluate(`document.activeElement === document.body || document.activeElement.closest('${inFront}') !== null`), "the focus left the tab");
      await page.press("PageDown", { ctrl: true, alt: true });
      await can(answer.older, true);
      await addressOf(2, true);
      await page.press("PageDown", { ctrl: true, alt: true });
      await addressOf(3, false);
      await can(answer.newer, false);
      expect(server.asked("/people") === 3, "going from one answer to another sent something");

      await page.clickButton(answer.all, { label: true });
      const says = (text) => page.waitFor(`"${text}"`, `document.querySelector('aside.sidebar .tree-count')?.textContent === ${JSON.stringify(text)}`);
      await says(history.found.replace("{{amount}}", "3"));
      await page.waitFor("whose they are", `document.querySelector('.history-of')?.textContent === ${JSON.stringify(history.of.replace("{{name}}", "Find a person"))}`);
      await page.waitFor("the focus in the list", `document.activeElement === ${rows}[0] && ${rows}[0].textContent.includes('/people?page=3')`);
      await page.waitFor("their day", `[...document.querySelectorAll('.history-day')].map((day) => day.textContent).join() === ${JSON.stringify(history.today)}`);
      await inBoth("what a request sent", "76-history-request");
      await page.clickButton(history.ofAll, { label: true });
      await page.waitFor("those of all", `!document.querySelector('.history-of') && ${rows}.length === 100`);
      await page.waitFor("the focus in the field", "document.activeElement?.matches('.tree-filter-field')");

      // From the last letter to what is found, in the page.
      const look = async (text, expected) => {
        await page.replaceIn(".tree-filter-field", "");
        await page.waitFor("nothing looked for", "document.querySelector('aside.sidebar .tree-count')?.textContent === ''");
        await driver.evaluate(`(() => {
          const said = document.querySelector('aside.sidebar .tree-count');
          window.looked = null;
          const start = performance.now();
          const watching = new MutationObserver(() => { if (said.textContent === ${JSON.stringify(expected)}) { window.looked = performance.now() - start; watching.disconnect(); } });
          watching.observe(said, { childList: true, characterData: true, subtree: true });
        })()`);
        await page.replaceIn(".tree-filter-field", text);
        await says(expected);
        const took = await driver.evaluate("window.looked");
        log(`"${text}" was found among ${counted("true").toLocaleString("en")} in ${took.toFixed(0)} ms`);
        expect(took < 2000, `looking for "${text}" took ${took} ms`);
      };
      await look("STAGING 500 post", history.foundLast.replace("{{amount}}", "100"));
      await page.waitFor("only what was looked for", `[...${rows}].every((row) => row.textContent.includes('POST') && row.textContent.includes('500') && row.textContent.includes('Staging'))`);
      await inBoth("the history looked in", "77-history-search");
      await page.press("ArrowDown");
      await page.waitFor("the focus in the list", `document.activeElement === ${rows}[0]`);
      await look("users/99999", history.found.replace("{{amount}}", "1"));
      for (const secret of ["hunter-in-history", "hunter", "in-history"]) await look(secret, history.nothingFound);
      await page.accessible("a history where nothing was found");
      await page.press("Escape");
      await page.waitFor("all of them again", `${rows}.length === 100 && document.querySelector('.tree-filter-field').value === ''`);

      // For how long: nothing goes when it is chosen, and what is older does with the next send.
      const old = `at_ms < ${now - 30 * 24 * 60 * 60 * 1000}`;
      const before = counted(old);
      expect(before > 10_000, `only ${before} are older`);
      const keepFor = async (label, line) => {
        await page.clickButton(settings.title, { label: true });
        await page.waitForDialog(settings.title);
        await page.clickButton(settings.category.history);
        await page.clickButton(label);
        await saved(line);
      };
      await keepFor(settings.historyMonth, 'keep_for = "month"');
      await inBoth("the settings of the history", "78-settings-history");
      await page.press("Escape");
      await page.waitForNoDialog();
      expect(counted(old) === before, "choosing for how long deleted something");
      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".request-address"))}).focus()`);
      await page.sendByCommand();
      for (const deadline = Date.now() + 20_000; counted(old) > 0; await sleep(100)) expect(Date.now() < deadline, "what is too old is still there");
      // It is kept before anything is deleted: closing the app meanwhile does not lose it.
      const again = counted("address like '%/people?page=3'");
      expect(again === 2, `the send is there ${again} times, and not twice`);
      // One that cannot be deleted is said, while it is too old for what is chosen.
      const isSaid = `[...document.querySelectorAll('.notice')].some((one) => one.textContent.startsWith(${JSON.stringify(texts.en.errors.historyNotDeleted.split("{{")[0])}))`;
      const refuse = (which) => inHistory((database) => database.exec(`create trigger refuse before delete on sends when ${which} begin select raise(abort, 'no'); end`));
      const allow = () => inHistory((database) => database.exec("drop trigger refuse"));
      const ago60 = now - 60 * 24 * 60 * 60 * 1000;
      inHistory((database) =>
        database.exec(`insert into sends (at_ms, unverified, method, address, outcome, total_us, request, ending, body_kept)
          values (${ago60}, 0, 'GET', 'https://a.test/old', 'cancelled', 0, '{}', '"Cancelled"', '"whole"')`),
      );
      refuse(`old.at_ms = ${ago60}`);
      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".request-address"))}).focus()`);
      await page.sendByCommand();
      await page.waitFor("that what is too old is still there", isSaid);
      const chosen = async (label, line, isThere) => {
        await keepFor(label, line);
        await page.press("Escape");
        await page.waitForNoDialog();
        await page.waitFor(`${isThere ? "the" : "no"} notice with ${line}`, `${isSaid} === ${isThere}`);
      };
      await chosen(settings.historyAlways, 'keep_for = "always"', false);
      await chosen(settings.historyMonth, 'keep_for = "month"', true);
      // It is not too old for a year, though nothing was sent since.
      await chosen(settings.historyYear, 'keep_for = "year"', false);
      await chosen(settings.historyMonth, 'keep_for = "month"', true);
      allow();
      // Nor is it there once the person deletes it.
      await look("a.test/old", history.found.replace("{{amount}}", "1"));
      await driver.evaluate(`${rows}[0].focus()`);
      await page.press("Delete");
      await page.waitFor("no notice of what is not there", `!${isSaid}`);
      expect(counted(`at_ms = ${ago60}`) === 0, "the old one is still there");
      await chosen(settings.historyAlways, 'keep_for = "always"', false);

      // What is deleted before a failure is not in the list any more, and it is said.
      const [first, middle] = inHistory((database) => [0, 5000].map((after) => database.prepare("select id, address from sends where address like '%/users/%' order by id limit 1 offset ?").get(after)));
      const gone = first.address.slice(first.address.indexOf("users/"));
      await look(gone, history.found.replace("{{amount}}", "1"));
      refuse(`old.id = ${middle.id}`);
      await page.clickButton(history.clear, { label: true });
      await page.waitForDialog(history.clearTitle);
      await page.clickButton(history.clearConfirm);
      await page.waitForNoDialog();
      await page.waitFor("that the history was not deleted whole", isSaid);
      await says(history.nothingFound);
      expect(counted(`id = ${middle.id}`) === 1, "what could not be deleted is not there");
      allow();
      await page.replaceIn(".tree-filter-field", "");
      await page.waitFor("the rest", `${rows}.length === 100`);

      await page.clickButton(history.clear, { label: true });
      await page.waitForDialog(history.clearTitle);
      const cleared = Date.now();
      await page.clickButton(history.clearConfirm);
      await page.waitForNoDialog();
      await page.waitFor("nothing in it", `document.querySelector('aside.sidebar')?.textContent.includes(${JSON.stringify(history.empty)})`, HISTORY_DELETED_MS);
      log(`the whole history was deleted in ${Date.now() - cleared} ms`);
      await page.waitFor("no notice of the history", `!${isSaid}`);
      await can(answer.older, false);
      await page.press("E", { ctrl: true, shift: true });
      await page.waitFor("the tree back", `document.querySelector('.request-tree')`);
      await loseTab();
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
      rmSync(join(apis, "people"), { recursive: true });
      await page.comeBack();
      await page.waitFor("its folder gone", `!${row("People")}`);
    },
  ],
  [
    "what agents asked for is shown, and an agent's program is set up without losing what its file says",
    async () => {
      const { agents, settings, views } = texts.en;
      const inBoth = async (screen, shot) => {
        for (const theme of ["light", "dark"]) {
          await driver.evaluate(`document.documentElement.dataset.theme = '${theme}'`);
          await page.accessible(`${screen}, in the ${theme} theme`);
          await page.shot(`${shot}-${theme}`);
        }
        await driver.evaluate(`document.documentElement.dataset.theme = 'light'`);
      };
      const panelSays = (text) => `document.querySelector('aside.sidebar')?.textContent.includes(${JSON.stringify(text)})`;
      await page.press("Y", { ctrl: true, shift: true });
      await page.waitFor("no calls", panelSays(agents.empty));
      expect(!existsSync(join(personal, "api/audit.db")), "looking at the calls made an audit");
      await page.accessible("no calls of agents");

      // As an agent's server writes them (`agents/audit.rs`), while the app is open.
      const audit = new DatabaseSync(join(personal, "api/audit.db"));
      audit.exec(
        `create table calls (id integer primary key autoincrement, at_ms integer not null, client text not null, tool text not null, request text, environment text);
         create table endings (call integer primary key references calls (id), at_ms integer not null, outcome text not null, status integer, detail text);
         pragma user_version = 1`,
      );
      const now = Date.now();
      const MANY_CALLS = 230;
      const call = audit.prepare("insert into calls (at_ms, client, tool, request, environment) values (?, ?, ?, ?, ?)");
      const ending = audit.prepare("insert into endings values (?, ?, ?, ?, ?)");
      audit.exec("begin");
      for (let i = 1; i <= MANY_CALLS; i++) {
        const { lastInsertRowid } = call.run(now - (MANY_CALLS - i) * 1_000, "claude-code 2.1", "send_request", `shop/orders/number-${i}`, "staging");
        ending.run(lastInsertRowid, now, "answered", 200, null);
      }
      for (const [tool, request, environment, end] of [
        ["list_requests", null, null, ["listed", null, null]],
        ["send_request", "shop/orders/find", "staging", ["answered", 404, null]],
        ["send_request", "shop/orders/slow", "staging", ["failed", null, "the server did not answer in a minute"]],
        ["send_request", "shop/orders/delete", "production", ["refused", null, "only GET, HEAD and OPTIONS are sent for an agent <b>now</b>"]],
        ["send_request", "shop/orders/last", "staging", null],
      ]) {
        const { lastInsertRowid } = call.run(now, "claude-code 2.1", tool, request, environment);
        if (end !== null) ending.run(lastInsertRowid, now, ...end);
      }
      audit.exec("commit");
      audit.close();
      const rows = "document.querySelectorAll('.history-row')";
      // The window comes back to the front, as after going to the agent's program.
      await driver.evaluate("void window.dispatchEvent(new Event('focus'))");
      await page.waitFor("the last hundred", `${rows}.length === 100 && ${rows}[0].textContent.includes('shop/orders/last')`);
      const shown = await driver.evaluate(`[...${rows}].slice(0, 5).map((row) => row.textContent)`);
      for (const [at, text] of [agents.notSaid, agents.refused, agents.failed, "404", agents.listed].entries()) expect(shown[at].includes(text), `the call ${at} says ${shown[at]}`);
      await page.clickButton(agents.older);
      await page.waitFor("the ones before", `${rows}.length === 200`);
      await page.clickButton(agents.older);
      await page.waitFor("all of them", `${rows}.length === ${MANY_CALLS + 5} && ![...document.querySelectorAll('button')].some((b) => b.textContent === ${JSON.stringify(agents.older)})`);
      // From the keyboard: its command goes to the first one, and Enter opens it in its place.
      const again = new DatabaseSync(join(personal, "api/audit.db"));
      again.exec("pragma busy_timeout = 5000");
      again.prepare("insert into calls (at_ms, client, tool, request) values (?, 'claude-code 2.1', 'send_request', '')").run(now);
      again.close();
      await page.press("Y", { ctrl: true, shift: true });
      await page.waitFor("the new one, over all the others", `${rows}.length === ${MANY_CALLS + 6} && ${rows}[0].textContent.includes('send_request')`);
      await page.waitFor("the focus in the one that was the first", `document.activeElement === ${rows}[1]`);
      await page.press("ArrowDown");
      await page.press("Enter");
      await page.waitFor("why it was refused, as text", `document.querySelector('.call-details')?.textContent.includes('for an agent <b>now</b>') && document.activeElement.ariaExpanded === 'true'`);
      await inBoth("the calls of agents", "79-agents-calls");

      // Its button in the panel opens the settings.
      await page.clickButton(agents.settings, { label: true });
      await page.waitForDialog(agents.intro);
      await page.waitForDialog(agents.setup.noClient.replace("{{client}}", agents.clients.claudeCode));
      const claude = join(clientsHome, ".claude.json");
      expect(!existsSync(clientsHome), "looking at the programs wrote something");
      expect(!(await driver.evaluate(`document.querySelector('dialog[open]').textContent`)).includes(agents.add.replace("{{client}}", agents.clients.claudeCode)), "it can be added to a program that is not there");
      mkdirSync(clientsHome);
      await page.press("Escape");
      await page.waitForNoDialog();
      await page.clickButton(agents.settings, { label: true });
      await page.waitForDialog(agents.setup.notThere);
      await inBoth("the settings of the agents", "80-settings-agents");
      const written = await driver.evaluate(`document.querySelector('dialog[open] textarea').value`);
      expect(JSON.parse(written).mcpServers.spelaionapi.args[0] === "mcp", `what is added is\n${written}`);
      await page.clickButton(agents.add.replace("{{client}}", agents.clients.claudeCode));
      await page.waitForDialog(agents.setup.ready);
      expect(readFileSync(claude, "utf8") === written, `the file says\n${readFileSync(claude, "utf8")}`);
      await page.accessible("a program that is set up");
      await page.shot("81-settings-agents-ready-light");

      // One with other servers keeps them, and one that does not load is left alone.
      const cursor = join(clientsHome, ".cursor/mcp.json");
      mkdirSync(join(clientsHome, ".cursor"));
      const others = '{\n    "mcpServers": {\n        "other": { "command": "o", "env": { "KEY": "hunter-of-another" } }';
      writeFileSync(cursor, `${others}\n    }\n}\n`);
      const codex = join(clientsHome, ".codex/config.toml");
      mkdirSync(join(clientsHome, ".codex"));
      writeFileSync(codex, 'model = "x"\nkey = hunter-of-another\n');
      await page.press("Escape");
      await page.waitForNoDialog();
      await page.clickButton(agents.settings, { label: true });
      await page.waitForDialog(agents.setup.ready);
      await page.select(agents.program, "cursor");
      await page.waitForDialog(agents.setup.notThere);
      await page.clickButton(agents.add.replace("{{client}}", agents.clients.cursor));
      await page.waitForDialog(agents.setup.ready);
      const kept = readFileSync(cursor, "utf8");
      expect(kept.startsWith(`${others},\n        "spelaionapi": {`), `its file says\n${kept}`);
      await page.select(agents.program, "codex");
      const said = await page.waitForDialog(agents.problem.notValid.replace("{{line}}", "2"));
      expect(!said.includes("hunter-of-another"), "what the file says is shown");
      expect(!said.includes(agents.add.replace("{{client}}", agents.clients.codex)), "it can be added to a file that does not load");
      await page.accessible("a program whose file does not load");
      await page.shot("82-settings-agents-unusable-light");
      await page.clickButton(agents.showCalls);
      await page.waitForNoDialog();
      await page.waitFor("the calls with the focus", `document.activeElement?.matches('.history-row') && document.querySelector('#side-panel-title').textContent === ${JSON.stringify(views.agents)}`);
      expect(settings.category.agents === views.agents, "the page and the view have two names");
      await page.press("E", { ctrl: true, shift: true });
      await page.waitFor("the tree back", `document.querySelector('.request-tree')`);
    },
  ],
  [
    "a collection of Postman's arrives with its environment, its secrets in no file, and what is left out is told",
    async () => {
      const { postman, palette, ask, environment } = texts.en;
      const files = postmanFiles();
      const list = "dialog[open] textarea";
      await page.press("T", { ctrl: true });
      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), palette.commands.import_postman);
      await page.press("Enter");
      await page.waitForDialog(postman.title);
      await driver.typeInto(await page.mark("the files", `document.querySelector('${list}')`), join(personal, "api/settings.toml"));
      await page.clickButton(postman.read);
      await page.waitFor("why it is not read", `document.querySelector('dialog[open] .dialog-error')?.textContent.includes('settings.toml: it is neither ')`);
      await page.accessible("the dialog that asks for the files");
      await page.shot("53-import-files-light");
      const others = await readOthers(postman, "58-import-others-light");
      const all = ["Smoke stock", "Smoke mail", "Local", "Smoke stock / items / List", "Smoke stock / Live: WebSocket", "box → box", "token"];
      all.push("Smoke gym", "Smoke gym / Doors: gRPC", "${[ uuid.v4(…) ]} → dynamic.uuid.v4", "Smoke library", "Smoke library / Books");
      expect(all.every((one) => others.includes(one)), `the dialog says\n${others}`);
      expect(!others.includes("hunter") && !others.includes("steal"), "the dialog shows a secret or a script");
      expect(!existsSync(join(apis, "smoke-stock")), "reading wrote a file");
      // With an OpenAPI too: what is chosen of it, and where the secrets of the others go.
      await fillFiles([openapiFile(), ...otherFiles()]);
      await page.clickButton(postman.read);
      await page.waitForDialog(postman.otherFiles);
      const together = await driver.evaluate("document.querySelector('dialog[open]').textContent");
      const each = ["Smoke stock", "Smoke mail", "Smoke gym", "Smoke library", "Smoke pets", "models.yaml", postman.secretsGo];
      expect(each.every((one) => together.includes(one)), `the dialog says\n${together}`);
      expect(!together.includes("hunter"), "the dialog shows a secret");
      await page.accessible("what an OpenAPI and the other programs have");
      await page.shot("85-import-together-light");
      await page.clickButton(postman.back);
      await page.waitForDialog(postman.files);
      await fillFiles(files);
      await page.clickButton(postman.read);
      await page.waitForDialog(postman.leftOut);
      const said = await driver.evaluate("document.querySelector('dialog[open]').textContent");
      expect(["Smoke shop", "Smoke local", "requests: 2", "Smoke shop / Orders / Create", "$nothing → dynamic.nothing", "token"].every((one) => said.includes(one)), `the dialog says\n${said}`);
      expect(!said.includes("hunter"), "the dialog shows a secret");
      expect(!existsSync(join(apis, "smoke-shop")), "reading wrote a file");
      await driver.evaluate("document.querySelector('dialog[open] details').open = true");
      await page.accessible("what an import has");
      await page.shot("54-import-light");
      // The system's keychain is the person's: the test keeps nothing in it.
      await driver.evaluate("document.querySelector('dialog[open] [data-value=nowhere]').click()");
      await page.clickButton(postman.import);
      await page.waitForNoDialog();
      const file = await waitForFile("smoke-shop/orders/create.toml", "/echo");
      const local = readFileSync(join(personal, "environments/smoke-local.toml"), "utf8");
      const folder = written("smoke-shop/_folder.toml");
      for (const text of [file, folder, local]) expect(!text.includes("hunter") && !text.includes("steal"), `a secret or a script is in\n${text}`);
      await page.waitFor("the environment that came", `document.querySelector('.tab-panel:not([hidden]) .environment-name')?.textContent === 'Smoke local'`);
      await page.waitFor("the collection in the tree", `[...document.querySelectorAll('.tree-name')].some((name) => name.textContent === 'Smoke shop')`);
      expect(server.asked("/echo-of-postman") === 0, "an import sent something");

      // It is sent as Postman did.
      await page.press("E", { ctrl: true, shift: true });
      await page.replaceIn(".tree-filter-field", "create");
      await page.press("Enter");
      await page.waitFor("the request in a tab", `document.querySelector('.tab-panel:not([hidden]) .request-address')?.value === '/echo'`);
      // The keys of a send are the app's in the filter too, where Enter alone opens a request.
      await page.waitFor("the focus in the address", `document.activeElement?.matches('.request-address')`);
      await driver.evaluate("document.querySelector('.tree-filter-field').focus()");
      await page.sendByCommand();
      await page.waitForDialog(ask.secretsTitle);
      await page.fill("token", "hunter2");
      await page.press("Enter");
      await page.waitForNoDialog();
      await page.waitForAnswer("200 OK");
      const { method, headers, body } = await echoed();
      expect(method === "POST" && headers.includes("Bearer hunter2") && body === '{"customer": 42}', `the server got ${method} ${headers.join(" ")} ${body}`);

      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".environment-picker"))}).click()`);
      await page.clickButton(environment.none);
      await page.replaceIn(".tree-filter-field", "");
      await page.press("W", { ctrl: true });
      await page.waitForTabs(["New request 1*"]);
      await page.press("W", { ctrl: true });
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
      rmSync(join(apis, "smoke-shop"), { recursive: true });
      rmSync(join(personal, "environments/smoke-local.toml"));
      await page.comeBack();
      await page.waitFor("the collection gone", `![...document.querySelectorAll('.tree-name')].some((name) => name.textContent === 'Smoke shop')`);
    },
  ],
  [
    "an OpenAPI arrives as a collection with an environment for each server, and its other file is read only when it is said",
    async () => {
      const { postman, palette, ask, environment } = texts.en;
      const says = (...all) => all.map((text) => `document.querySelector('dialog[open]').textContent.includes(${JSON.stringify(text)})`).join(" && ");
      const had = readdirSync(join(personal, "environments"));
      const environments = () => readdirSync(join(personal, "environments")).filter((one) => !had.includes(one));
      const folders = (count) => postman.folders.replace("{{count}}", count);
      await page.press("T", { ctrl: true });
      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), palette.commands.import_postman);
      await page.press("Enter");
      await page.waitForDialog(postman.title);
      await fillFiles([openapiFile()]);
      await page.clickButton(postman.read);
      await page.waitForDialog(postman.leftOut);
      await page.waitFor("the other file asked about", says("Smoke pets", "Local", "Live", postman.otherFiles, "models.yaml", postman.secretsAsked, folders(1)));
      expect(!(await driver.evaluate(says("hunter"))), "the dialog shows a secret");
      expect(!(await driver.evaluate(says(postman.secretsGo + postman.keychain))), "it asks where to keep secrets that have no value");
      await page.accessible("what an OpenAPI has");
      await page.shot("83-import-openapi-light");
      await page.clickButton(postman.readOtherFiles);
      await page.waitFor("the other file read", `!(${says(postman.otherFiles)})`);
      await driver.evaluate("document.querySelector('dialog[open] [data-value=path]').click()");
      await page.waitFor("a folder for each path", says(folders(2)));
      await driver.evaluate("document.querySelector('dialog[open] [data-value=tag]').click()");
      await page.waitFor("a folder for each tag", says(folders(1)));
      expect(!existsSync(join(apis, "smoke-pets")), "reading wrote a file");
      await page.clickButton(postman.import);
      await page.waitForNoDialog();
      const file = await waitForFile("smoke-pets/pets/add-a-pet.toml", "/echo");
      expect(file.includes("Luna"), `the example of the other file is not in\n${file}`);
      const made = [file, written("smoke-pets/_folder.toml"), written("smoke-pets/pets/see-a-pet.toml"), ...environments().map((name) => readFileSync(join(personal, "environments", name), "utf8"))];
      expect(environments().length === 2, `the environments that came are ${environments().join(", ")}`);
      for (const text of made) expect(!text.includes("hunter"), `a secret is in\n${text}`);
      expect(server.asked("/echo-of-openapi/7") === 0, "an import sent something");

      // It is sent to the server that is chosen.
      await page.press("E", { ctrl: true, shift: true });
      await page.replaceIn(".tree-filter-field", "add a pet");
      await page.press("Enter");
      await page.waitFor("the request in a tab", `document.querySelector('.tab-panel:not([hidden]) .request-address')?.value.endsWith('/echo')`);
      // With more than one, the person says which.
      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".environment-picker"))}).click()`);
      await page.clickButton("Smoke pets (Local)");
      await page.sendByCommand();
      await page.waitForDialog(ask.secretsTitle);
      await page.replaceIn("dialog[open] input", "hunter2");
      await page.press("Enter");
      await page.waitForNoDialog();
      await page.waitForAnswer("200 OK");
      const { method, headers, body } = await echoed();
      expect(method === "POST" && headers.includes("Bearer hunter2") && JSON.parse(body).name === "Luna" && JSON.parse(body).legs === 4, `the server got ${method} ${headers.join(" ")} ${body}`);

      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".environment-picker"))}).click()`);
      await page.clickButton(environment.none);
      await page.replaceIn(".tree-filter-field", "");
      await page.press("W", { ctrl: true });
      await page.waitForTabs(["New request 1*"]);
      await page.press("W", { ctrl: true });
      await page.waitFor("no tab", `!document.querySelector('.tab')`);
      rmSync(join(apis, "smoke-pets"), { recursive: true });
      for (const one of environments()) rmSync(join(personal, "environments", one));
      await page.comeBack();
      await page.waitFor("the collection gone", `![...document.querySelectorAll('.tree-name')].some((name) => name.textContent === 'Smoke pets')`);
    },
  ],
  [
    "a request is written in a tab, and a second one opens beside it",
    async () => {
      await page.press("T", { ctrl: true });
      await page.waitForTabs(["New request 1*"]);
      await page.waitFor("the focus in the address", `document.activeElement?.matches('.request-address')`);
      await page.choose(texts.en.request.sections, "body");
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
      const asked = server.asked("/echo");
      await page.sendTo(`${server.address}/echo`);
      await page.waitForAnswer("200 OK");
      const { method: sent, headers, body } = await echoed();
      const type = headers[headers.findIndex((name) => name.toLowerCase() === "content-type") + 1];
      expect(sent === "POST" && type === "application/json" && body === '{"name": "ana", "age": 42}', `the server got ${sent} ${type} ${body}`);
      expect(server.asked("/echo") === asked + 1, `the server was asked ${server.asked("/echo") - asked} times`);
      await page.searchFor("NAME");
      await page.waitFor("the match marked", `document.querySelector('.body-mark')?.textContent === 'name'`);
      await page.accessible("an answer in the light theme");
      await page.shot("11-answer-light");
      await page.sendTo("http://127.0.0.1:1/");
      await page.waitForAnswer(texts.en.answer.failedIn.tcp);
      await page.waitFor("why, and that nothing arrived", `document.querySelector('.answer-problem')?.textContent.includes('port 1. The server did not receive the request.')`);
      await page.waitFor("how long it took", `document.querySelector('.facts')?.textContent.includes('Connecting')`);
      await page.accessible("a request with no answer");
      await page.shot("12-no-answer-light");
      await page.clickButton("New request", { label: true });
      await page.waitForTabs(["New request 1", "New request 2*"]);
    },
  ],
  [
    "an answer goes below the request or beside it, or one of them has the whole tab",
    async () => {
      const { answer, settings } = texts.en;
      await page.press("1", { ctrl: true });
      await page.waitForTabs(["New request 1*", "New request 2"]);
      await page.sendTo(`${server.address}/echo`);
      await page.waitForAnswer("200 OK");
      const inTab = (selector) => `document.querySelector('.tab-panel:not([hidden]) ${selector}')`;
      const place = (expected) => page.waitFor(`the answer ${expected}`, `(() => { const r = ${inTab(".request-parts")}.getBoundingClientRect(), a = ${inTab(".answer-part")}.getBoundingClientRect(); return r.width > 0 && a.width > 0 && r.height > 0 && a.height > 0 && ${expected === "beside" ? "r.top === a.top && r.right <= a.left" : "r.left === a.left && r.bottom <= a.top"}; })()`);
      const size = (percent) => page.waitFor(`an answer of ${percent} %`, `${inTab("[role=separator]")}?.getAttribute('aria-valuenow') === '${percent}' && (() => { const r = ${inTab(".request-parts")}.getBoundingClientRect(), a = ${inTab(".answer-part")}.getBoundingClientRect(); const [one, other] = r.top === a.top ? [r.width, a.width] : [r.height, a.height]; return Math.abs((other / (one + other)) * 100 - ${percent}) < 1; })()`);
      /** Nothing to press or write in goes out of the tab. */
      const fits = async (where) => {
        const out = await driver.evaluate(`(() => { const tab = ${inTab(".answer-split")}.closest('.tab-panel').getBoundingClientRect();
          return [...document.querySelectorAll('.tab-panel:not([hidden]) :is(button, input, select, .body-view, .cm-editor)')].filter((one) => one.getClientRects().length > 0)
            .filter((one) => { const { left, right } = one.getBoundingClientRect(); return left < tab.left - 1 || right > tab.right + 1; })
            .map((one) => one.getAttribute('aria-label') ?? one.textContent ?? one.className); })()`);
        expect(out.length === 0, `${where}, these go out of the tab: ${out.join(", ")}`);
        // What is written and what is read can be reached, however low the window is.
        const seen = await driver.evaluate(`(() => [...document.querySelectorAll('.tab-panel:not([hidden]) :is(.request-editor, .body-view, .request-address)')].map((one) => {
          one.scrollIntoView({ block: 'nearest' });
          const { left, top, width, height } = one.getBoundingClientRect();
          const at = document.elementFromPoint(left + width / 2, top + Math.min(height, 40) / 2);
          return { name: one.className, width: Math.round(width), height: Math.round(height), inSight: one.contains(at) };
        }))()`);
        expect(seen.length === 3 && seen.every((one) => one.inSight && one.width >= 100), `${where}, not all is in sight: ${JSON.stringify(seen)}`);
      };
      const line = () => page.inFront("[role=separator]");
      // The screen can be too small for the window to have room for both, as on GitHub's Windows.
      await driver.resize?.({ width: 1280, height: 800 });
      await place("below");
      await driver.pressKey(await line(), "ArrowUp");
      await size(55);
      await saved("size_below = 55");

      await page.press("L", { ctrl: true, alt: true });
      await place("beside");
      await saved('place = "beside"');
      await size(50);
      await fits("beside");
      await page.accessible("an answer beside its request");
      await page.shot("60-beside-light");
      await driver.pressKey(await line(), "ArrowRight");
      await driver.pressKey(await line(), "ArrowRight");
      await size(40);
      await saved("size_beside = 40", "size_below = 55");
      // As it is dragged, and never past where one of them would have no room.
      await driver.evaluate(`(() => { const line = ${inTab("[role=separator]")}; const { left, top } = line.getBoundingClientRect(); line.setPointerCapture = () => {};
        const send = (type, x) => line.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, pointerId: 1, clientX: x, clientY: top }));
        send('pointerdown', left); send('pointermove', left - 5000); send('lostpointercapture', left - 5000); })()`);
      await size(80);
      await saved("size_beside = 80");
      await driver.evaluate(`${inTab("[role=separator]")}.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))`);
      await size(50);
      await saved("size_beside = 50");

      // The keys go through the request first, wherever the answer is.
      const order = `(() => { const r = ${inTab(".request-parts")}, a = ${inTab(".answer-part")}, line = ${inTab("[role=separator]")}; return Boolean(r.compareDocumentPosition(line) & 4) && Boolean(line.compareDocumentPosition(a) & 4) && getComputedStyle(r).order === '0' && getComputedStyle(a).order === '0' && getComputedStyle(r.parentElement).flexDirection === 'row'; })()`;
      expect(await driver.evaluate(order), "the answer goes before the request");

      const alone = (selector, other) => page.waitFor(`only ${selector}`, `${inTab(selector)}.getClientRects().length > 0 && ${inTab(other)}.getClientRects().length === 0 && ${inTab("[role=separator]")} === null`);
      const focused = (selector) => page.waitFor(`the focus in ${selector}`, `document.activeElement?.closest(${JSON.stringify(selector)}) !== null && document.activeElement.getClientRects().length > 0`);
      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".cm-content"))}).focus()`);
      await page.press("M", { ctrl: true, alt: true });
      await alone(".answer-part", ".request-parts");
      await focused(".answer-part");
      await page.accessible("only the answer");
      await page.shot("61-only-answer-light");
      // It is sent from there too, and what it gets is there.
      const asked = server.asked("/echo");
      await page.sendByCommand();
      await page.waitFor("the new answer", `${inTab(".answer-status")}?.textContent === '200 OK'`);
      expect(server.asked("/echo") === asked + 1, "it was not sent once");
      await alone(".answer-part", ".request-parts");
      await page.press("R", { ctrl: true, alt: true });
      await alone(".request-parts", ".answer-part");
      await focused(".request-parts");
      await page.accessible("only the request");
      // What is sent is wanted.
      await page.sendByCommand();
      await place("beside");
      await page.waitForAnswer("200 OK");
      await page.press("R", { ctrl: true, alt: true });
      await page.press("R", { ctrl: true, alt: true });
      await place("beside");

      // What has the focus in an answer goes with it when it is sent again: the new one takes it. Until then it is
      // on nothing at no moment, nor in the request, where the next key would write.
      const parts = `[role=radiogroup][aria-label=${JSON.stringify(answer.sections)}]`;
      for (const [what, selector] of [
        ["its parts", `${parts} [aria-checked=true]`],
        ["its search", ".body-search-field"],
        ["its text", ".body-view"],
      ]) {
        await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(`.answer ${selector}`))}).focus()`);
        await focused(selector);
        await driver.evaluate(`(() => { const lost = window.focusLostBySmoke = []; const look = () => { if (window.focusLostBySmoke !== lost) return;
          const now = document.activeElement; if (now === null || now === document.body || now.closest('.request-parts, .request-line')) lost.push(${inTab(".answer-status")}?.textContent ?? 'no answer'); requestAnimationFrame(look); }; look(); })()`);
        const before = server.asked("/echo");
        await page.sendByCommand();
        for (const deadline = Date.now() + 10_000; server.asked("/echo") === before && Date.now() < deadline; ) await sleep(20);
        expect(server.asked("/echo") === before + 1, `from ${what} it was asked ${server.asked("/echo") - before} times`);
        await page.waitForAnswer("200 OK");
        await focused(".answer");
        const lost = await driver.evaluate("(() => { const lost = window.focusLostBySmoke; window.focusLostBySmoke = null; return lost; })()");
        expect(lost.length === 0, `sent from ${what}, the focus was on nothing, or in the request, with: ${lost.join(", ")}`);
        await page.accessible(`an answer sent again from ${what}`);
      }

      if (driver.resize) {
        // The window at its smallest, with the interface at 100 % and at 150 %, and one at 150 % where both have room.
        for (const [what, width, height, where] of [
          ["the smallest window", 900, 600, "below"],
          ["the smallest window at 150 %", 600, 400, "below"],
          ["a big window at 150 %", 1280, 720, "beside"],
        ]) {
          await driver.resize({ width, height });
          await place(where);
          await fits(what);
          await page.accessible(what);
          await page.shot(`62-${width}-light`);
        }
        await driver.resize({ width: 900, height: 600 });
        await place("below");
        // Without the side panel there is room, and it goes where it was chosen.
        await page.press("B", { ctrl: true });
        await place("beside");
        await fits("the smallest window with no side panel");
        await page.shot("62-900-no-panel-light");
        await page.press("B", { ctrl: true });
        await driver.resize(null);
      } else log("NOT TESTED here: this driver cannot give the page another size");

      // The same from the settings.
      await page.clickButton("Settings", { label: true });
      await page.waitForDialog("Appearance");
      await page.accessible("where an answer goes, in the settings");
      await page.shot("63-settings-response-light");
      await page.clickButton(settings.responseBelow);
      await saved('place = "below"');
      await page.press("Escape");
      await page.waitForNoDialog();
      await place("below");
      await size(55);
      await driver.pressKey(await line(), "ArrowDown");
      await saved("size_below = 50");
      await page.sendTo("http://127.0.0.1:1/");
      await page.waitForAnswer(answer.failedIn.tcp);
      await page.press("2", { ctrl: true });
      await page.waitForTabs(["New request 1", "New request 2*"]);
    },
  ],
  [
    "the address and its rows say the same, and what is turned off is not sent",
    async () => {
      const { rows } = texts.en;
      const labelled = (text, row) => `[aria-label=${JSON.stringify(text.replace("{{row}}", row))}]`;
      const address = (what, expected) => page.waitFor(what, `document.querySelector('.tab-panel:not([hidden]) .request-address').value === ${JSON.stringify(expected)}`);
      const click = async (selector) => driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(selector))}).click()`);
      await page.replace(".request-address", `${server.address}/users/{id}?tag=a+b&tag=%26#end`);
      await page.waitFor("the row of each parameter", `[...document.querySelectorAll('.tab-panel:not([hidden]) .rows-field')].map((field) => field.value).join('|') === '|tag|a b||tag|&|||'`);
      await page.sendByCommand();
      await page.waitFor("a path with no value refused", `document.querySelector('.tab-panel:not([hidden]) .request-refused')?.textContent.startsWith('“id” has no value')`);
      await page.replace(`[aria-label="${rows.path.valueOf.replace("{{name}}", "id")}"]`, "7/8");
      await page.replace(labelled(rows.parameter.nameOf, 3), "page");
      await page.replace(labelled(rows.parameter.valueOf, 3), "1 & 2");
      await address("the row written in the address", `${server.address}/users/{id}?tag=a+b&tag=%26&page=1%20%26%202#end`);
      await click(labelled(rows.parameter.enabledOf, 1));
      await address("the row out of the address", `${server.address}/users/{id}?tag=%26&page=1%20%26%202#end`);
      await page.choose(texts.en.request.sections, "headers");
      for (const [row, name, value] of [[1, "X-On", "yes"], [2, "X-Off", "no"], [3, "X-Gone", "no"]]) {
        await page.replace(labelled(rows.header.nameOf, row), name);
        await page.replace(labelled(rows.header.valueOf, row), value);
      }
      await click(labelled(rows.header.enabledOf, 2));
      await click(labelled(rows.header.removeOf, 3));
      await page.waitFor("the focus in the row after it", `document.activeElement?.matches('.rows-field-name') && document.activeElement.value === ''`);
      await page.sendByCommand();
      await page.waitForAnswer("200 OK");
      const { method, url, headers } = await echoed();
      expect(method === "GET" && url === "/users/7%2F8?tag=%26&page=1%20%26%202", `the server was asked for ${method} ${url}`);
      expect(headers.includes("X-On") && !headers.includes("X-Off") && !headers.includes("X-Gone"), `the server got the headers ${headers.join(", ")}`);
      await sleep(500);
      expect(server.asked("/users/7%2F8") === 1, `with the keys held the server was asked ${server.asked("/users/7%2F8")} times`);
      await page.accessible("a request with its headers");
      await page.choose(texts.en.answer.sections, "headers");
      await page.waitFor("the answer's headers", `document.querySelector('.tab-panel:not([hidden]) .answer-page')?.textContent.includes('application/json')`);
      await page.accessible("the headers of an answer");
      await page.shot("14-headers-light");
      await page.choose(texts.en.request.sections, "parameters");
      await page.choose(texts.en.answer.sections, "timings");
      await page.waitFor("the timings", `['Waiting for the response', 'Total', 'The connection was already open.', 'HTTP/1.1'].every((text) => document.querySelector('.tab-panel:not([hidden]) .answer-page')?.textContent.includes(text))`);
      await page.accessible("a request with its parameters, and the timings of its answer");
      await page.shot("15-parameters-timings-light");
      await page.choose(texts.en.answer.sections, "body");
    },
  ],
  [
    "a path shows only what it finds, says where it is wrong, and is offered again",
    async () => {
      const { path, place, views } = texts.en.answer;
      const shown = (text) => page.waitFor(`the body ${text}`, `[...document.querySelectorAll('.tab-panel:not([hidden]) .body-text')].map((row) => row.textContent).join('\\n') === ${JSON.stringify(text)}`);
      const starts = (text) => page.waitFor(`a body from ${text}`, `document.querySelector('.tab-panel:not([hidden]) .body-text')?.textContent === ${JSON.stringify(text)}`);
      const says = (selector, text) => page.waitFor(text, `document.querySelector('.tab-panel:not([hidden]) ${selector}')?.textContent === ${JSON.stringify(text)}`);
      const lookFor = async (text) => driver.pressKey(await page.replace(".body-path-field", text), "Enter");
      const offered = async () => {
        await page.clickButton(path.recent, { label: true });
        await page.waitFor("the menu of paths", "document.querySelector('.menu')");
        return driver.evaluate("[...document.querySelectorAll('.menu > button')].map((item) => item.textContent)");
      };
      const chooseOffered = async (text) => driver.evaluate(`document.querySelector(${JSON.stringify(await page.mark(`the item ${text}`, `[...document.querySelectorAll('.menu > button')].find((item) => item.textContent === ${JSON.stringify(text)})`))}).click()`);
      await page.sendTo(`${server.address}/orders`);
      await starts("{");
      await lookFor("$.orders[?@.paid == true].customer.name");
      await shown('[\n  "Ana Prado",\n  "Marta Gil"\n]');
      await says(".body-path .body-search-outcome", path.found.replace("{{amount}}", "2"));
      await page.accessible("what a path finds in an answer");
      await page.shot("33-path-light");
      // Its mistakes are told with their place, over the whole answer.
      await lookFor("$.orders[?@.paid = true]");
      await page.waitFor("where the path is wrong", `/character 18\\.$/.test(document.querySelector('.tab-panel:not([hidden]) .body-path-problem')?.textContent)`);
      await starts("{");
      await page.accessible("a path that is not well written");
      await page.shot("34-path-mistake-light");
      await lookFor("$.nobody");
      await says(".answer-empty", path.nothing);
      await lookFor("$.orders[1].total");
      await shown("8");
      const recent = await offered();
      expect(JSON.stringify(recent.slice(0, 3)) === JSON.stringify(["$.orders[1].total", "$.nobody", "$.orders[?@.paid == true].customer.name"]), `the paths offered are ${recent.join(" | ")}`);
      await chooseOffered(path.pin);
      await offered();
      await chooseOffered("$.nobody");
      await says(".answer-empty", path.nothing);
      expect((await offered())[0] === "$.orders[1].total", "the pinned path is not the first");
      await chooseOffered("$.orders[1].total");
      // It stays from one answer to the next.
      await page.sendTo(`${server.address}/orders?page=2`);
      await page.waitForAnswer("200 OK");
      await shown("8");
      await page.clickButton(path.clear, { label: true });
      await starts("{");
      // The way to where a match is, and from there by the keyboard.
      await page.searchFor("Cádiz");
      const way = (steps) => page.waitFor(`the way ${steps.join(" ")}`, `JSON.stringify([...document.querySelectorAll('.tab-panel:not([hidden]) .body-place-steps > li')].map((step) => step.textContent)) === ${JSON.stringify(JSON.stringify(steps))}`);
      await way(["$", "orders", "[1]", "customer", "city"]);
      await page.accessible("the way to a place of an answer");
      await page.shot("35-place-light");
      const view = await page.inFront(".body-view");
      await driver.pressKey(view, "ArrowUp", { alt: true });
      await way(["$", "orders", "[1]", "customer", "name"]);
      const row = await page.mark("a row", `[...document.querySelectorAll('.tab-panel:not([hidden]) .body-row')].find((one) => one.textContent.includes('"total": 8'))`);
      await driver.evaluate(`(() => { const row = document.querySelector(${JSON.stringify(row)}); const box = row.querySelector('.body-text').getBoundingClientRect(); row.querySelector('.body-text').dispatchEvent(new MouseEvent('click', { bubbles: true, clientX: box.left + 60, clientY: box.top + box.height / 2 })); })()`);
      await way(["$", "orders", "[1]", "total"]);
      await page.waitFor("the copy button", `document.querySelector('.tab-panel:not([hidden]) [aria-label=${JSON.stringify(place.copy)}]')`);
      await page.sendTo(`${server.address}/feed`);
      await starts('<feed xmlns:m="urn:media">');
      await lookFor("//entry[title='Bread']/m:thumb/@url");
      await shown("/bread.png");
      await lookFor("//entry[has(title)]");
      await says(".body-path-problem", path.at.replace("{{problem}}", path.mistake.function.replace("{{name}}", "has")).replace("{{place}}", "9"));
      await page.clickButton(path.clear, { label: true });
      await starts('<feed xmlns:m="urn:media">');
      await page.choose(views, "raw");
      await page.waitFor("the feed as it came", `document.querySelector('.tab-panel:not([hidden]) .body-text')?.textContent.startsWith('<feed xmlns:m="urn:media"><entry')`);
      await page.choose(views, "best");
    },
  ],
  [
    "a list is shown as a table that is sorted, filtered and copied, however long it is",
    async () => {
      const { views, path, table, noTable } = texts.en.answer;
      const inFront = (selector) => `document.querySelector('.tab-panel:not([hidden]) ${selector}')`;
      /** The cells in sight, row by row, each one by its place: the ones in the page are in the order in which they came into sight. */
      const cells = `[...document.querySelectorAll('.tab-panel:not([hidden]) .table-row')].sort((a, b) => a.ariaRowIndex - b.ariaRowIndex).map((row) => [...row.querySelectorAll('.table-cell')].sort((a, b) => a.ariaColIndex - b.ariaColIndex).map((cell) => (cell.querySelector('.table-text') ?? cell).textContent).join('|'))`;
      const shown = (rows) => page.waitFor(`the table ${rows.join(" / ")}`, `JSON.stringify(${cells}) === ${JSON.stringify(JSON.stringify(rows))}`);
      const amount = (text) => page.waitFor(text, `${inFront(".body-search-outcome")}?.textContent === ${JSON.stringify(text)}`);
      // Found and clicked at once: the names are new ones each time that the table is arranged.
      const sort = (text) =>
        page.waitFor(`the column ${text}`, `(() => { const name = [...document.querySelectorAll('.tab-panel:not([hidden]) .table-name')].find((one) => one.title === ${JSON.stringify(text)}); name?.click(); return name !== undefined; })()`);
      // The person's own clipboard is never touched.
      await driver.evaluate(`Object.defineProperty(navigator.clipboard, 'writeText', { configurable: true, value: async (text) => { window.copiedBySmoke = text; } })`);
      const copied = (text) => page.waitFor(`${JSON.stringify(text)} copied`, `window.copiedBySmoke === ${JSON.stringify(text)}`);

      await page.sendTo(`${server.address}/orders`);
      await page.choose(views, "table");
      await page.waitFor("why there is no table", `[...document.querySelectorAll('.tab-panel:not([hidden]) .answer-empty')].some((said) => said.textContent === ${JSON.stringify(noTable.notList)})`);
      await driver.pressKey(await page.replace(".body-path-field", "$.orders"), "Enter");
      const names = "id|customer|total|paid|lines";
      const [ana, luis, marta] = [
        '1001|{"name":"Ana Prado","city":"Lugo"}|24.5|true|[{"product":"Tea","units":2}]',
        '1002|{"name":"Luis Vega","city":"Cádiz"}|8|false|[{"product":"Bread","units":1}]',
        '1003|{"name":"Marta Gil","city":"Lugo"}|61.2|true|[{"product":"Honey","units":3},{"product":"Tea","units":1}]',
      ];
      await shown([names, ana, luis, marta]);
      await amount(table.rows.replace("{{amount}}", "3"));
      await sort("total");
      await shown([names, luis, ana, marta]);
      await sort("total");
      await shown([names, marta, ana, luis]);
      await page.accessible("an answer as a table");
      await page.shot("36-table-light");
      await page.replace(".body-search-field", "LUGO");
      await shown([names, marta, ana]);
      await amount(table.seen.replace("{{amount}}", "2").replace("{{rows}}", "3"));
      await page.clickButton(table.copy, { label: true });
      await copied(`id,customer,total,paid,lines\r\n${[
        '1003,"{""name"":""Marta Gil"",""city"":""Lugo""}",61.2,true,"[{""product"":""Honey"",""units"":3},{""product"":""Tea"",""units"":1}]"',
        '1001,"{""name"":""Ana Prado"",""city"":""Lugo""}",24.5,true,"[{""product"":""Tea"",""units"":2}]"',
      ].join("\r\n")}\r\n`);
      // By the keyboard: a cell, its value, and its column.
      const grid = await page.inFront(".table-view");
      await driver.pressKey(grid, "ArrowDown");
      await page.waitFor("the cell in sight of who listens", `document.getElementById(document.querySelector(${JSON.stringify(grid)}).getAttribute('aria-activedescendant'))?.textContent === '61.2'`);
      await driver.pressKey(grid, "C", { ctrl: true });
      await copied("61.2");
      await driver.pressKey(grid, "ArrowUp");
      await driver.pressKey(grid, "Enter");
      await shown([names, ana, marta]);
      await page.clickButton(path.clear, { label: true });

      await page.sendTo(`${server.address}/orders.csv`);
      await shown(["order|city|total|Column 4", "1001|Lugo|24.5|", "1002|Cádiz; the port|8|", "1003|Lugo|61.2|late"]);

      await page.sendTo(`${server.address}/many`);
      await page.choose(views, "table");
      await amount(table.rows.replace("{{amount}}", MANY.toLocaleString("en")));
      expect((await driver.evaluate("document.querySelectorAll('.table-cell').length")) < 1000, "cells out of sight are in the page");
      // From a turn of the scroll to the cells laid out, which is what the frame waits for.
      const scrolled = () =>
        driver.evaluate(`(async () => {
          const view = ${inFront(".table-view")};
          const times = [];
          for (const [down, right] of [[0.1, 0], [0.5, 0], [0.5, 0.5], [0.5001, 0.5], [0.9, 1], [1, 1], [0, 0]]) {
            await new Promise((next) => requestAnimationFrame(() => setTimeout(next, 50)));
            const start = performance.now();
            view.scrollTop = down * view.scrollHeight;
            view.scrollLeft = right * view.scrollWidth;
            view.dispatchEvent(new Event('scroll'));
            view.getBoundingClientRect();
            times.push(performance.now() - start);
          }
          return times;
        })()`);
      const { middle, times } = await quickest(scrolled, { limit: 16, rounds: 5 });
      const said = times.map((round) => round.map((time) => time.toFixed(1)).join(", ")).join(" | ");
      log(`a table of ${MANY} objects scrolled in ${middle.toFixed(1)} ms: ${said}`);
      expect(middle < 16, `scrolling took ${middle.toFixed(1)} ms at its quickest: ${said}`);
      const long = await page.inFront(".table-view");
      await driver.pressKey(long, "End", { ctrl: true });
      const last = (text) => page.waitFor(`the last row, ${text}`, `(() => { const row = [...document.querySelectorAll('.tab-panel:not([hidden]) .table-row')].find((one) => one.ariaRowIndex === '${MANY + 1}'); return row?.getBoundingClientRect().bottom <= document.querySelector(${JSON.stringify(long)}).getBoundingClientRect().bottom + 1 && row.querySelector('.table-number').textContent === '${text}'; })()`);
      await last(String(MANY));
      await driver.pressKey(long, "Home", { ctrl: true });
      await sort("id");
      await sort("id");
      await page.waitFor("the last one first", `${cells}[1]?.startsWith('${MANY - 1}|user ${MANY - 1}|')`);
      await page.replace(".body-search-field", "user 777");
      await amount(table.seen.replace("{{amount}}", "111").replace("{{rows}}", MANY.toLocaleString("en")));
      await page.choose(views, "best");
    },
  ],
  [
    "a page, an SVG, a PDF and bytes are seen, and what a server sends does nothing",
    async () => {
      const { views, pdf } = texts.en.answer;
      const inAnswer = (selector) => `document.querySelector('.tab-panel:not([hidden]) .answer ${selector}')`;
      const far = await forbidden();
      /** Seen in both themes, always on paper. */
      const seen = async (what, element, name) => {
        for (const theme of ["dark", "light"]) {
          await driver.evaluate(`void (document.documentElement.dataset.theme = '${theme}')`);
          await page.settled();
          expect((await driver.evaluate(`getComputedStyle(${element}).backgroundColor`)) === "rgb(255, 255, 255)", `${what} is not on paper in the ${theme} theme`);
          await page.accessible(`${what}, in the ${theme} theme`);
          await page.shot(`${name}-${theme}`);
        }
      };
      const nothing = await untouched(far);

      await page.sendTo(`${server.address}/hostile-page?far=${encodeURIComponent(far.address)}`);
      await page.waitFor("the page's text first", `${inAnswer(".body-text")}?.textContent.startsWith('<!doctype html>')`);
      expect((await driver.otherWindows()).length === 0, "the page was drawn before anyone asked");
      await page.accessible("a page as its text");
      await page.shot("50-page-light");
      await nothing("the page's text");
      expect(far.connections() === 0, "the page's text connected to another server");

      const connections = far.connections();
      await page.sendTo(`${server.address}/hostile-svg?far=${encodeURIComponent(far.address)}`);
      await page.choose(views, "drawn");
      await page.waitFor("the SVG drawn", `${inAnswer("img")}?.src.startsWith('data:image/png;') && ${inAnswer("img")}.getBoundingClientRect().width === 240`);
      await nothing("the SVG");
      expect(far.connections() === connections, "the SVG connected to another server");
      await seen("an SVG", inAnswer("img"), "51-svg");

      await page.sendTo(`${server.address}/pdf`);
      const said = (at) => pdf.page.replace("{{page}}", at).replace("{{pages}}", "2");
      const shows = (at) => page.waitFor(`the page ${at} of the PDF`, `(() => { const image = ${inAnswer(".body-pdf > img")}; return image?.alt === ${JSON.stringify(said(at))} && image.naturalWidth === 2 * image.naturalHeight && image.src; })()`);
      const first = await shows(1);
      await seen("a PDF", inAnswer(".body-pdf > img"), "52-pdf");
      await page.clickButton(pdf.next, { label: true });
      await page.waitFor("another picture", `${inAnswer(".body-pdf > img")}.src !== ${JSON.stringify(first)}`);
      await shows(2);

      await page.choose(views, "bytes");
      await page.waitFor("its bytes", `${inAnswer(".body-row")}?.textContent === '0000000025 50 44 46 2d 31 2e 37  0a 31 20 30 20 6f 62 6a  %PDF-1.7.1 0 obj'`);
      await page.accessible("an answer's bytes");
      await page.shot("53-bytes-light");
      await page.choose(views, "best");
      far.close();
    },
  ],
  [
    "a sound and a video are played when the person says so, and only what came with the answer",
    async () => {
      const { views, notPlayed } = texts.en.answer;
      const inAnswer = (selector) => `document.querySelector('.tab-panel:not([hidden]) .answer ${selector}')`;
      /** Its length is known, or this system has nothing to play it with, which is said. */
      const ready = async (what, element) => {
        const found = await page.waitFor(what, `(${inAnswer(element)}?.readyState >= 1 && 'ready') || (${inAnswer(".answer-problem")}?.textContent === ${JSON.stringify(notPlayed)} && 'not played')`);
        if (found === "ready") return true;
        expect(process.platform !== "win32", `${what} is not played`);
        log(`NOT TESTED here: this system cannot play ${what}`);
        return false;
      };
      const seen = async (what, name) => {
        for (const theme of ["dark", "light"]) {
          await driver.evaluate(`void (document.documentElement.dataset.theme = '${theme}')`);
          await page.accessible(`${what}, in the ${theme} theme`);
          await page.shot(`${name}-${theme}`);
        }
      };
      await page.sendTo(`${server.address}/sound`);
      if (await ready("the sound", "audio")) {
        expect(await driver.evaluate(`${inAnswer("audio")}.paused && Math.abs(${inAnswer("audio")}.duration - 0.5) < 0.1`), "the sound started by itself, or is another");
        await seen("a sound", "54-sound");
      }
      // Whatever plays, it is only what came: the page's policy lets nothing else.
      const far = await forbidden();
      const played = await driver.evaluate(`new Promise((done) => { const player = new Audio(${JSON.stringify(`${far.address}/a.wav`)}); player.onerror = () => done('refused'); player.onloadedmetadata = () => done('played'); player.load(); })`);
      expect(played === "refused" && far.asked().length === 0, "the page can play what is somewhere else");
      await page.sendTo(`${server.address}/playlist?far=${encodeURIComponent(far.address)}`);
      await page.waitFor("a list of what to play as text", `${inAnswer(".body-text")}?.textContent === '#EXTM3U'`);
      expect(!(await driver.evaluate(`!!document.querySelector('audio, video')`)) && far.connections() === 0, "a list of what to play is played");
      // One that starts as a sound or a video is given to the player, which looks inside it. The
      // name of each is in the address, so the one before is not taken for it.
      for (const what of Object.keys(ELSEWHERE)) {
        await page.sendTo(`${server.address}/elsewhere?what=${encodeURIComponent(what)}&far=${encodeURIComponent(far.address)}`);
        const { length } = ELSEWHERE[what](far.address);
        await page.waitFor(`${what}, given to the player`, `(() => { const player = ${inAnswer("audio, .tab-panel:not([hidden]) .answer video")}; const type = ${what.includes("MP3") ? "'audio/mpeg'" : "'video/mp4'"}; return player?.src.startsWith('data:' + type) && atob(player.src.split(',')[1]).length === ${length}; })()`);
        const ended = await driver.evaluate(`new Promise((done) => {
          const player = ${inAnswer("audio, .tab-panel:not([hidden]) .answer video")};
          const said = () => player.error ? 'refused' : player.readyState >= 1 ? 'read' : null;
          player.play().catch(() => {});
          const start = performance.now();
          const look = () => performance.now() - start > 1500 ? done(said() ?? 'nothing') : setTimeout(look, 50);
          look();
        })`);
        log(`${what}: ${ended}`);
        expect(far.connections() === 0, `${what} connected to another server`);
      }
      far.close();

      await page.sendTo(`${server.address}/video`);
      if (await ready("the video", "video")) {
        expect(await driver.evaluate(`${inAnswer("video")}.paused && ${inAnswer("video")}.videoWidth === 320`), "the video started by itself, or is another");
        await seen("a video", "55-video");
      }
      await page.choose(views, "bytes");
      await page.choose(views, "best");
    },
  ],
  [
    "an answer is shown as what it is, and a page is only its text until it is drawn",
    async () => {
      const inAnswer = (selector) => `document.querySelector('.tab-panel:not([hidden]) .answer ${selector}')`;
      await page.sendTo(`${server.address}/picture`);
      await page.waitFor("the picture drawn", `${inAnswer("img")}?.naturalWidth === ${PICTURE.width} && ${inAnswer("img")}.getBoundingClientRect().height > 0`);
      await page.accessible("an answer that is a picture");
      await page.shot("16-picture-light");
      await page.choose(texts.en.answer.views, "raw");
      expect((await page.shownBody()).includes("PNG"), "the picture as it came is not its bytes");
      await page.sendTo(`${server.address}/page`);
      await page.waitFor("the page's text", `${inAnswer(".body-text")}?.textContent.includes("<script>document.title = 'run'</script>")`);
      expect(await driver.evaluate(`document.title !== 'run' && !document.querySelector('.run, iframe')`), "the answer's page is in the app's");
      // How a body is shown stays from one answer to the next.
      await page.sendTo(`${server.address}/echo`);
      await page.waitFor("a body as it came", `${inAnswer(".body-text")}?.textContent.startsWith('{"method":"GET"')`);
      await page.choose(texts.en.answer.views, "best");
      await page.waitFor("the same one laid out", `${inAnswer(".body-text")}?.textContent === '{'`);
      await page.sendTo(`${server.address}/broken`);
      await page.waitFor("why it is not laid out", `${inAnswer(".answer-note")}?.textContent === ${JSON.stringify(texts.en.answer.asItCame.replace("{{reason}}", texts.en.answer.notFormatted.malformed))}`);
      expect((await page.shownBody()) === '{"a": ', "what is not well written is not shown as it came");
      await page.accessible("an answer that is not well written");
    },
  ],
  [
    "a stream is seen as it comes, and one that is stopped keeps what had come",
    async () => {
      const inAnswer = (selector) => `document.querySelector('.tab-panel:not([hidden]) .answer ${selector}')`;
      const rows = `[...document.querySelectorAll('.tab-panel:not([hidden]) .body-text')].map((row) => row.textContent)`;
      await page.sendTo(`${server.address}/events`);
      await page.waitFor("the first events, and not all", `((rows) => rows.length > 0 && rows.length < ${EVENTS} && /^0:0\\d\\.\\d{3} {2}message_start/.test(rows[0]))(${rows})`);
      expect(await driver.evaluate(`${inAnswer(".answer-status")}.textContent === '200 OK' && !${inAnswer("[data-value=headers]")}`), "the answer says that it has ended");
      await page.waitFor("every event", `${rows}.length === ${EVENTS} && ${rows}.at(-1).includes(${JSON.stringify(WORDS.at(-1))})`);
      await page.accessible("a stream that comes");
      await page.shot("30-events-light");
      await page.choose(texts.en.answer.views, "joined");
      await page.waitFor("the text of its pieces", `${rows}.join("") === ${JSON.stringify(WORDS.join(""))}`);
      await page.shot("31-events-text-light");
      // The button goes with what it cancels, and its focus stays in the answer.
      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".answer .answer-end"))}).focus()`);
      await page.clickButton(texts.en.answer.cancel);
      await page.waitForFocus("the answer", "e.closest('.answer') !== null && e.getClientRects().length > 0");
      await page.waitFor("what had come, and that it was stopped", `${inAnswer(".answer-note")}?.textContent === ${JSON.stringify(texts.en.answer.stopped)} && ${rows}.join("") === ${JSON.stringify(WORDS.join(""))}`);
      await page.choose(texts.en.answer.views, "raw");
      await page.waitFor("the stream as it came", `${rows}[0] === 'event: message_start'`);
      await page.choose(texts.en.answer.views, "events");
      await page.searchFor("the limestone");
      await page.waitFor("the match in the last event", `${inAnswer(".body-mark")}?.closest('.body-row').querySelector('.body-line').textContent === '${EVENTS}'`);
      await page.accessible("a stream that was stopped");
      await page.choose(texts.en.answer.views, "bytes");
      await page.waitFor("the bytes that had come", `${inAnswer(".body-row")}?.textContent === '0000000065 76 65 6e 74 3a 20 6d  65 73 73 61 67 65 5f 73  event: message_s'`);
      await page.choose(texts.en.answer.views, "events");
      expect(server.asked("/events") === 1, "a stream was asked for again");
      // The next steps want a tab with nothing written.
      await page.clickButton("Close New request 2", { label: true });
      await page.waitForDialog(texts.en.discard.confirmTab);
      await page.clickButton(texts.en.discard.confirmTab);
      await page.waitForNoDialog();
      await page.clickButton("New request", { label: true });
      await page.waitForTabs(["New request 1", "New request 2*"]);
    },
  ],
  [
    "the focus leaves the editor by the keyboard and comes back",
    async () => {
      await page.choose(texts.en.request.sections, "body");
      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".cm-content"))}).focus()`);
      await page.waitFor("the focus in the editor", `document.activeElement?.matches('.cm-content')`);
      await page.press("F6", { ctrl: true });
      await page.waitFor("the focus in the title bar", `document.activeElement?.closest('.title-bar')`);
      await page.press("F6", { ctrl: true, shift: true });
      await page.waitFor("the focus back in the editor", `document.activeElement?.matches('.cm-content')`);
    },
  ],
  [
    "who uses the keyboard keeps their place, whatever an action takes away",
    async () => {
      const { request, answer, sidePanel, discard } = texts.en;
      const pressIn = async (what, finder, key) => driver.pressKey(await page.mark(what, finder), key);
      const front = (selector) => `document.querySelector('.tab-panel:not([hidden]) ${selector}')`;
      const called = (name) => `[...document.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === ${JSON.stringify(name)} && b.getClientRects().length > 0)`;
      const inAddress = "e.matches('.request-address')";
      // A new request has it in its address, also from the tree, whose arrows keep it.
      await driver.evaluate("document.querySelector('.request-tree').focus()");
      await page.press("T", { ctrl: true });
      await page.waitForTabs(["New request 1", "New request 2", "New request 3*"]);
      await page.waitForFocus("the new request's address", inAddress);
      // Send stays with it while the send is under way, and after.
      await page.replace(".request-address", `${server.address}/orders`);
      await pressIn("Send", front("[type=submit]"), "Enter");
      await page.waitForFocus("Send", "e.matches('[type=submit]')");
      await page.waitForAnswer("200 OK");
      await page.waitForFocus("Send after the answer", "e.matches('[type=submit]')");
      // A table is drawn by something else than text: the choice between them is another one.
      for (const [key, view] of [["ArrowRight", "table"], ["ArrowRight", "raw"], ["ArrowLeft", "table"], ["ArrowLeft", "best"]]) {
        await pressIn("the view of the body", front(`[aria-label="${answer.views}"] [aria-checked=true]`), key);
        await page.waitForFocus(`the view ${view}`, `e.dataset.value === '${view}' && e.ariaChecked === 'true'`);
      }
      await driver.pressKey(await page.replace(".body-path-field", "$.orders"), "Enter");
      await pressIn("what takes the path away", called(answer.path.clear), "Enter");
      await page.waitForFocus("the path's field", "e.matches('.body-path-field')");
      await page.choose(request.sections, "parameters");
      expect((await page.walk("a request with its answer")) > 20, "Tab does not go through the whole window");
      // What went leaves it near, or in the region where one goes on.
      await page.sendTo(`${server.address}/events`);
      await pressIn("Cancel", front(".answer-end"), "Enter");
      await page.waitForFocus("the request, once Cancel is gone", "e.closest('.tab-panel:not([hidden])') !== null");
      await pressIn("what hides the side panel", called(sidePanel.hide), "Enter");
      await page.waitForFocus("the activity bar", "e.closest('.activity-bar') !== null");
      await page.press("B", { ctrl: true });
      await page.waitFor("the side panel back", "document.querySelector('.request-tree')");
      await page.press("W", { ctrl: true });
      await page.waitForDialog(discard.confirmTab);
      await page.clickButton(discard.confirmTab);
      await page.waitForNoDialog();
      await page.waitForFocus("the address of the tab that is left", inAddress);
      await page.clickButton("New request 2");
      await page.waitForTabs(["New request 1", "New request 2*"]);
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
    "a team's folder is opened and reviewed, and nothing of it is sent before that nor after it changes",
    async () => {
      const { folders, palette, dialog } = texts.en;
      const says = (path, of) => `schema_version = 1\nname = "Team orders"\nmethod = "GET"\nurl = "{{base}}${path}"\nquery = [{ name = "of", value = "${of}" }]\n`;
      for (const one of ["apis/shop", "environments"]) mkdirSync(ofTeam(one), { recursive: true });
      const request = ofTeam("apis/shop/orders.toml");
      writeFileSync(request, says("/echo", "team"));
      writeFileSync(ofTeam("environments/shared.toml"), `schema_version = 1\nname = "Shared"\n[variables]\nbase = "${server.address}"\n`);
      const asked = () => server.asked("/echo") + server.asked("/theirs");
      const before = asked();
      const front = await driver.evaluate("document.querySelector('[role=tab][id^=tab-][aria-selected=true]').id");

      await page.clickButton(palette.commands.open_folder, { label: true });
      await page.waitForDialog(folders.openTitle);
      await page.replaceIn("dialog[open] .file-field-name", personal);
      await page.press("Enter");
      await page.waitForDialog(folders.not.noTeamFolder.replace("{{folder}}", personal));
      await page.accessible("the dialog that opens a team's folder");
      await page.shot("50-open-folder-light");
      await page.clickButton(dialog.cancel);
      await page.waitForNoDialog();
      await openTeam(texts.en);
      for (const item of ["apis/shop/orders.toml", "environments/shared.toml", "{{base}}/echo", folders.kinds.new]) await page.waitForDialog(item);
      expect((await driver.evaluate("document.activeElement?.textContent")) === folders.notNow, "the focus is not on what trusts nothing");
      await page.accessible("the review of a folder");
      await page.shot("51-review-new-light");
      await page.clickButton(folders.notNow);
      await page.waitForNoDialog();

      // Its request, in its environment: refused, with the review of what it uses.
      const press = async (name) => driver.evaluate(`document.querySelector(${JSON.stringify(await page.mark(`the row ${name}`, `[...document.querySelectorAll('[role=treeitem]')].find((one) => one.querySelector('.tree-name').textContent === ${JSON.stringify(name)})`))}).click()`);
      await press("shop");
      await press("Team orders");
      await page.waitFor("the team's request in front", `document.querySelector('.tab-panel:not([hidden]) .request-address').value === '{{base}}/echo?of=team'`);
      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".environment-picker"))}).click()`);
      const shared = await page.mark("the team's environment", `[...document.querySelectorAll('[role=menuitemradio]')].find((one) => one.textContent.includes('Shared') && one.textContent.includes('orders-team'))`);
      await page.accessible("the environments, with a team's");
      await driver.evaluate(`document.querySelector(${JSON.stringify(shared)}).click()`);
      await page.waitFor("the environment chosen", `document.querySelector('.tab-panel:not([hidden]) .environment-name')?.textContent === 'Shared'`);
      await page.sendByCommand();
      await page.waitForDialog(folders.newText);
      await page.press("Escape");
      await page.waitForNoDialog();
      await page.accessible("a request that was refused until it is reviewed");
      await page.shot("52-refused-light");
      await page.clickButton(folders.review);
      await page.waitForDialog("apis/shop/orders.toml");
      await page.clickButton(folders.trust);
      await page.waitForNoDialog();
      await page.waitFor("nothing to review", `!document.querySelector('.tab-panel:not([hidden]) .request-refused')`);
      await sleep(300);
      expect(asked() === before, "it was sent before it was trusted, or by trusting it");
      await page.sendByCommand();
      await page.waitForAnswer("200 OK");

      // What the person saves is trusted as they saved it, a value that they give from the address too.
      const { variables } = texts.en;
      const address = await page.replace(".request-address", "{{base}}/echo?of={{who}}");
      await page.waitFor("the variable without a value", `document.querySelector('.tab-panel:not([hidden]) .code-variable-without')?.textContent === '{{who}}'`);
      await driver.pressKey(address, ".", { ctrl: true });
      await page.waitFor("whose it is", `document.querySelector('.variable-card')?.textContent.includes(${JSON.stringify(variables.fromTeam.replace("{{environment}}", "Shared").replace("{{team}}", "orders-team"))})`);
      await page.clickButton(variables.give);
      await page.waitFor("that the team's file changes", `document.querySelector('.variable-card')?.textContent.includes(${JSON.stringify(variables.inTeam.replace("{{team}}", "orders-team"))})`);
      await driver.typeInto(await page.mark("the value's field", "document.querySelector('.variable-card input')"), "me");
      await page.accessible("the value of a team's variable");
      await page.press("Enter");
      await page.waitFor("no card", "!document.querySelector('.variable-card')");
      expect(readFileSync(ofTeam("environments/shared.toml"), "utf8").includes('who = "me"'), "the value is not in the team's file");
      await page.press("S", { ctrl: true });
      await page.waitFor("nothing to save", `!document.querySelector('.tab-changed')`);
      expect(readFileSync(request, "utf8").includes("{{who}}"), "the team's file was not saved");
      await page.sendByCommand();
      for (const deadline = Date.now() + 10_000; asked() < before + 2; await sleep(50)) expect(Date.now() < deadline, "what the person saved was not sent");
      await page.waitForAnswer("200 OK");

      // A pull changes it, with a character that nobody sees.
      writeFileSync(request, says("/theirs", "\u202eme"));
      await page.comeBack();
      await page.waitFor("the tab with what the pull brought", `document.querySelector('.tab-panel:not([hidden]) .request-address').value.includes('/theirs')`);
      await page.sendByCommand();
      await page.waitForDialog(folders.changedText);
      for (const said of [folders.kinds.changed, "{{base}}/echo", "{{base}}/theirs", "\\u{202e}me"]) await page.waitForDialog(said);
      await page.accessible("the review of a change");
      await page.shot("53-review-changed-light");
      await page.clickButton(folders.notNow);
      await page.waitForNoDialog();
      expect(server.asked("/theirs") === 0 && asked() === before + 2, "what the pull changed was sent");

      // A copy of its environment goes beside it, in the repository, and both are compared.
      const { environment } = texts.en;
      await byPalette(texts.en, "duplicate_environment");
      await page.waitForDialog(environment.duplicateTitle.replace("{{name}}", "Shared"));
      expect(await driver.evaluate("document.querySelector('dialog[open] input[type=checkbox]') === null"), "it is asked about secrets that it does not have");
      await page.fill(dialog.name, "Shared two");
      await page.press("Enter");
      await page.waitForDialog(environment.editTitle.replace("{{name}}", "Shared two"));
      await page.press("Escape");
      await page.waitForNoDialog();
      const [ours, copied] = ["shared", "shared-two"].map((name) => readFileSync(ofTeam(`environments/${name}.toml`), "utf8"));
      expect(copied === ours.replace('"Shared"', '"Shared two"'), `the copy is\n${copied}`);
      await byPalette(texts.en, "compare_environments");
      await page.waitFor("both of the team, and only them", `(() => { const heads = [...document.querySelectorAll('dialog[open] thead th')].slice(1); return heads.length === 2 && heads.every((one) => one.textContent.includes('orders-team')); })()`);
      await page.accessible("the environments of a team beside each other");
      await page.press("Escape");
      await page.waitForNoDialog();

      await inMenuOf("orders-team", folders.stopTrusting);
      await page.waitForDialog(folders.stopText);
      await page.clickButton(folders.stopTrusting);
      await page.waitForNoDialog();
      await inMenuOf("orders-team", folders.close);
      await page.waitForDialog(folders.closeText);
      await page.clickButton(folders.close);
      await page.waitForNoDialog();
      await page.waitFor("the folder closed", `![...document.querySelectorAll('.tree-name, [role=tab]')].some((one) => /orders-team|Team orders/.test(one.textContent))`);
      await driver.evaluate(`document.getElementById(${JSON.stringify(front)}).click()`);
      await page.waitFor("no environment", `document.querySelector('.tab-panel:not([hidden]) .environment-name')?.textContent === ${JSON.stringify(texts.en.environment.none)}`);
      expect(existsSync(request), "closing the folder deleted a file");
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
      await page.accessible("the editor's settings in the dark theme");
      await page.shot("59-settings-editor-dark");
      await page.waitFor("the editor's letters at 16px", `getComputedStyle(document.querySelector('.tab-panel:not([hidden]) .cm-editor')).fontSize === '16px'`);
      await page.clickButton("Shortcuts");
      await page.accessible("the shortcuts in the dark theme");
      await page.shot("05-shortcuts-dark");
      // Each of its buttons goes, or is turned off, with what it does: the row keeps the focus.
      const { shortcuts, palette } = texts.en;
      const ofRow = (text) => text.replace("{{command}}", palette.commands.duplicate_tab);
      const press = async (text, key = "Enter") => driver.pressKey(await page.mark(ofRow(text), `document.querySelector('dialog[open] [aria-label=${JSON.stringify(ofRow(text))}]')`), key);
      const inChange = `e.ariaLabel === ${JSON.stringify(ofRow(shortcuts.changeOf))}`;
      await press(shortcuts.changeOf);
      await page.waitForFocus("what takes the keys", "e.matches('.shortcut-capture')");
      await page.press("Escape");
      await page.waitForFocus("Change, once it is not asked for", inChange);
      await press(shortcuts.changeOf);
      await page.waitForFocus("what takes the keys", "e.matches('.shortcut-capture')");
      await page.press("F2");
      await page.waitForFocus("Change, with other keys", inChange);
      await saved('duplicate_tab = "F2"');
      await press(shortcuts.removeOf);
      await page.waitForFocus("Change, with no keys", inChange);
      await press(shortcuts.resetOf);
      await page.waitForFocus("Change, with its own keys", inChange);
      await page.clickButton(texts.en.settings.category.proxy);
      await page.clickButton(texts.en.settings.proxyModeOwn);
      await page.waitForDialog(texts.en.settings.proxySkipHelp);
      await page.accessible("the person's own proxy in the dark theme");
      await page.shot("67-settings-own-proxy-dark");
      await page.clickButton(texts.en.settings.proxyModeSystem);
      await saved('mode = "system"');
    },
  ],
  [
    "with reduced motion nothing on screen has a transition",
    async () => {
      if (!driver.motion) {
        log("NOT TESTED here: this driver cannot ask the page for less motion");
        return;
      }
      // Settings is open over a request, so every kind of control that has one is in the page.
      const moving = () =>
        driver.evaluate(`[...new Set([...document.querySelectorAll('*')].flatMap((e) => ['', '::before', '::after']
          .filter((part) => getComputedStyle(e, part || null).transitionDuration.split(',').some((time) => parseFloat(time) > 0))
          .map((part) => (e.classList[0] ?? e.localName) + part)))].sort()`);
      await driver.motion("no-preference");
      const before = await moving();
      for (const kind of ["activity-button", "button", "icon-button", "segment", "tab"]) expect(before.includes(kind), `no .${kind} with a transition to turn off: ${before.join(", ")}`);
      await driver.motion("reduce");
      const left = await moving();
      expect(left.length === 0, `these still have a transition: ${left.join(", ")}`);
      await driver.motion(null);
      log(`turned off in ${before.join(", ")}`);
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
      await saved("word_wrap = true", "font_size = 18", 'future_command = "Ctrl+J"');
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
      await saved('new_request = "F5"', 'future_command = "Ctrl+J"');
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
    "Settings says that this build does not update itself, and keeps whether it looks for updates",
    async () => {
      await page.clickButton("Settings", { label: true });
      await page.waitForDialog("Appearance");
      await page.clickButton("Updates");
      const [, does] = texts.en.updates.notConfigured.split("{{current}}. ");
      await page.waitForDialog(does);
      await page.accessible("the updates in the dark theme");
      await page.shot("79-updates-dark");
      await page.clickButton(texts.en.updates.checkNow);
      await page.waitForDialog(does);
      const check = await page.field(texts.en.updates.checkOnStart);
      const press = () => driver.evaluate(`document.querySelector(${JSON.stringify(check)}).click()`);
      await press();
      await saved("check_on_start = false");
      // The box shows what the app answered, a little after the file has it.
      await page.waitFor("the box off", `document.querySelector(${JSON.stringify(check)}).checked === false`);
      await press();
      await saved("check_on_start = true");
      await page.press("Escape");
      await page.waitForNoDialog();
      expect(!(await driver.evaluate("document.querySelector('.update-notice') !== null")), "an update was offered to a build that cannot install it");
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
      await page.press("Escape");
      await page.waitForNoDialog();
      // With something that is not kept, the window asks before it closes.
      await page.press("T", { ctrl: true });
      await pasteInAddress("curl https://a.test/secret -H 'Authorization: Bearer hunter2'");
      await page.waitFor("the command as a request", `document.querySelector('.tab-panel:not([hidden]) .request-address').value.endsWith('/secret')`);
      await page.clickButton("Settings", { label: true });
      await page.waitForDialog("Appearance");
      await driver.evaluate("document.querySelector('.window-control-close').click()");
      await page.waitForDialog(texts.en.forget.title);
      await page.press("Escape");
      await page.waitForNoDialog();
      await loseTab();
      await driver.evaluate("document.querySelector('[role=tab][id^=tab-]').click()");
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
    "a saved request and what is asked about it, in the dark theme",
    async () => {
      const { overwrite, request, dialog, save } = texts.es;
      const tree = await page.mark("the tree", "document.querySelector('.request-tree')");
      await driver.pressKey(tree, "End");
      await driver.pressKey(tree, "Enter");
      await page.waitForTabs(["Petición nueva 1", "Petición nueva 2", "First one*"]);
      await page.replace(".request-address", "/mine");
      const file = join(apis, "shop/orders/first-one.toml");
      writeFileSync(file, written("shop/orders/first-one.toml").replace("/echo", "/theirs"));
      await page.press("S", { ctrl: true });
      await page.waitForDialog(overwrite.title);
      await page.accessible("the question before writing over a file, in the dark theme");
      await page.clickButton(dialog.cancel);
      await page.waitForNoDialog();
      await page.accessible("a request whose file has changed, in the dark theme");
      await page.shot("24-file-changed-dark-spanish");
      await page.clickButton(request.file.reload);
      await page.waitFor("no tab with changes", `!document.querySelector('.tab-changed')`);
      const { examples } = texts.es;
      await page.sendByCommand();
      await page.waitForAnswer("200 OK");
      await page.clickButton(examples.save.title, { label: true });
      await page.waitForDialog(examples.save.help);
      await page.waitFor("what would be written", "document.querySelector('dialog[open] .example-body .body-text')");
      await page.accessible("what would be an example, in the dark theme");
      await page.shot("87-example-dark-spanish");
      await page.clickButton(dialog.cancel);
      await page.waitForNoDialog();
      await page.clickButton("Cerrar First one", { label: true });
      await page.waitForTabs(["Petición nueva 1", "Petición nueva 2*"]);
      await page.press("S", { ctrl: true });
      await page.waitForDialog(save.title);
      await page.accessible("the dialog that saves a request, in the dark theme");
      await page.shot("25-save-dark-spanish");
      await page.clickButton(dialog.cancel);
      await page.waitForNoDialog();
      const { environment, postman, views } = texts.es;
      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), texts.es.palette.commands.import_postman);
      await page.press("Enter");
      await page.waitForDialog(postman.title);
      await readOthers(postman, "58-import-others-dark-spanish");
      await fillFiles(postmanFiles());
      await page.clickButton(postman.read);
      await page.waitForDialog(postman.leftOut);
      await driver.evaluate("document.querySelector('dialog[open] details').open = true");
      await page.accessible("what an import has, in the dark theme");
      await page.shot("55-import-dark-spanish");
      await page.clickButton(postman.back);
      await page.waitForDialog(postman.files);
      await fillFiles([openapiFile()]);
      await page.clickButton(postman.read);
      await page.waitForDialog(postman.otherFiles);
      await page.accessible("what an OpenAPI has, in the dark theme");
      await page.shot("84-import-openapi-dark-spanish");
      await page.press("Escape");
      await page.waitForNoDialog();
      const { finder } = texts.es;
      await page.press("D", { ctrl: true, shift: true });
      await page.waitForDialog(finder.title.names);
      await page.waitFor("what can be gone to", "document.querySelector('dialog[open] [role=option]')");
      await page.accessible("what can be gone to, in the dark theme");
      await page.shot("48-go-to-dark-spanish");
      await page.press("F", { ctrl: true, shift: true });
      await page.waitForDialog(finder.title.inside);
      await page.replaceIn("dialog[open] .palette-search", "x-");
      await page.waitFor("what is found inside", "document.querySelector('dialog[open] [role=option]')");
      await page.accessible("what is found inside the requests, in the dark theme");
      await page.shot("49-inside-dark-spanish");
      await page.press("Escape");
      await page.waitForNoDialog();
      // The badge of each type, in the menu's button and beside its name.
      await page.press("H", { ctrl: true, shift: true });
      await page.waitFor("what was sent", "document.querySelector('.history-row')");
      await page.accessible("the history, in the dark theme");
      await page.shot("43-history-dark-spanish");
      await page.clickButton(views.requests, { label: true });
      await page.waitFor("the tree back", "document.querySelector('.request-tree')");
      const environmentFile = join(personal, "environments/live.toml");
      mkdirSync(join(personal, "environments"), { recursive: true });
      for (const [type, name] of Object.entries(environment.types)) {
        writeFileSync(environmentFile, `schema_version = 1\nname = "Live"\nenv = "${type}"\n[variables]\ntoken = { secret = "prompt" }\n`);
        await page.comeBack();
        await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".environment-picker"))}).click()`);
        const item = await page.mark("the environment", `[...document.querySelectorAll('[role=menuitemradio]')].find((one) => one.textContent.includes(${JSON.stringify(`Live${name}`)}))`);
        await driver.evaluate(`document.querySelector(${JSON.stringify(item)}).click()`);
        await page.waitFor("its badge", `document.querySelector('.tab-panel:not([hidden]) .environment-type')?.textContent === ${JSON.stringify(name)}`);
        await page.accessible(`the badge "${name}", in the dark theme`);
      }
      // However many there are, the last item can be reached.
      const many = Array.from({ length: 30 }, (_, n) => join(personal, `environments/many-${n}.toml`));
      for (const one of many) writeFileSync(one, 'schema_version = 1\nenv = "prod"\n');
      await page.comeBack();
      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".environment-picker"))}).click()`);
      await page.waitFor("the long menu", `document.querySelectorAll('[role=menuitemradio]').length > 30`);
      await driver.evaluate(`[...document.querySelectorAll('[role=menu] > button')].at(-1).scrollIntoView()`);
      const reached = await driver.evaluate(`(() => { const last = [...document.querySelectorAll('[role=menu] > button')].at(-1);
        const { left, top, bottom } = last.getBoundingClientRect();
        return bottom <= window.innerHeight && document.elementFromPoint(left + 5, (top + bottom) / 2) === last; })()`);
      expect(reached, "the last item of a long menu is out of the window");
      await page.shot("37-many-dark-spanish");
      await page.press("Escape");
      for (const one of many) rmSync(one);
      await page.comeBack();
      await page.press("P", { ctrl: true, shift: true });
      await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), texts.es.palette.commands.edit_environment);
      await page.press("Enter");
      await page.waitForDialog(environment.editTitle.replace("{{name}}", "Live"));
      await page.accessible("the dialog of an environment, in the dark theme");
      await page.shot("36-environment-dark-spanish");
      await page.press("Escape");
      await page.waitForNoDialog();
      // One that lacks what the other has, in both dialogs.
      const other = join(personal, "environments/local.toml");
      writeFileSync(other, 'schema_version = 1\nname = "Local"\n[variables]\nbase = "http://127.0.0.1:8080"\npassword = "hunter2"\n');
      await page.comeBack();
      // The dialog starts with the environments that are known when it opens. Until the app has read
      // the files again they can still be the many of before, which can be compared too.
      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".environment-picker"))}).click()`);
      await page.waitFor("only the two environments in the menu", `(() => { const all = [...document.querySelectorAll('[role=menuitemradio]')].slice(1).map((one) => one.textContent); return all.length === 2 && ["Live", "Local"].every((name) => all.some((one) => one.startsWith(name))); })()`);
      await page.press("Escape");
      await page.waitFor("the menu closed", "!document.querySelector('[role=menu]')");
      await byPalette(texts.es, "compare_environments");
      await page.waitForDialog(environment.compareTitle);
      await page.waitFor("the columns", "document.querySelectorAll('dialog[open] thead th').length === 3");
      await page.accessible("the environments beside each other, in the dark theme");
      await page.shot("95-compare-dark-spanish");
      await page.press("Escape");
      await page.waitForNoDialog();
      rmSync(other);
      await page.comeBack();
      await byPalette(texts.es, "duplicate_environment");
      await page.waitForDialog(environment.duplicateTitle.replace("{{name}}", "Live"));
      await page.accessible("the question before an environment is copied, in the dark theme");
      await page.shot("91-duplicate-dark-spanish");
      await page.press("Escape");
      await page.waitForNoDialog();
      rmSync(environmentFile);
      await page.comeBack();
      await page.waitFor("an environment that is gone", `document.querySelector('.tab-panel:not([hidden]) .environment-name')?.textContent === ${JSON.stringify(environment.gone.replace("{{name}}", "live"))}`);
      await driver.evaluate(`document.querySelector(${JSON.stringify(await page.inFront(".environment-picker"))}).click()`);
      await page.clickButton(environment.none);
    },
  ],
  [
    "closing a tab asks before it loses what is written",
    async () => {
      await page.clickButton("Cerrar Petición nueva 2", { label: true });
      await page.waitForTabs(["Petición nueva 1*"]);
      await page.clickButton("Cerrar Petición nueva 1", { label: true });
      await page.waitForDialog(texts.es.discard.again.replace("{{name}}", "Petición nueva 1"));
      await page.accessible("the question before closing");
      await page.shot("57-close-dark-spanish");
      await page.clickButton("Mantener abierto");
      await page.waitForNoDialog();
      await page.waitForTabs(["Petición nueva 1*"]);
      await page.press("P", { ctrl: true, alt: true });
      await page.waitFor("its pin", "document.querySelector('.tab-pin')");
      await page.accessible("a tab that is pinned, in dark");
      await page.shot("56-tabs-dark-spanish");
      await page.press("P", { ctrl: true, alt: true });
      await page.waitFor("no pin", "!document.querySelector('.tab-pin')");
      await driver.resize?.({ width: 1280, height: 800 });
      await page.press("L", { ctrl: true, alt: true });
      await page.waitFor("the answer beside", "document.querySelector('.tab-panel:not([hidden]) .answer-split').dataset.place === 'beside'");
      await page.accessible("an answer beside its request, in dark");
      await page.shot("60-beside-dark-spanish");
      await page.press("L", { ctrl: true, alt: true });
      await page.waitFor("the answer below", "document.querySelector('.tab-panel:not([hidden]) .answer-split').dataset.place === 'below'");
      await driver.resize?.(null);
    },
  ],
  [
    "closing the window keeps the tabs, and asks only about what may be secret",
    async () => {
      const { forget, discard } = texts.es;
      const tree = await page.mark("the tree", "document.querySelector('.request-tree')");
      await driver.pressKey(tree, "End");
      await driver.pressKey(tree, "Enter");
      await page.waitForTabs(["Petición nueva 1", "First one*"]);
      before.body = await driver.evaluate(`[...document.querySelectorAll('.tab-panel[hidden] .cm-line')].map((line) => line.textContent).join('\\n')`);
      await page.replace(".request-address", "/mine");
      // The key it was given.
      await page.press("F5");
      await page.waitForTabs(["Petición nueva 1", "First one", "Petición nueva 2*"]);
      await pasteInAddress(`curl ${server.address}/kept -H 'Authorization: Bearer hunter2' -H 'X-A: 1' -d 'a=1'`);
      await page.waitFor("the command as a request", `document.querySelector('.tab-panel:not([hidden]) .request-address').value.endsWith('/kept')`);
      await page.clickButton("Cerrar", { label: true });
      await page.waitForDialog(forget.title);
      await page.waitFor("what is lost", `document.querySelector('dialog[open] .dialog-text').textContent.endsWith(${JSON.stringify(` ${forget.of.replace("{{name}}", "Petición nueva 2").replace("{{names}}", "Authorization")}.`)})`);
      await page.accessible("the question before closing the window");
      await page.shot("30-forget-dark-spanish");
      await page.clickButton(discard.cancel);
      await page.waitForNoDialog();
      await page.waitForTabs(["Petición nueva 1", "First one", "Petición nueva 2*"]);
      await page.clickButton("Cerrar", { label: true });
      await page.waitForDialog(forget.title);
      // The answer closes the window under the call that gave it, which may then never return.
      await Promise.race([page.clickButton(forget.confirm).catch(() => {}), sleep(5_000)]);
      await ends(15_000);
      await driver.quit();
      const kept = readFileSync(openTabs, "utf8");
      expect(kept.includes("/kept") && kept.includes("X-A") && !kept.includes("hunter"), `the tabs that were kept are\n${kept}`);
    },
  ],
  [
    "the settings and the tabs come back when the app starts again",
    async () => {
      const { request, overwrite, dialog } = texts.es;
      // Somebody else changes a file meanwhile.
      const file = join(apis, "shop/orders/first-one.toml");
      writeFileSync(file, written("shop/orders/first-one.toml").replace("/theirs", "/meanwhile"));
      ({ driver, page } = await start());
      const address = (expected) => page.waitFor(`the address ${expected}`, `document.querySelector('.tab-panel:not([hidden]) .request-address').value.endsWith(${JSON.stringify(expected)})`);
      const activate = (name) => driver.evaluate(`[...document.querySelectorAll('[role=tab][id^=tab-]')].find((tab) => tab.textContent.trim() === ${JSON.stringify(name)}).click()`);
      await page.waitForTabs(["Petición nueva 1", "First one", "Petición nueva 2*"]);
      await page.waitFor("the dark theme", `document.documentElement.dataset.theme === 'dark'`);
      expect((await driver.evaluate(attribute("[data-item=requests]", "aria-label"))) === "Peticiones", "the activity bar is not in Spanish");
      await address("/kept");
      await page.waitFor("what was not kept", `document.querySelector('.tab-panel:not([hidden]) .request-notice')?.textContent.startsWith(${JSON.stringify(request.missing.replace("{{names}}", "Authorization"))})`);
      await page.choose(request.sections, "headers");
      await page.accessible("a tab that came back without its credential");
      await page.shot("31-restored-dark-spanish");
      await page.clickButton(dialog.close);
      await page.waitFor("no notice", `!document.querySelector('.tab-panel:not([hidden]) .request-notice')`);
      await activate("First one");
      await address("/mine");
      await page.waitFor("that its file changed", `document.querySelector('.tab-panel:not([hidden]) .request-notice')?.textContent.startsWith(${JSON.stringify(request.file.another)})`);
      await page.press("S", { ctrl: true });
      await page.waitForDialog(overwrite.title);
      await page.clickButton(dialog.cancel);
      await page.waitForNoDialog();
      expect(written("shop/orders/first-one.toml").includes("/meanwhile"), "a tab that came back wrote over a file that had changed");
      await activate("Petición nueva 1");
      await page.choose(request.sections, "body");
      await page.waitForEditor(before.body);

      // The app is ended from outside, with no time for anything.
      await page.replace(".request-address", "https://a.test/unfinished");
      for (const deadline = Date.now() + 3_000; !readFileSync(openTabs, "utf8").includes("/unfinished"); await sleep(50)) expect(Date.now() < deadline, "what was written was not kept in time");
      await driver.quit();
      // What is too old goes when the app opens, though nobody looks at the history.
      const keepFor = (from, to) => writeFileSync(settingsFile, readFileSync(settingsFile, "utf8").replace(`keep_for = "${from}"`, `keep_for = "${to}"`));
      const old = `at_ms < ${Date.now() - 8 * 24 * 60 * 60 * 1000}`;
      inHistory((database) =>
        database.exec(`insert into sends (at_ms, unverified, method, address, outcome, total_us, request, ending, body_kept)
          values (1, 0, 'GET', 'https://a.test/old', 'cancelled', 0, '{}', '"Cancelled"', '"whole"')`),
      );
      const recent = counted(`not (${old})`);
      keepFor("always", "week");
      ({ driver, page } = await start());
      for (const deadline = Date.now() + 10_000; counted(old) > 0; await sleep(50)) expect(Date.now() < deadline, "what is too old is still there after opening the app");
      expect(counted("true") === recent, "opening the app deleted what is not old");
      keepFor("week", "always");
      await page.waitForTabs(["Petición nueva 1*", "First one", "Petición nueva 2"]);
      await page.waitFor("the address", `document.querySelector('.tab-panel:not([hidden]) .request-address').value === 'https://a.test/unfinished'`);
      expect(server.asked("/kept") === 0 && server.asked("/base/mine") === 0, "bringing the tabs back sent a request");

      for (const name of ["Petición nueva 1", "First one", "Petición nueva 2"]) {
        await page.clickButton(`Cerrar ${name}`, { label: true });
        await page.waitForDialog(texts.es.discard.again.replace("{{name}}", name));
        await page.clickButton(texts.es.discard.confirmTab);
        await page.waitForNoDialog();
      }
      await page.waitFor("the welcome screen in Spanish", `document.querySelector('.welcome-text')?.textContent.startsWith('Un cliente HTTP')`);
      await page.accessible("the welcome screen in the dark theme");
      await page.shot("07-welcome-dark-spanish");
    },
  ],
  [
    "the review of a team's folder, in the dark theme",
    async () => {
      const { folders } = texts.es;
      await openTeam(texts.es);
      await page.accessible("the review of a folder, in the dark theme");
      await page.shot("54-review-dark-spanish");
      await page.clickButton(folders.trust);
      await page.waitForNoDialog();
      writeFileSync(ofTeam("environments/shared.toml"), 'schema_version = 1\nname = "Shared"\n[variables]\nbase = "https://elsewhere.test"\n');
      await inMenuOf("orders-team", folders.reviewIt);
      await page.waitForDialog("https://elsewhere.test");
      await page.accessible("the review of a change, in the dark theme");
      await page.shot("55-review-changed-dark-spanish");
      await page.clickButton(folders.notNow);
      await page.waitForNoDialog();
      await inMenuOf("orders-team", folders.close);
      await page.waitForDialog(folders.closeText);
      await page.clickButton(folders.close);
      await page.waitForNoDialog();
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
      await page.sendTo(`${server.address}/{id}?q=a+b&q=c`);
      await page.waitFor("the path's value asked for", `document.querySelector('.request-refused')?.textContent.startsWith('«id» no tiene valor')`);
      await page.accessible("a request that cannot be sent, in the dark theme");
      await page.replace(`[aria-label="Valor de «id» en la ruta"]`, "echo");
      await page.sendByCommand();
      await page.waitForAnswer("200 OK");
      await page.choose("Partes de la respuesta", "headers");
      await page.accessible("the headers of an answer in the dark theme");
      await page.shot("17-headers-dark-spanish");
      await page.choose("Partes de la respuesta", "body");
      await page.sendTo(`${server.address}/events`);
      await page.waitFor("every event", `document.querySelectorAll('.tab-panel:not([hidden]) .body-heading').length === ${EVENTS}`);
      await page.accessible("a stream that comes, in the dark theme");
      await page.shot("32-events-dark-spanish");
      await page.clickButton("Cancelar");
      await page.waitForAnswer("200 OK");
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
      await page.waitForAnswer("Descargando la respuesta");
      await page.clickButton("Cancelar");
      await page.waitForAnswer("Cancelada");
      for (const deadline = Date.now() + 5_000; server.cut() === 0; await sleep(50)) expect(Date.now() < deadline, "the server was not told that nobody waits");
      expect(files().length === 0, `the earlier body's file is still there: ${files().join(", ")}`);
      expect(server.asked("/big") === 1 && server.asked("/endless") === 1, "a request was sent twice");
      await page.clickButton("Cerrar Petición nueva 1", { label: true });
      await page.waitForDialog(texts.es.discard.again.replace("{{name}}", "Petición nueva 1"));
      await page.clickButton(texts.es.discard.confirmTab);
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
      // The next step ends the app as they are here: all of them, and which one is in front.
      const kept = () => readFileSync(openTabs, "utf8").split("[[tabs]]").slice(1);
      const inFront = () => kept().find((tab) => /^active = true$/m.test(tab)) ?? "none";
      for (const deadline = Date.now() + 3_000; kept().length !== 15 || !/^number = 14$/m.test(inFront()); await sleep(50))
        expect(Date.now() < deadline, `${kept().length} tabs were kept, and in front\n${inFront()}`);
    },
  ],
  [
    "a page that fails says so, and its window can be closed",
    async () => {
      // Drawing the tabs throws from now on, whatever is drawn next.
      await driver.evaluate(`(() => { const find = Array.prototype.find; Array.prototype.find = function (...args) { if (this[0]?.body !== undefined && this[0]?.place !== undefined) throw new Error("broken by the smoke test"); return find.apply(this, args); }; })()`);
      await page.press("B", { ctrl: true });
      await page.waitFor("the page saying it failed", `document.querySelector('.crashed')?.textContent.includes('ha dejado de funcionar')`);
      await page.accessible("the page that failed");
      await page.shot("09-failed");
      await Promise.race([page.clickButton("Cerrar SpelaionAPI").catch(() => {}), sleep(5_000)]);
      await ends(5_000);
      await driver.quit();
      ({ driver, page } = await start());
      await page.waitFor("the tabs that were open", `document.querySelectorAll('[role=tab][id^=tab-]').length === 15 && document.querySelector('.tab[data-active=true]').textContent.includes('14')`);
    },
  ],
  [
    "tabs that cannot be shown do not keep the app from opening again",
    async () => {
      if (!driver.reloadWith) {
        log("NOT TESTED here: this driver cannot run anything before the page");
        return;
      }
      const { crash } = texts.es;
      // The first drawing of a tab throws, as one that the page does not know how to draw would.
      await driver.reloadWith(`(() => { const map = Array.prototype.map; Array.prototype.map = function (...args) { if (this[0]?.body !== undefined && this[0]?.place !== undefined) throw new Error("broken by the smoke test"); return map.apply(this, args); }; })()`);
      await page.waitFor("the page saying where the tabs are", `document.querySelector('.crashed p')?.textContent === ${JSON.stringify(crash.tabs.aside)}`);
      await page.accessible("the page that failed with its tabs");
      await page.shot("32-aside-dark-spanish");
      await Promise.race([page.clickButton(crash.close).catch(() => {}), sleep(5_000)]);
      await ends(5_000);
      await driver.quit();
      expect(!existsSync(openTabs) && existsSync(join(personal, "api/open-tabs.old.toml")), "the tabs were not put aside");
      ({ driver, page } = await start());
      await page.waitFor("the welcome screen", "document.querySelector('.welcome')");
    },
  ],
  [
    "a server's page is drawn in a window that does nothing, and one that takes for ever holds only that",
    async () => {
      const { page: pageTexts, notShown } = texts.es.answer;
      const inAnswer = (selector) => `document.querySelector('.tab-panel:not([hidden]) .answer ${selector}')`;
      const tabs = "document.querySelectorAll('[role=tab][id^=tab-]').length > 0";
      // Once its tabs are there, the page still has to say that it closes the window itself.
      const again = async () => {
        await driver.quit();
        ({ driver, page } = await start());
        await page.waitFor("the tabs", tabs);
        await sleep(1_500);
      };
      const far = await forbidden();
      // The step before may have just started the app, which does not hear its keys at once.
      await sleep(1_500);
      await page.press("F5");
      await page.waitFor("a tab", tabs);
      await page.settled();
      const nothing = await untouched(far);
      await page.sendTo(`${server.address}/hostile-page?far=${encodeURIComponent(far.address)}`);
      await page.waitFor("the page's text", `${inAnswer(".body-text")}?.textContent.startsWith('<!doctype html>')`);
      await page.clickButton(pageTexts.open);
      const window = await drawnInWindow("the page", "Tea & cake");
      expect(!(await driver.evaluate("!!document.querySelector('iframe')")), "a page is in the app's own");
      expect(await window.evaluate("!document.querySelector('script, link, iframe, object, video, a[href]')"), "the page has more than how it looks");
      // Tauri puts in every window what calls the app's commands. The page cannot run it; the test can.
      await window.evaluate(`void (window.called = 'no answer', typeof __TAURI_INTERNALS__ === 'undefined' ? window.called = 'nothing to call with' : __TAURI_INTERNALS__.invoke('get_settings').then(() => window.called = 'answered', (error) => window.called = String(error)))`);
      await sleep(1_000);
      const called = await window.evaluate("window.called");
      log(`a command called from the page's window: ${called}`);
      // WebKitGTK tells nothing to a page with no scripts, not even that.
      if (called === "no answer") log("NOT TESTED here: that the command was refused, as the page is told nothing");
      expect(["nothing to call with", "only the app's own page has commands", ...(windows ? [] : ["no answer"])].includes(called), "the page's window has the app's commands");
      await window.screenshot(join(out, "50-page-window.png"));
      await nothing("the page");
      expect(far.connections() === 0, "the page connected to another server");
      // What the window alone stops, had the core let all of it pass.
      if (window.write) {
        await window.write(hostilePage(far.address));
        expect(await window.evaluate("document.querySelectorAll('script, iframe, form').length === 4"), "the page as it came is not in its window");
        await nothing("the page as it came");
        expect((await window.evaluate("document.title")) === "Hostile", "the page as it came ran");
      } else log("NOT TESTED here: this driver cannot put a page as it came in the window");
      far.close();

      // One that takes for ever to be drawn holds its window, not the app's. Another page in its
      // place would end the driver's session with WebKitGTK, so the app starts again there.
      if (!windows) await again();
      await page.sendTo(`${server.address}/slow-page`);
      await page.waitFor("the slow page's text", `${inAnswer(".body-text")}?.textContent.includes('Slow')`);
      await page.clickButton(pageTexts.open);
      let longest = 0;
      for (const end = Date.now() + 6_000; Date.now() < end; await sleep(50)) {
        const asked = Date.now();
        await driver.evaluate("new Promise((drawn) => requestAnimationFrame(() => setTimeout(() => drawn(true))))");
        longest = Math.max(longest, Date.now() - asked);
      }
      log(`while a slow page was drawn, the app took ${longest} ms to answer at the most`);
      expect(longest < 2_000, `a slow page held the app for ${longest} ms`);
      expect((await driver.otherWindows()).length === 1, "the slow page has no window, so nothing was tried");
      if (windows) {
        // It is ended by itself, and said.
        await page.waitFor("that it takes too long", `${inAnswer(".answer-problem")}?.textContent === ${JSON.stringify(notShown.tooLong)}`, 15_000);
        expect((await driver.otherWindows()).length === 0, "the window of the slow page is still there");
        await page.accessible("a page that takes too long");
        await page.shot("50-page-slow-dark-spanish");
        // One that is being drawn gives its place to another.
        await page.clickButton(pageTexts.open);
        await sleep(1_500);
        const [before] = await driver.otherWindows();
        expect(before !== undefined, "the slow page has no window the second time");
        await page.sendTo(`${server.address}/page`);
        await page.waitFor("another page's text", `${inAnswer(".body-text")}?.textContent.includes('run')`);
        await page.clickButton(pageTexts.open);
        const other = await drawnInWindow("another page", "Hello", before.id);
        // The second is asked for while the first one's window is made, which must not stay.
        const open = await page.mark("the button that opens it", `[...document.querySelectorAll('.tab-panel:not([hidden]) button')].find((b) => b.ariaDisabled !== 'true' && b.textContent.trim() === ${JSON.stringify(pageTexts.open)})`);
        await driver.evaluate(`(() => { const button = document.querySelector(${JSON.stringify(open)}); button.click(); button.click(); })()`);
        await drawnInWindow("a page asked for twice at once", "Hello", other.id);
      } else {
        // The app ends what draws the page, and WebKitGTK ends the driver's session with it. The
        // app goes on, with only its own page.
        await ends(15_000);
        const alive = () => programs().filter(({ command }) => command.startsWith(app));
        const drawing = () => programs().filter(({ parent, command }) => command.includes("/WebKitWebProcess ") && alive().some(({ pid }) => pid === parent));
        for (const deadline = Date.now() + 5_000; drawing().length !== 1; await sleep(200))
          expect(Date.now() < deadline, `${alive().length} apps are running, and ${drawing().length} processes draw their pages`);
        expect(alive().length === 1, `${alive().length} apps are running`);
        log("the page's process has ended, and the app goes on");
        log("NOT TESTED here: what the app says then, and another page in its place, as the driver's session ends with the page");
        // Nothing drives it any more, and it holds the open tabs.
        process.kill(alive()[0].pid);
      }
      await again();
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
