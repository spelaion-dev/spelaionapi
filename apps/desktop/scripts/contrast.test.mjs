// The contrast of the compact workspace's colors (docs/ui-guidelines.md, "Verification"), read from the tokens of src/styles.css in both themes: 4.5:1 for text, 3:1 for icons
// and for a line that alone shows a state. A soft color (`rgba`) is laid over the surface it
// sits on before it is measured.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

/** The tokens of a theme's block (`:root {` or `:root[data-theme="dark"] {`). */
function tokens(selector) {
  const start = css.indexOf(`${selector} {`);
  assert.ok(start >= 0, selector);
  const block = css.slice(start, css.indexOf("\n}", start));
  return Object.fromEntries([...block.matchAll(/(--[a-z0-9-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]));
}

const light = tokens(":root");
const dark = { ...light, ...tokens(':root[data-theme="dark"]') };
const THEMES = [
  ["light", light],
  ["dark", dark],
];

/** A token's color as [r, g, b, a], following `var(--x)` to the token it names. */
function color(theme, name) {
  let value = theme[name];
  assert.ok(value !== undefined, `${name} is not a token`);
  for (let hops = 0; value.startsWith("var("); hops++) {
    assert.ok(hops < 5, `${name} refers in a circle`);
    value = theme[value.slice(4, -1).trim()];
  }
  const hex = /^#([\da-f]{6})$/i.exec(value);
  if (hex) {
    const n = Number.parseInt(hex[1], 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255, 1];
  }
  const rgba = /^rgba?\(([^)]+)\)$/.exec(value);
  assert.ok(rgba, `${name} is not a color this test reads: ${value}`);
  const [r, g, b, a = 1] = rgba[1].split(",").map((part) => Number(part.trim()));
  return [r, g, b, a];
}

/** `name` laid over the opaque `surface`. */
function over(theme, name, surface) {
  const [r, g, b, a] = color(theme, name);
  const [sr, sg, sb, sa] = color(theme, surface);
  assert.equal(sa, 1, `${surface} is not opaque`);
  return [r * a + sr * (1 - a), g * a + sg * (1 - a), b * a + sb * (1 - a), 1];
}

function luminance([r, g, b]) {
  const [lr, lg, lb] = [r, g, b].map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * lr + 0.7152 * lg + 0.0722 * lb;
}

function ratio(a, b) {
  const [x, y] = [luminance(a), luminance(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
}

function atLeast(theme, foreground, background, minimum, what) {
  const fg = Array.isArray(foreground) ? foreground : color(theme, foreground);
  const bg = Array.isArray(background) ? background : color(theme, background);
  const measured = ratio(fg, bg);
  assert.ok(measured >= minimum, `${what}: ${measured.toFixed(2)}:1, under ${minimum}:1`);
}

for (const [name, theme] of THEMES) {
  test(`the soft selection keeps its text at 4.5:1 and its icons at 3:1 (${name})`, () => {
    // The surfaces a selected item sits on: the side panel, the activity bar, a dialog (the
    // palette), the window (Settings' sections).
    for (const surface of ["--sidebar", "--activity-bg", "--panel", "--bg"]) {
      const fill = over(theme, "--accent-soft", surface);
      atLeast(theme, "--fg", fill, 4.5, `--fg on the selection over ${surface}`);
      atLeast(theme, "--danger-fg", fill, 4.5, `--danger-fg on the selection over ${surface}`);
      atLeast(theme, "--muted", fill, 3, `a --muted icon on the selection over ${surface}`);
    }
  });

  test(`tabs, the segmented control and the focus read at their contrast (${name})`, () => {
    // A tab without a surface, on the strip; the active one on its chip.
    atLeast(theme, "--muted", "--sidebar", 4.5, "an inactive tab's text on the strip");
    atLeast(theme, "--fg", "--panel", 4.5, "the active tab's text on its chip");
    // A segment not chosen, on the track; the chosen one, on its surface.
    atLeast(theme, "--muted", "--bg", 4.5, "a segment's text on the track");
    atLeast(theme, "--fg", "--panel", 4.5, "the chosen segment's text");
    // The focus outline and the editor's cursor.
    atLeast(theme, "--accent", "--bg", 3, "the focus outline on the window");
    // What is written in the editor, on its surface and on what is selected in it.
    for (const text of ["--fg", "--muted", "--code-name", "--code-string", "--code-literal", "--code-variable", "--danger-fg"]) {
      atLeast(theme, text, "--editor-bg", 4.5, `${text} in the editor`);
    }
    // What a status is, in the answer's bar.
    for (const text of ["--success-fg", "--warning-fg", "--danger-fg"]) atLeast(theme, text, "--panel", 4.5, `${text} as a status`);
    // An environment's type, on its own badge.
    for (const tone of ["success", "info", "warning", "danger"]) atLeast(theme, `--${tone}-fg`, `--${tone}-soft`, 4.5, `a ${tone} badge`);
    atLeast(theme, "--fg", "--bg", 4.5, "a badge of no color");
    // A match in an answer's body, and the line around it.
    atLeast(theme, "--fg", "--warning-soft", 4.5, "a match in a body");
    atLeast(theme, "--accent", "--editor-bg", 3, "the line around a match");
    const selection = over(theme, "--accent-soft", "--panel");
    for (const text of ["--fg", "--code-name", "--code-string", "--code-literal", "--code-variable", "--danger-fg"]) atLeast(theme, text, selection, 4.5, `${text} selected in the editor`);
  });
}

test("a selected row's secondary text is --fg, since --muted falls under 4.5:1 on the soft fill", () => {
  // Should --muted ever reach 4.5:1 on the fill over the side panel, these rules can go.
  for (const [name, theme] of THEMES) {
    const fill = over(theme, "--accent-soft", "--sidebar");
    assert.ok(ratio(color(theme, "--muted"), fill) < 4.5, `${name}: --muted now reads on the selection`);
  }
  for (const selector of [".palette-item-selected .palette-keys"]) {
    const start = css.indexOf(`\n${selector}`);
    assert.ok(start >= 0, `no rule for ${selector}`);
    const body = css.slice(css.indexOf("{", start), css.indexOf("}", start));
    assert.match(body, /color:\s*var\(--fg\)/, selector);
  }
});

test("no selection or active tab is an accent edge", () => {
  for (const gone of ["--shadow-active-tab", "--shadow-active-side", "--shadow-selected-row"]) {
    assert.ok(!css.includes(gone), `${gone} is back`);
  }
});

for (const [name, theme] of THEMES) {
  test(`a dialog's footer and the welcome screen keep their text at 4.5:1 (${name})`, () => {
    // The footer's secondary path is a text button in --accent on the footer's --panel:
    // on --sidebar it would fall under 4.5:1 in the light theme, which is why the footer is --panel.
    atLeast(theme, "--accent", "--panel", 4.5, "a dialog footer's text button");
    atLeast(theme, "--muted", "--panel", 4.5, "a dialog's description");
    // The welcome screen stands on the window: its sentence and its line of keys are --muted.
    atLeast(theme, "--muted", "--bg", 4.5, "the welcome screen's sentence");
    atLeast(theme, "--accent-text", "--accent", 4.5, "the welcome screen's primary action and its keys");
  });
}

test("the dialog footer's text button is --accent on --panel, not on --sidebar", () => {
  const start = css.indexOf("\n.dialog-body .dialog-actions,");
  assert.ok(start >= 0, "no rule for the dialog footer");
  assert.match(css.slice(start, css.indexOf("}", start)), /background:\s*var\(--panel\)/);
});

/** The token a rule gives a property, by the rule's selector as it is written on its line. */
function tokenOf(selector, property) {
  const start = css.indexOf(`\n${selector} {`);
  assert.ok(start >= 0, `no rule for ${selector}`);
  const body = css.slice(css.indexOf("{", start) + 1, css.indexOf("}", start));
  const found = new RegExp(`(?:^|[\\s;])${property}:[^;]*var\\((--[a-z-]+)\\);`).exec(body);
  assert.ok(found, `${selector} gives ${property} no token`);
  return found[1];
}

for (const [name, theme] of THEMES) {
  test(`a field shows where it is at 3:1, and what it says while it is empty at 4.5:1 (${name})`, () => {
    // A field's own surface is the panel's, so on a panel its border is all there is.
    for (const surface of ["--panel", "--sidebar", "--bg"]) atLeast(theme, "--line-field", surface, 3, `--line-field on ${surface}`);
    for (const [field, placeholder] of [
      [".input", ".input::placeholder"],
      [".tree-filter", ".tree-filter-field::placeholder"],
    ]) {
      assert.equal(tokenOf(field, "border"), "--line-field", field);
      atLeast(theme, tokenOf(placeholder, "color"), tokenOf(field, "background"), 4.5, `${placeholder} on its field`);
    }
  });

  test(`what has the focus in a menu is told by a line at 3:1 (${name})`, () => {
    // The fill under the pointer is too soft to be the only thing that says where the focus is.
    atLeast(theme, tokenOf(".menu-item:focus-visible", "outline"), "--panel", 3, "the focus in a menu");
  });
}
