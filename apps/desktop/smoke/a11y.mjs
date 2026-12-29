// What a screen must keep for people who use a screen reader or need contrast, read
// from the page so that it runs with either driver: every control a person can reach has a
// name, which has what is written on it, and every text reaches WCAG's contrast on what it is drawn
// on (4.5:1, 3:1 when large), also what a field says while it is empty; a field's border reaches
// 3:1. Focus rings and the order of the keyboard are checked in a step of their own (`run.mjs`).

/** Runs in the page: what is wrong on the screen in front, as sentences. In an open modal only
 *  the dialog counts, as the rest cannot be reached. Written as a function, not a string, so
 *  its regular expressions keep their backslashes. */
function problemsInPage() {
  const problems = [];
  const modal = document.querySelector("dialog[open]");
  const shown = (e) => {
    if (e.closest('[hidden], [aria-hidden="true"], dialog:not([open])')) return false;
    if (modal && !modal.contains(e)) return false;
    const r = e.getBoundingClientRect();
    if (r.width === 0 || r.height === 0) return false;
    const s = getComputedStyle(e);
    return s.visibility !== "hidden" && s.display !== "none";
  };
  const textOf = (e) => (e?.textContent ?? "").replace(/\s+/g, " ").trim();
  const nameOf = (e) => {
    const by = e.getAttribute("aria-labelledby");
    if (by) {
      const t = by.split(/\s+/).map((id) => textOf(document.getElementById(id))).join(" ").trim();
      if (t) return t;
    }
    const label = e.getAttribute("aria-label");
    if (label && label.trim()) return label.trim();
    if (e.matches("input, select, textarea")) {
      if (e.id) {
        const l = document.querySelector(`label[for="${CSS.escape(e.id)}"]`);
        if (textOf(l)) return textOf(l);
      }
      const wrap = e.closest("label");
      if (textOf(wrap)) return textOf(wrap);
      if (e.getAttribute("placeholder")) return e.getAttribute("placeholder");
    } else if (textOf(e)) return textOf(e);
    const img = e.querySelector('img[alt]:not([alt=""])');
    if (img) return img.alt;
    return (e.getAttribute("title") ?? "").trim();
  };
  const plain = (text) => text.toLocaleLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();
  /** Each text that is written in an element: a badge beside a name is another one. */
  const textsShown = (e) => {
    const walker = document.createTreeWalker(e, NodeFilter.SHOW_TEXT);
    const pieces = [];
    for (let t = walker.nextNode(); t; t = walker.nextNode()) if (shown(t.parentElement)) pieces.push(t.textContent.trim());
    return pieces.filter((piece) => plain(piece) !== "");
  };
  const describe = (e) =>
    `<${e.tagName.toLowerCase()}${typeof e.className === "string" && e.className ? ` class="${e.className}"` : ""}${e.getAttribute("role") ? ` role="${e.getAttribute("role")}"` : ""}>`;
  const controls = [
    "button", "a[href]", "input:not([type=hidden])", "select", "textarea", "dialog[open]",
    ...["button", "link", "tab", "treeitem", "menuitem", "menuitemcheckbox", "menuitemradio", "checkbox", "radio", "switch",
      "textbox", "combobox", "searchbox", "slider", "spinbutton", "tree", "tablist", "listbox", "dialog", "img"].map((r) => `[role=${r}]`),
  ].join(", ");
  for (const e of document.querySelectorAll(controls)) {
    if (!e.matches("dialog[open]") && !shown(e)) continue;
    const name = nameOf(e);
    if (!name) problems.push(`no name: ${describe(e)}`);
    // Who speaks to the computer says what they see (WCAG 2.5.3).
    for (const text of e.matches("button[aria-label]") ? textsShown(e) : []) {
      if (!plain(name).includes(plain(text))) problems.push(`"${text}" is not in the name "${name}": ${describe(e)}`);
    }
  }
  const parse = (c) => {
    const m = c.match(/rgba?\(([^)]+)\)/);
    if (!m) return null;
    const p = m[1].split(/[\s,/]+/).filter(Boolean).map(Number);
    return { r: p[0], g: p[1], b: p[2], a: p.length > 3 ? p[3] : 1 };
  };
  const over = (top, under) => ({
    r: top.r * top.a + under.r * (1 - top.a),
    g: top.g * top.a + under.g * (1 - top.a),
    b: top.b * top.a + under.b * (1 - top.a),
    a: 1,
  });
  const lum = ({ r, g, b }) => {
    const f = (v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
  };
  // What a text is drawn on: the backgrounds under it, composed; unknown over an image.
  const background = (el) => {
    const layers = [];
    for (let e = el; e; e = e.parentElement) {
      const s = getComputedStyle(e);
      if (s.backgroundImage !== "none") return null;
      const c = parse(s.backgroundColor);
      if (c && c.a > 0) {
        layers.push(c);
        if (c.a >= 1) break;
      }
    }
    let base = { r: 255, g: 255, b: 255, a: 1 };
    for (const l of layers.reverse()) base = over(l, base);
    return base;
  };
  const contrast = (fg, bg) => {
    const [a, b] = [lum(over(fg, bg)), lum(bg)];
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  };
  for (const e of document.querySelectorAll("input:not([type=hidden]):not([type=checkbox]):not([type=radio]), select, textarea")) {
    if (!shown(e) || e.disabled) continue;
    const own = background(e);
    const hint = parse(getComputedStyle(e, "::placeholder").color);
    if (e.placeholder && !e.value && own && hint && contrast(hint, own) < 4.495) {
      problems.push(`contrast ${contrast(hint, own).toFixed(2)}:1 (needs 4.5): what it says while empty, "${e.placeholder}" ${describe(e)}`);
    }
    // One with no border is a cell of a table, or has it around with something else.
    const s = getComputedStyle(e);
    const line = parse(s.borderTopColor);
    const around = background(e.parentElement);
    if (parseFloat(s.borderTopWidth) > 0 && line && around && contrast(line, around) < 2.995) {
      problems.push(`contrast ${contrast(line, around).toFixed(2)}:1 (needs 3): the border of ${describe(e)}`);
    }
  }
  const seen = new Set();
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let t = walker.nextNode(); t; t = walker.nextNode()) {
    const el = t.parentElement;
    if (!el || seen.has(el) || !t.textContent.trim()) continue;
    seen.add(el);
    // A terminal draws with its own scheme, and what is disabled is exempt.
    if (el.closest('.xterm, option, :disabled, [aria-disabled="true"]') || !shown(el)) continue;
    const s = getComputedStyle(el);
    if (Number(s.opacity) === 0) continue;
    const fg = parse(s.color);
    const bg = background(el);
    if (!fg || !bg) continue;
    const ratio = contrast(fg, bg);
    const size = parseFloat(s.fontSize);
    const need = size >= 24 || (Number(s.fontWeight) >= 700 && size >= 18.66) ? 3 : 4.5;
    if (!(ratio >= need - 0.005)) {
      problems.push(`contrast ${ratio.toFixed(2)}:1 (needs ${need}): "${t.textContent.trim().slice(0, 40)}" ${describe(el)}`);
    }
  }
  return problems;
}

/** An expression for a driver's `evaluate`. */
export const A11Y_PROBLEMS = `(${problemsInPage.toString()})()`;

/** Runs in the page: what has the focus, and what is wrong with how it shows it. */
function focusInPage() {
  const e = document.activeElement;
  if (!e || e === document.body) return { at: null, says: "nothing", problem: null };
  // Each place has a mark, to know when the walk is back at one.
  globalThis.__places ??= new Map();
  if (!globalThis.__places.has(e)) globalThis.__places.set(e, globalThis.__places.size);
  const says = `<${e.localName} class="${e.className}"> "${(e.getAttribute("aria-label") ?? e.textContent).trim().slice(0, 40)}"`;
  // A field may have its ring around it, and a line that is dragged is drawn whole.
  const around = [e, e.parentElement, e.parentElement?.parentElement].filter(Boolean);
  const hasRing = e.matches(".splitter, .cm-content") || around.some((one) => getComputedStyle(one).outlineStyle !== "none" && parseFloat(getComputedStyle(one).outlineWidth) >= 2);
  const r = e.getBoundingClientRect();
  const within = (value, most) => Math.min(Math.max(value, 0), most - 1);
  const over = document.elementFromPoint(within(r.left + r.width / 2, innerWidth), within(r.top + r.height / 2, innerHeight));
  const isInSight = r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth && over !== null && (e.contains(over) || over.contains(e));
  return { at: globalThis.__places.get(e), says, problem: !hasRing ? `nothing shows the focus in ${says}` : !isInSight ? `the focus is out of sight in ${says}` : null };
}
export const FOCUS_NOW = `(${focusInPage})()`;
