// The page's logic that needs no window. Node runs the TypeScript sources directly, by stripping
// their types.
import assert from "node:assert/strict";
import { test } from "node:test";
import { withParameter } from "../src/address.ts";
import { activated, closed, cycled, draftItem, edited, hasBody, moved, NO_TABS, opened, unsaved, withHeader, withoutHeader } from "../src/drafts.ts";
import { chosenLanguage, systemLanguage } from "../src/language.ts";
import { platformOf } from "../src/platform.ts";
import { AGENTS, HIDDEN, HISTORY, pressed, REQUESTS, toggled } from "../src/sidePanel.ts";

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
  assert.equal(toggled(HISTORY), HIDDEN);
  assert.equal(pressed(REQUESTS, "history"), HISTORY);
  assert.equal(pressed(HISTORY, "history"), HIDDEN);
  assert.equal(pressed(HISTORY, "agents"), AGENTS);
  assert.equal(pressed(AGENTS, "agents"), HIDDEN);
  assert.equal(toggled(AGENTS), HIDDEN);
  assert.equal(pressed(HISTORY, "requests"), REQUESTS);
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
  assert.deepEqual(tabs.tabs.map((tab) => tab.place.number), [1, 2, 3]);
  assert.equal(tabs.active, 3);
  const again = opened(closed(tabs, [2]));
  assert.deepEqual(again.tabs.map((tab) => tab.place.number), [1, 3, 2]);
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

const write = (change) => () => change;

test("closing asks only about the tabs with something written", () => {
  const body = (text) => (now) => ({ body: { ...now.body, text } });
  const tabs = edited(edited(three(), 2, body("{}")), 3, write({ address: "http://a" }));
  assert.deepEqual(unsaved(tabs, [1]), []);
  assert.deepEqual(unsaved(tabs, [1, 2, 3]).map((tab) => tab.id), [2, 3]);
  assert.deepEqual(unsaved(edited(tabs, 2, body("")), [2]), [], "emptied again");
  assert.deepEqual(unsaved(edited(three(), 1, write({ method: "POST" })), [1]), [], "a method alone is nothing written");
  const header = edited(three(), 1, (now) => withHeader(now, now.nextRow, { name: "X-A" }));
  assert.equal(unsaved(header, [1]).length, 1);
  assert.equal(unsaved(edited(header, 1, (now) => withHeader(now, 1, { name: "" })), [1]).length, 0, "a row with nothing in it");
  const off = edited(three(), 1, (now) => withParameter(withParameter(now, 1, { name: "a" }), 1, { enabled: false }));
  assert.equal(off.tabs[0].address, "");
  assert.equal(unsaved(off, [1]).length, 1, "only a parameter that is turned off");
});

test("a header is added, changed and taken out by its row", () => {
  let [now] = opened(NO_TABS).tabs;
  const apply = (change) => (now = { ...now, ...change });
  apply(withHeader(now, now.nextRow, { name: "A" }));
  apply(withHeader(now, now.nextRow, { name: "A" }));
  apply(withHeader(now, 1, { value: "1" }));
  apply(withHeader(now, 2, { enabled: false }));
  assert.deepEqual(now.headers, [
    { id: 1, name: "A", value: "1", enabled: true, description: null },
    { id: 2, name: "A", value: "", enabled: false, description: null },
  ]);
  apply(withoutHeader(now, 1));
  apply(withHeader(now, now.nextRow, { name: "B" }));
  assert.deepEqual(now.headers.map((row) => row.id), [2, 3], "a row's id is never used twice");
});

test("the core is asked to send what is in sight, and nothing that is no longer there", () => {
  const [blank] = opened(NO_TABS).tabs;
  const now = {
    ...blank,
    method: "POST",
    address: "http://a/{id}/{new}?b=1",
    path: { id: "7", gone: "{{x}}" },
    headers: [{ id: 1, name: "A", value: "1", enabled: false }],
    body: { ...blank.body, kind: "xml", text: "<a/>" },
  };
  assert.deepEqual(draftItem(now), {
    method: "POST",
    address: "http://a/{id}/{new}?b=1",
    path: { id: "7", new: "" },
    headers: [{ name: "A", value: "1", enabled: false }],
    auth: null,
    body: { type: "text", kind: "xml", text: "<a/>", variables: true },
    how: { followRedirects: null, maxRedirects: null, httpVersion: null, sendCookies: null, acceptCookies: null },
    times: { connect: null, whole: null },
    folder: null,
    saved: null,
    environment: null,
  });
  assert.equal(draftItem(now, "prod").environment, "prod");
  const none = { ...now, body: { ...now.body, kind: "none" } };
  assert.deepEqual(draftItem(none).body, { type: "none" });
  assert.ok(hasBody(now.body) && !hasBody(none.body) && !hasBody(blank.body));
});
