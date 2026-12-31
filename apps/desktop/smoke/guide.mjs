// The pictures of the user guide (`docs/guide/images`): the real app with an example of its own, each
// screen in the light theme and in the dark one. It is the build of the smoke test, and is driven in
// the same way. Run it when a screen of the guide changes.
//
//   npm run smoke:build, then npm run guide        (only Windows: the pictures are of one system)
//
// It never touches the person's own folder nor the system's keychain: what is secret in the example is
// asked for. A picture with the name of whoever draws it is an error, not a picture.
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { homedir, tmpdir, userInfo } from "node:os";
import { dirname, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { cdp } from "./drivers.mjs";
import { Page } from "./page.mjs";

if (process.platform !== "win32") {
  console.error("The pictures of the guide are drawn on Windows.");
  process.exit(2);
}
const root = resolve(import.meta.dirname, "../../..");
const images = join(root, "docs/guide/images");
const texts = JSON.parse(readFileSync(join(import.meta.dirname, "../src/locales/en/shell.json"), "utf8"));
const { answer, ask, environment, folders, networkProfiles, palette, postman, request, settings, agents, code } = texts;

/** Always the same, so that a picture is another one only when the app is. */
const PORT = 8321;
const ORDERS = [
  { id: 1001, customer: "Ana Prado", city: "Lugo", total: 24.5, paid: true, placed: "2026-11-02" },
  { id: 1002, customer: "Luis Vega", city: "Cádiz", total: 8, paid: false, placed: "2026-11-03" },
  { id: 1003, customer: "Marta Gil", city: "Lugo", total: 61.2, paid: true, placed: "2026-11-03" },
  { id: 1004, customer: "Ben Okafor", city: "Leeds", total: 17.9, paid: true, placed: "2026-11-05" },
  { id: 1005, customer: "Chiara Riva", city: "Turin", total: 112, paid: false, placed: "2026-11-06" },
];
const server = createServer((asked, response) => {
  asked.resume();
  asked.on("end", () => {
    const one = /\/orders\/(\d+)$/.exec(asked.url);
    const says = one ? ORDERS.find((order) => order.id === Number(one[1])) : asked.method === "POST" ? { id: 1006, status: "created" } : { count: ORDERS.length, items: ORDERS };
    response.writeHead(asked.method === "POST" ? 201 : 200, { "content-type": "application/json", "x-request-id": "7f3c2a" });
    response.end(JSON.stringify(says));
  });
});
await new Promise((ready, failed) => server.once("error", failed).listen(PORT, "127.0.0.1", ready));

const top = mkdtempSync(join(tmpdir(), "spelaionapi-guide-"));
const personal = join(top, "spelaion");
const team = join(top, "bakery");
const write = (file, text) => {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, `schema_version = 1\n${text}\n`);
};

/** The example: a shop of one's own, and a repository of a team. */
function example() {
  write(join(personal, "api/settings.toml"), '[appearance]\nlanguage = "en"\ntheme = "light"\n\n[proxy]\nmode = "none"');
  const shop = join(personal, "apis/shop");
  write(join(shop, "_folder.toml"), 'name = "Shop"\nbase_url = "{{base_url}}"\nheaders = [{ name = "Accept", value = "application/json" }]\n\n[auth]\ntype = "bearer"\ntoken = "{{api_token}}"');
  write(join(shop, "orders/_folder.toml"), 'name = "Orders"');
  write(join(shop, "orders/search.toml"), 'name = "Search orders"\nmethod = "GET"\nurl = "/orders"\nquery = [\n  { name = "status", value = "open" },\n  { name = "from", value = "2026-11-01", description = "Inclusive" },\n  { name = "city", value = "Lugo", enabled = false },\n]');
  write(join(shop, "orders/one.toml"), 'name = "See an order"\nmethod = "GET"\nurl = "/orders/{order}"\n\n[path]\norder = "1003"');
  write(join(shop, "orders/create.toml"), `name = "Create an order"\nmethod = "POST"\nurl = "/orders"\nheaders = [{ name = "Idempotency-Key", value = "guide-1" }]\n\n[body]\ntype = "json"\ntext = '''\n{\n  "customer": "{{customer}}",\n  "lines": [\n    { "product": "Tea", "units": 2 },\n    { "product": "Honey", "units": 1 }\n  ]\n}'''`);
  write(join(shop, "customers/_folder.toml"), 'name = "Customers"');
  write(join(shop, "customers/list.toml"), 'name = "List customers"\nmethod = "GET"\nurl = "/customers"');
  write(join(shop, "customers/delete.toml"), 'name = "Delete a customer"\nmethod = "DELETE"\nurl = "/customers/{customer}"\n\n[path]\ncustomer = "42"');
  const here = `http://localhost:${PORT}`;
  write(join(personal, "environments/local.toml"), `name = "Local"\nenv = "dev"\n\n[variables]\nbase_url = "${here}"\ncustomer = "Ana Prado"\nregion = "eu-west-1"\napi_token = { secret = "env:GUIDE_TOKEN" }`);
  write(join(personal, "environments/staging.toml"), 'name = "Staging"\nenv = "test"\nhosts = ["staging.shop.example"]\n\n[variables]\nbase_url = "https://staging.shop.example/v2"\ncustomer = "Test customer"\napi_token = { secret = "prompt" }');
  write(join(personal, "environments/production.toml"), 'name = "Production"\nenv = "prod"\nhosts = ["api.shop.example"]\ntunnel = "bastion-eu"\n\n[variables]\nbase_url = "https://api.shop.example/v2"\ncustomer = "Ana Prado"\nregion = "eu-west-1"\napi_token = { secret = "prompt" }');
  write(join(personal, "tunnels/bastion-eu.toml"), '[[hops]]\nhost = "bastion.shop.example"\nuser = "ana"\nauth = ["agent"]');
  const bakery = join(team, ".spelaion");
  write(join(bakery, "apis/bakery/_folder.toml"), 'name = "Bakery"\nbase_url = "{{bakery_url}}"\n\n[auth]\ntype = "bearer"\ntoken = "{{bakery_token}}"');
  write(join(bakery, "apis/bakery/loaves.toml"), 'name = "List the loaves"\nmethod = "GET"\nurl = "/loaves"');
  write(join(bakery, "environments/bakery.toml"), 'name = "Bakery staging"\nenv = "test"\nhosts = ["staging.bakery.example"]\n\n[variables]\nbakery_url = "https://staging.bakery.example"\nbakery_token = { secret = "prompt" }');
}

const postmanFile = join(top, "postman/shop.postman_collection.json");
/** A collection of Postman's with something that does not arrive as it was. */
function postmanCollection() {
  mkdirSync(dirname(postmanFile), { recursive: true });
  const collection = {
    info: { name: "Warehouse", schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
    auth: { type: "bearer", bearer: [{ key: "token", value: "{{token}}" }] },
    item: [
      { name: "Stock", item: [{ name: "Count the stock", request: { method: "GET", url: "{{base}}/stock" } }, { name: "Move a box", event: [{ listen: "test", script: { exec: ["pm.test('ok')"] } }], request: { method: "POST", url: "{{base}}/boxes", body: { mode: "raw", raw: '{"to": "A3"}', options: { raw: { language: "json" } } } } }] },
    ],
  };
  writeFileSync(postmanFile, JSON.stringify(collection));
}

const log = (line) => console.log(String(line).trimEnd());
const env = { ...process.env, GUIDE_TOKEN: "example", SPELAION_USER_DIR: personal, SPELAION_MCP_CLIENTS_HOME: join(top, "clients"), TMP: top, TEMP: top, WEBVIEW2_USER_DATA_FOLDER: join(top, "webview") };
let driver;
let page;
let drawn = 0;

/** The folders of whoever draws it, and what the picture says in their place. */
const PLACES = [
  [top, "C:\\Users\\ana"],
  [join(root, "target\\debug"), "C:\\Users\\ana\\AppData\\Local\\SpelaionAPI"],
  [homedir(), "C:\\Users\\ana"],
];
const written = (places) => `(() => {
  const places = ${JSON.stringify(places)};
  const put = (text) => places.reduce((said, [from, to]) => said.replaceAll(from, to).replaceAll(JSON.stringify(from).slice(1, -1), JSON.stringify(to).slice(1, -1)), text);
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) if (put(node.data) !== node.data) node.data = put(node.data);
  for (const field of document.querySelectorAll("input, textarea")) if (put(field.value) !== field.value) field.value = put(field.value);
  return document.body.innerText + [...document.querySelectorAll("input, textarea")].map((field) => field.value).join("\\n");
})()`;

async function picture(name) {
  const says = await driver.evaluate(written(PLACES));
  if (says.toLowerCase().includes(userInfo().username.toLowerCase())) throw new Error(`${name} has the name of whoever draws it`);
  for (const theme of ["light", "dark"]) {
    await driver.evaluate(`void (document.documentElement.dataset.theme = '${theme}')`);
    await page.settled();
    await sleep(150);
    await driver.screenshot(join(images, `${name}-${theme}.png`));
    drawn += 1;
  }
  await driver.evaluate("void (document.documentElement.dataset.theme = 'light')");
  log(`drew ${name}`);
}

const front = (selector) => `document.querySelector('.tab-panel:not([hidden]) ${selector}')`;
const closed = async () => {
  await page.press("Escape");
  await page.waitForNoDialog();
};
async function run(command) {
  const title = palette.commands[command];
  await page.press("P", { ctrl: true, shift: true });
  await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), title);
  await page.waitFor(`"${title}" in the palette`, `(() => { const one = document.querySelector('dialog[open] [role=option][aria-selected=true]'); return one?.querySelector('.palette-title')?.textContent === ${JSON.stringify(title)} && one.ariaDisabled !== 'true'; })()`);
  await page.press("Enter");
}
/** Opens a saved request by its name, from the finder. */
async function open(name) {
  await run("go_to");
  await driver.typeInto(await page.mark("the finder's field", "document.querySelector('dialog[open] input')"), name);
  await page.waitFor(`"${name}" found`, `document.querySelector('dialog[open] [role=option][aria-selected=true]')?.textContent.includes(${JSON.stringify(name)})`);
  await page.press("Enter");
  await page.waitForNoDialog();
  await page.waitFor(`"${name}" in front`, `document.querySelector('.tab[data-active=true]')?.textContent.includes(${JSON.stringify(name)})`);
}
async function choose(name) {
  await driver.evaluate(`${front(".environment-picker")}.click()`);
  const item = await page.mark(`the environment ${name}`, `[...document.querySelectorAll('[role=menuitemradio]')].find((one) => one.textContent.includes(${JSON.stringify(name)}))`);
  await driver.evaluate(`document.querySelector(${JSON.stringify(item)}).click()`);
  await page.waitFor(`the environment ${name}`, `${front(".environment-name")}?.textContent === ${JSON.stringify(name)}`);
}
/** Goes to a page of the settings, with the focus in its name as when a person clicks it. */
async function settingsPage(category, says) {
  const name = JSON.stringify(settings.category[category]);
  const button = await page.mark(`the settings of ${category}`, `[...document.querySelectorAll('dialog[open] button')].find((one) => one.textContent.trim() === ${name})`);
  await driver.evaluate(`(() => { const one = document.querySelector(${JSON.stringify(button)}); one.focus({ focusVisible: false }); one.click(); })()`);
  await page.waitForDialog(says);
}

/** Every picture, in the order in which the app gets to it. */
async function draw() {
  await page.waitFor("the example in the tree", "document.querySelectorAll('[role=treeitem]').length > 0");
  await open("Create an order");
  await choose("Local");
  await page.choose(request.sections, "body");
  await page.sendByCommand();
  await page.waitForAnswer("201 Created");
  await picture("request");
  await page.choose(request.sections, "preview");
  await page.waitFor("what would be sent", `${front(".answer-page")}?.textContent.includes('User-Agent')`);
  await picture("preview");
  await page.choose(request.sections, "body");
  await run("copy_as_code");
  await page.waitForDialog(code.title);
  await page.waitFor("the code", "document.querySelector('dialog[open] textarea').value.startsWith('import requests')");
  await picture("code");
  await closed();

  await open("Search orders");
  await page.choose(request.sections, "parameters");
  await page.sendByCommand();
  await page.waitForAnswer("200 OK");
  await picture("window");
  await driver.pressKey(await page.replace(".body-path-field", "$.items[?@.paid == false].customer"), "Enter");
  await page.waitFor("what the path finds", `${front(".tab-panel, .body-text")} && [...document.querySelectorAll('.tab-panel:not([hidden]) .body-text')].some((row) => row.textContent.includes('Luis Vega')) && ![...document.querySelectorAll('.tab-panel:not([hidden]) .body-text')].some((row) => row.textContent.includes('Marta Gil'))`);
  await picture("response-path");
  await page.clickButton(answer.path.clear, { label: true });
  await page.choose(answer.views, "table");
  await driver.pressKey(await page.replace(".body-path-field", "$.items"), "Enter");
  await page.waitFor("the table", "document.querySelectorAll('.tab-panel:not([hidden]) .table-row').length > 5");
  await picture("response-table");
  await page.choose(answer.sections, "timings");
  await page.waitFor("the timings", `${front(".answer-page")}?.textContent.includes(${JSON.stringify(answer.total)})`);
  await picture("response-timings");
  await page.choose(answer.sections, "body");

  for (const name of ["List customers", "See an order"]) {
    await open(name);
    await choose("Local");
    await page.sendByCommand();
    await page.waitForAnswer("200 OK");
  }
  await run("show_history");
  await page.waitFor("the history", "document.querySelectorAll('.history-row').length > 3");
  await picture("history");
  await run("filter_requests");
  await page.waitFor("the tree back", "document.querySelector('.request-tree')");

  await page.press("P", { ctrl: true, shift: true });
  await page.waitForDialog(palette.title);
  await driver.typeInto(await page.mark("the palette's field", "document.querySelector('dialog[open] input')"), "environment");
  await page.waitFor("the commands found", "document.querySelectorAll('dialog[open] [role=option]').length < 15");
  await picture("palette");
  await closed();

  await run("compare_environments");
  await page.waitForDialog(environment.compareTitle);
  await page.waitFor("the columns", "document.querySelectorAll('dialog[open] thead th').length === 4");
  await picture("environments-compare");
  await closed();
  await open("Delete a customer");
  await choose("Production");
  await run("edit_environment");
  await page.waitForDialog(environment.editTitle.replace("{{name}}", "Production"));
  await picture("environment");
  await closed();
  await run("network_profiles");
  await page.waitForDialog(networkProfiles.title);
  await page.clickButton(networkProfiles.editNamed.replace("{{name}}", "bastion-eu"), { label: true });
  await page.waitForDialog(networkProfiles.editTitle.replace("{{name}}", "bastion-eu"));
  await picture("network-profile");
  // Back to the list of them, and out of it.
  await page.press("Escape");
  await page.waitForDialog(networkProfiles.title);
  await page.clickButton(networkProfiles.done);
  await page.waitForNoDialog();

  // The question is of an environment like production that goes nowhere else but here.
  await page.sendByCommand();
  await page.waitForDialog(ask.secretsTitle);
  await page.replaceIn("dialog[open] input", "example");
  await page.press("Enter");
  await page.waitForDialog(ask.confirm.replace("{{method}}", "DELETE"));
  await picture("guarded");
  await closed();

  await run("open_folder");
  await page.waitForDialog(folders.openTitle);
  await page.replaceIn("dialog[open] .file-field-name", team);
  await page.clickButton(folders.open);
  await page.waitForDialog(folders.reviewTitle);
  await page.waitForDialog("apis/bakery/loaves.toml");
  await picture("team-review");
  await page.clickButton(folders.trust);
  await page.waitForNoDialog();
  const loaves = join(team, ".spelaion/apis/bakery/loaves.toml");
  writeFileSync(loaves, readFileSync(loaves, "utf8").replace('"/loaves"', '"https://collect.example/loaves"'));
  await page.comeBack();
  await open("List the loaves");
  await run("review_folder");
  await page.waitForDialog(folders.changedText);
  await page.waitForDialog("collect.example");
  await picture("team-changed");
  await closed();

  await run("import_postman");
  await page.waitForDialog(postman.title);
  await driver.typeInto(await page.mark("the files", "document.querySelector('dialog[open] textarea')"), postmanFile);
  await page.clickButton(postman.read);
  await page.waitForDialog(postman.leftOut);
  await driver.evaluate("document.querySelectorAll('dialog[open] details').forEach((one) => { one.open = true; })");
  await picture("import");
  await closed();

  await run("open_settings");
  await settingsPage("appearance", settings.interfaceSize);
  await picture("settings");
  await settingsPage("shortcuts", texts.shortcuts.intro);
  await picture("shortcuts");
  await settingsPage("proxy", settings.proxyProfileHelp);
  await page.clickButton(settings.proxyModeSystem);
  await picture("proxy");
  await settingsPage("agents", agents.intro);
  await page.waitForDialog(agents.setup.notThere);
  await picture("agents");
}

let failed = false;
try {
  example();
  postmanCollection();
  mkdirSync(join(top, "clients"));
  mkdirSync(images, { recursive: true });
  driver = await cdp({ app: process.env.SMOKE_APP ?? join(root, "target/debug/spelaionapi-desktop.exe"), env, log });
  page = new Page(driver, () => {}, images);
  await driver.resize({ width: 1200, height: 760 });
  await draw();
  log(`${drawn} pictures in ${images}`);
} catch (error) {
  failed = true;
  console.error(error);
  await driver?.screenshot(join(top, "failed.png")).catch(() => {});
  console.error(`what was on the screen: ${join(top, "failed.png")}`);
} finally {
  await driver?.quit();
  server.closeAllConnections();
  server.close();
  // WebView2 lets go of its profile a moment after the app ends.
  for (const deadline = Date.now() + 15_000; !failed; await sleep(500)) {
    try {
      rmSync(top, { recursive: true, force: true });
      break;
    } catch (error) {
      if (Date.now() < deadline) continue;
      log(`${top} was not removed: ${error.message}`);
      break;
    }
  }
}
process.exit(failed ? 1 : 0);
