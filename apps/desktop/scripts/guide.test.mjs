// The user guide (`docs/guide`) says what the app says: what is in bold is a text of the interface, the
// keys are the app's, each picture is there in both themes, and every link leads somewhere.
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { test } from "node:test";

const root = resolve(import.meta.dirname, "../../..");
const guide = join(root, "docs/guide");
const pages = readdirSync(guide).filter((name) => name.endsWith(".md")).map((name) => [name, readFileSync(join(guide, name), "utf8")]);
const values = (one) => (typeof one === "string" ? [one] : Object.values(one).flatMap(values));
const shell = JSON.parse(readFileSync(join(root, "apps/desktop/src/locales/en/shell.json"), "utf8"));
const texts = new Set(values(shell));
const keymap = readFileSync(join(root, "apps/desktop/src/keymap.ts"), "utf8");
const commands = [...keymap.matchAll(/\{ id: "(\w+)", keys: "([^"]*)" \}/g)].map(([, id, keys]) => ({ keys, title: shell.palette.commands[id] }));

/** What is in bold and is not of the app: whole sentences, for whoever looks through the page. */
const isSentence = (text) => /[.:,?]$/.test(text) || SAID.has(text);
const SAID = new Set(["Search it", "Open one", "What is in bold is what the app says", "A secret does not go in a request", "What a folder says is for everything in it", "Secrets are taken out before it is written"]);
/** The bold texts of a page, each on one line. */
export const bold = (page) => [...page.replace(/```[\s\S]*?```/g, "").matchAll(/\*\*(.+?)\*\*/gs)].map(([, text]) => text.replace(/\s+/g, " "));

test("what is in bold is what the app says", () => {
  assert.ok(pages.length > 5);
  for (const [name, page] of pages) {
    for (const text of bold(page)) {
      const wrong = text.split(" → ").filter((part) => !texts.has(part));
      assert.ok(wrong.length === 0 || isSentence(text), `${name}: the app does not say "${text}"`);
    }
  }
});

test("the keys are the ones that the app starts with", () => {
  assert.ok(commands.length > 50);
  for (const [name, page] of pages) {
    for (const [, keys] of page.matchAll(/`((?:Ctrl|Shift|Alt)\+[^`]+)`/g)) assert.ok(commands.some((one) => one.keys === keys), `${name}: no command has ${keys}`);
    // A row of a table, or "`keys` is **the command**".
    for (const [, keys, title] of page.matchAll(/`((?:Ctrl|Shift|Alt)\+[^`]+)`(?: \| | is )\*\*(.+?)\*\*/gs)) {
      assert.equal(commands.find((one) => one.keys === keys).title, title.replace(/\s+/g, " "), `${name}: ${keys}`);
    }
  }
});

test("each picture is there in both themes, and none is left over", () => {
  const used = new Set();
  for (const [name, page] of pages) {
    const both = [...page.matchAll(/<picture>\n {2}<source media="\(prefers-color-scheme: dark\)" srcset="images\/([\w-]+)-dark\.png">\n {2}<img alt="([^"]+)" src="images\/([\w-]+)-light\.png">\n<\/picture>/g)];
    assert.equal(both.length, page.split("images/").length / 2 - 0.5, `${name}: a picture is not in both themes`);
    for (const [, dark, , light] of both) {
      assert.equal(dark, light, name);
      used.add(`${dark}-dark.png`).add(`${light}-light.png`);
    }
  }
  assert.deepEqual(readdirSync(join(guide, "images")).sort(), [...used].sort());
});

test("every link of the guide leads to a page, and to a title of it", () => {
  const titles = (page) => [...page.matchAll(/^#+ (.+)$/gm)].map(([, title]) => title.toLowerCase().replace(/[^\p{L}\p{N} _-]/gu, "").replaceAll(" ", "-"));
  for (const [name, page] of pages) {
    for (const [, to] of page.matchAll(/\]\(([^)]+)\)/g)) {
      if (to.startsWith("https://")) continue;
      const [file, title] = to.split("#");
      const path = file === "" ? join(guide, name) : join(guide, file);
      assert.ok(existsSync(path), `${name}: ${to}`);
      if (title) assert.ok(titles(readFileSync(path, "utf8")).includes(title), `${name}: ${to} has no such title`);
    }
  }
});
