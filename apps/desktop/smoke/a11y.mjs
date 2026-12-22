// What a screen must keep for people who use a screen reader or need contrast, read
// from the page so that it runs with either driver: every control a person can reach has a
// name, and every text reaches WCAG's contrast on what it is drawn on (4.5:1, 3:1 when large).
// It does not check focus rings nor the order of the keyboard.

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
  const describe = (e) =>
    `<${e.tagName.toLowerCase()}${typeof e.className === "string" && e.className ? ` class="${e.className}"` : ""}${e.getAttribute("role") ? ` role="${e.getAttribute("role")}"` : ""}>`;
  const controls = [
    "button", "a[href]", "input:not([type=hidden])", "select", "textarea", "dialog[open]",
    ...["button", "link", "tab", "treeitem", "menuitem", "menuitemcheckbox", "menuitemradio", "checkbox", "radio", "switch",
      "textbox", "combobox", "searchbox", "slider", "spinbutton", "tree", "tablist", "listbox", "dialog", "img"].map((r) => `[role=${r}]`),
  ].join(", ");
  for (const e of document.querySelectorAll(controls)) {
    if (!e.matches("dialog[open]") && !shown(e)) continue;
    if (!nameOf(e)) problems.push(`no name: ${describe(e)}`);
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
    const a = lum(over(fg, bg));
    const b = lum(bg);
    const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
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
