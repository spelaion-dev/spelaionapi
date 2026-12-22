// The page's logic that needs no window. Node runs the TypeScript sources directly, by stripping
// their types.
import assert from "node:assert/strict";
import { test } from "node:test";
import { activated, closed, cycled, edited, moved, NO_TABS, opened, unsaved } from "../src/drafts.ts";
import { chosenLanguage, systemLanguage } from "../src/language.ts";
import { platformOf } from "../src/platform.ts";
import { HIDDEN, pressed, REQUESTS, toggled } from "../src/sidePanel.ts";

test("the interface takes the first of the system's languages that it has, or English", () => {
  assert.equal(systemLanguage(["es-ES", "en-US"]), "es");
  assert.equal(systemLanguage(["fr-FR", "es-MX", "en"]), "es");
  assert.equal(systemLanguage(["en-GB", "es"]), "en");
  assert.equal(systemLanguage(["ES"]), "es");
  assert.equal(systemLanguage(["fr-FR", "de"]), "en");
  assert.equal(systemLanguage([]), "en");
  assert.equal(systemLanguage(["estonian-like-but-not-es"]), "en");
});

test("the settings choose the language, or leave it to the system", () => {
  assert.equal(chosenLanguage("system", ["es-ES", "en"]), "es");
  assert.equal(chosenLanguage("en", ["es-ES"]), "en");
  assert.equal(chosenLanguage("es", ["en-US"]), "es");
});

test("Ctrl+B and the view's own button hide the side panel and bring it back", () => {
  assert.equal(toggled(REQUESTS), HIDDEN);
  assert.equal(toggled(HIDDEN), REQUESTS);
  assert.equal(pressed(REQUESTS, "requests"), HIDDEN);
  assert.equal(pressed(HIDDEN, "requests"), REQUESTS);
});

test("the title bar follows the system the window runs on", () => {
  assert.equal(platformOf("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Edg/140"), "windows");
  assert.equal(platformOf("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)"), "macos");
  assert.equal(platformOf("Mozilla/5.0 (X11; Linux x86_64)"), "linux");
});

const three = () => opened(opened(opened(NO_TABS)));
const ids = (tabs) => tabs.tabs.map((tab) => tab.id);

test("a new request opens in front, named with the lowest free number", () => {
  const tabs = three();
  assert.deepEqual(tabs.tabs.map((tab) => tab.number), [1, 2, 3]);
  assert.equal(tabs.active, 3);
  const again = opened(closed(tabs, [2]));
  assert.deepEqual(again.tabs.map((tab) => tab.number), [1, 3, 2]);
  assert.deepEqual(ids(again), [1, 3, 4], "an id is never used twice");
});

test("closing the tab in front shows the next one, or the last", () => {
  assert.equal(closed(activated(three(), 2), [2]).active, 3);
  assert.equal(closed(three(), [3]).active, 2);
  assert.equal(closed(activated(three(), 1), [3]).active, 1, "another tab closes: the same stays");
  assert.equal(closed(activated(three(), 1), [1, 2]).active, 3);
  assert.equal(closed(three(), [1, 2, 3]).active, null);
});

test("tabs move and are gone round", () => {
  assert.deepEqual(ids(moved(three(), 1, 2)), [2, 3, 1]);
  assert.deepEqual(ids(moved(three(), 3, 0)), [3, 1, 2]);
  assert.deepEqual(ids(moved(three(), 1, -1)), [1, 2, 3]);
  assert.deepEqual(ids(moved(three(), 3, 9)), [1, 2, 3]);
  assert.equal(cycled(three(), 1).active, 1);
  assert.equal(cycled(activated(three(), 1), -1).active, 3);
  assert.equal(cycled(NO_TABS, 1), NO_TABS);
  assert.equal(activated(three(), 9).active, 3, "a tab that is gone");
});

test("closing asks only about the tabs with something written", () => {
  const tabs = edited(edited(three(), 2, { body: "{}" }), 3, { address: "http://a" });
  assert.deepEqual(unsaved(tabs, [1]), []);
  assert.deepEqual(unsaved(tabs, [1, 2, 3]).map((tab) => tab.id), [2, 3]);
  assert.deepEqual(unsaved(edited(tabs, 2, { body: "" }), [2]), [], "emptied again");
  assert.deepEqual(unsaved(edited(three(), 1, { method: "POST" }), [1]), [], "a method alone is nothing written");
});
