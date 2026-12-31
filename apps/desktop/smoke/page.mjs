// What the smoke test does in the page, on top of a driver (`drivers.mjs`): find
// things the way a person does (a button by its text, a field by its label), and wait for what the app shows. Every wait has a deadline and says what it waited
// for when it fails.
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { A11Y_PROBLEMS, FOCUS_NOW } from "./a11y.mjs";

const WAIT_MS = 30_000;
/** How long a screen may take to be right: what is still wrong then is wrong. */
const STEADY_MS = 3_000;
const js = (value) => JSON.stringify(value);

export class Page {
  constructor(driver, log, artifacts) {
    this.driver = driver;
    this.log = log;
    this.artifacts = artifacts;
    this.marks = 0;
  }

  /** Waits until `expression` is truthy, and returns its value (`true` for an element). */
  async waitFor(what, expression, ms = WAIT_MS) {
    const deadline = Date.now() + ms;
    let last;
    while (Date.now() < deadline) {
      try {
        const value = await this.driver.evaluate(`((found) => (found instanceof Element ? true : found || null))(${expression})`);
        if (value) return value;
      } catch (error) {
        last = error;
      }
      await sleep(200);
    }
    throw new Error(`timed out waiting for ${what}${last ? ` (${last.message})` : ""}`);
  }

  /** Marks the element `finder` (an expression) finds, and returns a selector for it. */
  async mark(what, finder) {
    const mark = `m${++this.marks}`;
    const found = await this.waitFor(
      what,
      `(() => { const e = ${finder}; if (!e) return false; e.setAttribute('data-smoke', ${js(mark)}); return true; })()`,
    );
    if (!found) throw new Error(`no ${what}`);
    return `[data-smoke="${mark}"]`;
  }

  /** Fails when a control on the screen in front has no name or a text lacks contrast
   *  (`a11y.mjs`); `screen` says which in the failure. It looks again before it fails: the page
   *  may draw a change after the wait for its transitions, and start another one. A problem of
   *  the screen itself is still there at the end. */
  async accessible(screen, ms = STEADY_MS) {
    const deadline = Date.now() + ms;
    for (;;) {
      await this.settled();
      const problems = await this.driver.evaluate(A11Y_PROBLEMS);
      if (problems.length === 0) break;
      if (Date.now() >= deadline) throw new Error(`${screen}: ${problems.length} accessibility problems:\n  ${problems.join("\n  ")}`);
      await sleep(100);
    }
    this.log(`${screen}: every control has a name, every text its contrast`);
  }

  /** Goes through the screen in front with Tab until it is back where it started, or in the editor,
   *  which keeps Tab: every place shows that it has the focus, and is in sight. Returns how many
   *  there were. */
  async walk(screen) {
    await this.driver.evaluate("delete globalThis.__places");
    const seen = new Set();
    for (let presses = 0; presses < 200; presses++) {
      const { at, says, problem } = await this.driver.evaluate(FOCUS_NOW);
      if (problem !== null) throw new Error(`${screen}: ${problem}`);
      if (at !== null && seen.has(at)) break;
      if (at !== null) seen.add(at);
      if (says.includes("cm-content")) break;
      await this.press("Tab");
    }
    this.log(`${screen}: Tab goes through ${seen.size} places, each in sight and with its ring`);
    return seen.size;
  }

  /** Waits for the focus to be in what `expression` says of `e`, which has it. */
  waitForFocus(what, expression) {
    return this.waitFor(`the focus in ${what}`, `((e) => e !== null && e !== document.body && (${expression}))(document.activeElement)`);
  }

  /** Waits for the transitions under way, and for the ones that take their place: half way
   *  through one, a color is neither the old one nor the new, and its contrast says nothing.
   *  Other animations are not waited for: the editor's cursor blinks once without the focus and
   *  for ever with it, so a wait that starts before the focus comes back would never end. */
  async settled() {
    await this.driver.evaluate(
      `(async () => {
         const running = () => document.getAnimations().filter((a) => a instanceof CSSTransition);
         for (let found = running(); found.length > 0; found = running()) {
           await Promise.all(found.map((a) => a.finished.catch(() => {})));
         }
         return true;
       })()`,
    );
  }

  async shot(name) {
    await this.settled();
    const file = join(this.artifacts, `${name}.png`);
    await this.driver.screenshot(file);
    this.log(`screenshot ${file}`);
  }

  /** Clicks a button by its text: in the open dialog if there is one, else anywhere. With
   *  `label`, by its accessible name (an icon button). */
  async clickButton(text, { label = false } = {}) {
    const selector = await this.mark(
      `the button "${text}"`,
      `[...(document.querySelector('dialog[open]') ?? document).querySelectorAll('button')]
         .find((b) => !b.disabled && b.ariaDisabled !== "true" && (${label} ? b.getAttribute('aria-label') === ${js(text)} : b.textContent.trim() === ${js(text)}))`,
    );
    await this.driver.evaluate(`document.querySelector(${js(selector)}).click()`);
    this.log(`clicked "${text}"`);
  }

  /** The field of the open dialog whose label is `label`. */
  field(label) {
    return this.mark(
      `the field "${label}"`,
      `(() => { const l = [...document.querySelectorAll('dialog[open] label')].find((l) => l.textContent.trim() === ${js(label)});
               return l && document.getElementById(l.htmlFor); })()`,
    );
  }

  /** Types `text` into the field labelled `label`, after emptying it. */
  async fill(label, text) {
    const selector = await this.field(label);
    await this.empty(selector);
    // WebDriver does not type nothing.
    if (text !== "") await this.driver.typeInto(selector, text);
  }

  /** Chooses `value` in the select labelled `label`. */
  async select(label, value) {
    const selector = await this.field(label);
    await this.driver.evaluate(
      `(() => { const e = document.querySelector(${js(selector)});
                Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(e, ${js(value)});
                e.dispatchEvent(new Event('change', { bubbles: true })); })()`,
    );
  }

  /** Waits for a dialog whose text starts with or holds `text`, and returns its text. */
  waitForDialog(text) {
    return this.waitFor(
      `a dialog saying "${text}"`,
      `(() => { const t = document.querySelector('dialog[open]')?.innerText ?? ''; return t.includes(${js(text)}) && t; })()`,
    );
  }

  /** Presses a key where the focus is, as a person does. */
  async press(key, modifiers) {
    const selector = await this.mark("what has the focus", "document.activeElement ?? document.body");
    await this.driver.pressKey(selector, key, modifiers);
  }

  /** Types in the editor of the request in front. */
  async write(text) {
    const selector = await this.mark("the editor in front", `document.querySelector('.tab-panel:not([hidden]) .cm-content')`);
    await this.driver.typeInto(selector, text);
  }

  /** What `selector` finds in the request in front. */
  inFront(selector) {
    return this.mark(`${selector} in front`, `document.querySelector(${js(`.tab-panel:not([hidden]) ${selector}`)})`);
  }

  /** Chooses `value` in the group `label` of the request in front. */
  async choose(label, value) {
    const option = await this.inFront(`[role=radiogroup][aria-label=${js(label)}] [data-value=${js(value)}]`);
    await this.driver.evaluate(`document.querySelector(${js(option)}).click()`);
    this.log(`chose "${value}" in "${label}"`);
  }

  /** The rows of the answer in front, as they are shown, once there are any. */
  shownBody() {
    return this.waitFor("the answer's rows", `[...document.querySelectorAll('.tab-panel:not([hidden]) .body-text')].map((row) => row.textContent).join('\\n')`);
  }

  /** Replaces what a field of the request in front says, by its class. It is emptied first:
   *  WebDriver types after what is there, selected or not. With no text it is left empty:
   *  WebDriver refuses to type nothing. */
  async replace(selector, text) {
    const field = await this.inFront(selector);
    await this.empty(field);
    if (text !== "") await this.driver.typeInto(field, text);
    return field;
  }

  /** The same for a field of the window. */
  async replaceIn(selector, text) {
    const field = await this.mark(selector, `document.querySelector(${js(selector)})`);
    await this.empty(field);
    if (text !== "") await this.driver.typeInto(field, text);
  }

  /** Writes `text` in the filter of the tree, and waits until `name` is found: the tree may be about to
   *  be read again, and a key does nothing while there is nothing to open. */
  async filterTree(text, name) {
    await this.replaceIn(".tree-filter-field", text);
    await this.waitFor(`"${name}" found in the tree`, `document.querySelector('.tree-count')?.textContent !== '' && [...document.querySelectorAll('[role=treeitem] .tree-name')].some((one) => one.textContent === ${js(name)})`);
  }

  async empty(selector) {
    await this.driver.evaluate(
      `(() => { const e = document.querySelector(${js(selector)});
                Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e), 'value').set.call(e, '');
                e.dispatchEvent(new Event('input', { bubbles: true })); })()`,
    );
  }

  /** Sends the request in front to `address`, with the keyboard. */
  async sendTo(address) {
    await this.driver.pressKey(await this.replace(".request-address", address), "Enter");
  }

  /** Searches the answer in front: forwards, or backwards with Shift. */
  async searchFor(text, modifiers) {
    await this.driver.pressKey(await this.replace(".body-search-field", text), "Enter", modifiers);
  }

  /** Sends the request in front with Ctrl+Enter, wherever the focus is, and holds the keys down:
   *  a page is told again and again of a key that is held. */
  async sendByCommand() {
    await this.press("Enter", { ctrl: true });
    await this.driver.evaluate(
      `(() => { for (let n = 0; n < 5; n++) document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, repeat: true, bubbles: true, cancelable: true })); })()`,
    );
  }

  /** The answer in front says `status` of itself. */
  waitForAnswer(status) {
    return this.waitFor(`the answer to say "${status}"`, `document.querySelector('.tab-panel:not([hidden]) .answer-status')?.textContent === ${js(status)}`);
  }

  /** The editor in front holds exactly `text`. */
  waitForEditor(text) {
    return this.waitFor(
      `the editor to hold ${text}`,
      `[...document.querySelectorAll('.tab-panel:not([hidden]) .cm-line')].map((l) => l.textContent).join('\\n') === ${js(text)}`,
    );
  }

  /** The open tabs are `names`, in order, the one in front with a star. */
  async waitForTabs(names) {
    return this.waitFor(
      `the tabs ${names.join(", ")}`,
      `JSON.stringify([...document.querySelectorAll('[role=tab][id^=tab-]')].map((t) => t.textContent.trim() + (t.getAttribute('aria-selected') === 'true' ? '*' : ''))) === ${js(JSON.stringify(names))}`,
    );
  }

  /** The rows of the tree of requests are `rows`, in order, those of a folder two spaces in. */
  waitForTree(rows) {
    return this.waitFor(
      `the tree ${rows.join(" / ")}`,
      `JSON.stringify([...document.querySelectorAll('[role=treeitem]')].map((row) => '  '.repeat(row.ariaLevel - 1) + row.querySelector('.tree-name').textContent)) === ${js(JSON.stringify(rows))}`,
    );
  }

  /** The person comes back to the window: it reads the files again. */
  async comeBack() {
    await this.driver.evaluate("window.dispatchEvent(new Event('focus'))");
  }

  waitForNoDialog() {
    return this.waitFor("the dialog closed", "!document.querySelector('dialog[open]')");
  }
}
