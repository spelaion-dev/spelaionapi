// The commands and their keys: written as the core checks them, the person's own over the
// defaults, collisions, and every command in both languages.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { bindings, COMMANDS, commandFor, conflictOf, filtered, isRequestCommand, isShortcut, keysOf, keysText, needsTab, ownKeys, RESERVED, tabNumber } from "../src/keymap.ts";

const press = (key, mods = {}) => ({ ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, key, ...mods });

test("a key press is written as the settings write it, modifiers in order, letters upper case", () => {
  assert.equal(keysOf(press("p", { ctrlKey: true, shiftKey: true })), "Ctrl+Shift+P");
  assert.equal(keysOf(press("b", { metaKey: true })), "Ctrl+B", "Cmd is Ctrl");
  assert.equal(keysOf(press(" ", { ctrlKey: true })), "Ctrl+Space");
  assert.equal(keysOf(press("F11")), "F11");
  assert.equal(keysOf(press("Shift", { shiftKey: true })), null, "a modifier alone");
  assert.equal(keysOf(press("MediaPlayPause")), null);
  assert.equal(keysText("Ctrl+Shift+P", true), "⌘Shift+P");
});

test("a shortcut has Ctrl or Alt, or is a function key, and its parts once", () => {
  for (const good of ["", "Ctrl+Shift+P", "Ctrl+,", "F11", "Alt+F4", "Ctrl++", "Shift+F10"]) assert.ok(isShortcut(good), good);
  for (const bad of ["P", "Shift+P", "Ctrl+Ctrl+P", "Cmd+P", "Ctrl+Foo", "Super+P"]) assert.ok(!isShortcut(bad), bad);
  for (const command of COMMANDS) assert.ok(isShortcut(command.keys), command.id);
});

test("the person's keys replace the defaults, a bad one is ignored, and only differences are saved", () => {
  const current = bindings({ toggle_side_panel: "Ctrl+Shift+B", full_screen: "", open_settings: "B" });
  assert.equal(current.get("toggle_side_panel"), "Ctrl+Shift+B");
  assert.equal(current.get("full_screen"), "", "taken away");
  assert.equal(current.get("open_settings"), "Ctrl+,", "not a shortcut: the default stays");
  assert.equal(commandFor("Ctrl+Shift+B", current), "toggle_side_panel");
  assert.equal(commandFor("Ctrl+B", current), null);
  assert.equal(ownKeys("close_tab", "Ctrl+W"), null, "a default is not written");
  assert.equal(ownKeys("close_tab", "F4"), "F4");
  assert.equal(ownKeys("close_tab", ""), "", "no keys is a choice, not the default");
});

test("the keys that the person gave to a command are not taken by the default of another", () => {
  // `show_agents` goes before in the list, and came after.
  const current = bindings({ last_tab: "Ctrl+Shift+Y", show_agents: undefined });
  assert.equal(commandFor("Ctrl+Shift+Y", current), "last_tab");
  assert.equal(current.get("show_agents"), "");
  assert.equal(bindings({ last_tab: "" }).get("show_agents"), "Ctrl+Shift+Y");
  const swapped = bindings({ last_tab: "Ctrl+Shift+Y", show_agents: "Ctrl+9" });
  assert.deepEqual([swapped.get("last_tab"), swapped.get("show_agents")], ["Ctrl+Shift+Y", "Ctrl+9"]);
});

test("two commands never share keys, and the editor's keys are taken", () => {
  const current = bindings({});
  assert.equal(conflictOf("full_screen", "Ctrl+B", current), "toggle_side_panel");
  assert.equal(conflictOf("toggle_side_panel", "Ctrl+B", current), null, "its own keys");
  for (const keys of RESERVED) assert.equal(conflictOf("full_screen", keys, current), "reserved", keys);
  assert.equal(conflictOf("full_screen", "", current), null);
  const defaults = COMMANDS.map((command) => command.keys).filter((keys) => keys !== "");
  assert.equal(new Set(defaults).size, defaults.length, "no two defaults are the same");
  assert.ok(defaults.every((keys) => !RESERVED.includes(keys)));
});

test("a tab is gone to by its place, counted from the first", () => {
  assert.deepEqual(["go_to_tab_1", "go_to_tab_8", "last_tab", "close_tab"].map(tabNumber), [0, 7, null, null]);
  const current = bindings({ go_to_tab_3: "Alt+3" });
  assert.deepEqual(["Ctrl+2", "Alt+3", "Ctrl+3", "Ctrl+9"].map((keys) => commandFor(keys, current)), ["go_to_tab_2", "go_to_tab_3", null, "last_tab"]);
});

test("only the commands on a tab need one", () => {
  assert.deepEqual(COMMANDS.filter((command) => needsTab(command.id)).map((command) => command.id), ["save_request", "save_all", "send_request", "cancel_request", "save_response", "save_example", "format_body", "show_variable", "make_variable", "only_request", "only_response", "older_response", "newer_response", "copy_as_curl", "copy_as_code", "choose_environment", "show_request_history", "close_tab", "next_tab", "previous_tab", "duplicate_tab", "pin_tab", "move_tab_right", "move_tab_left", ...[1, 2, 3, 4, 5, 6, 7, 8].map((number) => `go_to_tab_${number}`), "last_tab"]);
  for (const command of COMMANDS) assert.ok(needsTab(command.id) || !isRequestCommand(command.id), command.id);
});

test("every command has a title in English and Spanish, and the palette finds it by words", () => {
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const command of COMMANDS) assert.ok(texts[`palette.commands.${command.id}`], `${locale}: ${command.id}`);
    for (const key of ["title", "search", "none", "noShortcut", "unavailable"]) assert.ok(texts[`palette.${key}`], `${locale}: palette.${key}`);
  }
  const titles = { toggle_side_panel: "Hide or show the side panel", full_screen: "Full screen" };
  const found = filtered("side PANEL", (id) => titles[id] ?? id);
  assert.deepEqual(found.map((command) => command.id), ["toggle_side_panel"]);
  assert.equal(filtered("", (id) => id).length, COMMANDS.length);
});
