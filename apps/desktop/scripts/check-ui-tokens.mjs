// Fails the build when a color, size, radius, shadow, z-index or duration is written outside
// the two token blocks of `src/styles.css` (`:root` and `:root[data-theme="dark"]`), as
// docs/ui-guidelines.md asks. Adapted from SpelaionDB's check, stricter: SpelaionDB keeps a
// baseline of old exceptions and lets lengths through; this app starts with none and allows no
// literal length either (only 0, percentages, `fr` and the viewport's units, which are layout).
// A token that is a duration must also be 0s with reduced motion: every transition takes its time
// from one, so a new transition needs nothing more to be off for who asks for that.
// It also reads the components: no color or length in a string, no number for an icon's size,
// and no literal in an inline `style`.
import { readdirSync, readFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import postcss from "postcss";
import ts from "typescript";

export const TOKEN_BLOCKS = [":root", ':root[data-theme="dark"]'];

// CSS Color's named and system colors. `transparent` and `currentColor` inherit or remove
// paint, so they need no token.
const namedColors = new Set(`
  aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown burlywood
  cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan darkblue darkcyan darkgoldenrod
  darkgray darkgreen darkgrey darkkhaki darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon
  darkseagreen darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue dimgray
  dimgrey dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray
  green greenyellow grey honeydew hotpink indianred indigo ivory khaki lavender lavenderblush lawngreen
  lemonchiffon lightblue lightcoral lightcyan lightgoldenrodyellow lightgray lightgreen lightgrey lightpink
  lightsalmon lightseagreen lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime
  limegreen linen magenta maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen
  mediumslateblue mediumspringgreen mediumturquoise mediumvioletred midnightblue mintcream mistyrose
  moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid palegoldenrod palegreen
  paleturquoise palevioletred papayawhip peachpuff peru pink plum powderblue purple rebeccapurple red
  rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue slateblue
  slategray slategrey snow springgreen steelblue tan teal thistle tomato turquoise violet wheat white
  whitesmoke yellow yellowgreen accentcolor accentcolortext activetext buttonborder buttonface buttontext
  canvas canvastext field fieldtext graytext highlight highlighttext linktext mark marktext selecteditem
  selecteditemtext visitedtext
`.trim().split(/\s+/));

const explicitColor = /#[\da-f]{3,8}\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color|color-mix|device-cmyk)\(/i;
/** A length that is not layout: absolute or relative to a font. */
const length = /(?<![\w-])[+-]?(?:\d+(?:\.\d+)?|\.\d+)(?:px|cm|mm|q|in|pc|pt|em|rem|ex|rex|ch|rch|cap|rcap|ic|ric|lh|rlh)(?![\w-])/i;
const duration = /(?<![\w-])[+-]?(?:\d+(?:\.\d+)?|\.\d+)m?s(?![\w-])/i;
/** A number with no unit. */
const number = /(?<![\w-])[+-]?(?:\d+(?:\.\d+)?|\.\d+)(?![\w-])/;
const zero = /^[+-]?0(?:\.0+)?$/;
const zeroTime = /^0m?s$/i;
const cssWideKeywords = /^(?:inherit|initial|revert|revert-layer|unset|none|normal)$/i;
const allowedWeight = /^(?:400|600)$/;

function unquoted(value) {
  // A quoted string or a URL may contain a hash or a word without painting it.
  return value.replace(/"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'/g, " ").replace(/\burl\((?:\\.|[^)\\])*\)/gi, " ");
}

function hasColor(prop, value) {
  const acceptsNamedColor =
    /color|^--|^(?:background|border|outline|fill|stroke|(?:box|text)-shadow|filter|text-decoration|column-rule|caret|accent)(?:-|$)/.test(prop);
  return explicitColor.test(value) ||
    (acceptsNamedColor && (value.match(/[-a-z][\w-]*/gi) ?? []).some((word) => namedColors.has(word.toLowerCase())));
}

/** The rules a declaration breaks, outside the token blocks. */
export function rulesFor(prop, rawValue) {
  const value = unquoted(rawValue).trim();
  if (cssWideKeywords.test(value)) return [];
  const rules = [];
  if (hasColor(prop, value)) rules.push("color");
  const radius = /^border(?:-[a-z]+)*-radius$/.test(prop);
  const shadow = /^(?:box|text)-shadow$/.test(prop);
  if (radius) {
    if (!zero.test(value) && (number.test(value) || length.test(value))) rules.push("radius");
  } else if (shadow || /\bdrop-shadow\(/i.test(value)) {
    if (number.test(value) || length.test(value)) rules.push("shadow");
  } else if (length.test(value) ||
      ((prop === "font-size" || prop === "line-height") && number.test(value) && !zero.test(value))) {
    rules.push("size");
  }
  if (prop === "z-index" && number.test(value)) rules.push("z-index");
  if (/^(?:transition|animation)/.test(prop) && duration.test(value)) rules.push("duration");
  // A property of one's own that holds a time would take it past the rule above.
  if (prop.startsWith("--") && duration.test(value) && !zeroTime.test(value)) rules.push("duration");
  if (prop === "font-weight" && !allowedWeight.test(value)) rules.push("font weight");
  return rules;
}

/** The tokens that reduced motion turns off, in a `:root` that wins over theirs: one after it. */
function stillTokens(css) {
  const tokens = css.nodes.findIndex((node) => node.type === "rule" && node.selector === ":root");
  const still = new Set();
  for (const media of css.nodes.slice(tokens + 1)) {
    if (media.type !== "atrule" || media.name !== "media" || !/^\(\s*prefers-reduced-motion\s*:\s*reduce\s*\)$/i.test(media.params)) continue;
    for (const rule of media.nodes) {
      if (rule.type !== "rule" || rule.selector !== ":root") continue;
      for (const decl of rule.nodes) if (decl.type === "decl" && zeroTime.test(decl.value.trim())) still.add(decl.prop);
    }
  }
  return still;
}

export function cssViolations(css) {
  const tokenBlocks = new Set(
    TOKEN_BLOCKS.map((selector) => {
      const rule = css.nodes.find((node) => node.type === "rule" && node.selector === selector);
      if (!rule) throw new Error(`Missing token block: ${selector}`);
      return rule;
    }),
  );
  const still = stillTokens(css);
  const found = [];
  css.walkDecls((decl) => {
    const prop = decl.prop.toLowerCase();
    // Inside a token block, a custom property is a token: that is where the values live.
    const token = tokenBlocks.has(decl.parent) && prop.startsWith("--");
    const rules = token ? [] : rulesFor(prop, decl.value);
    // The dark block is more specific than the one for reduced motion: a duration there would win.
    if (token && duration.test(unquoted(decl.value)) && !(decl.parent.selector === ":root" && still.has(decl.prop))) {
      rules.push("not 0s with reduced motion");
    }
    // The one allowed !important: the hidden attribute hides an element whatever display its
    // classes give it, as the browser's own rule would without author styles.
    const hiddenReset = decl.parent.selector === "[hidden]" && prop === "display" && decl.value.trim() === "none";
    if (decl.important && !hiddenReset) rules.push("!important");
    for (const rule of rules) {
      found.push({ line: decl.source.start.line, text: `${decl.parent.selector ?? "@"} { ${prop}: ${decl.value} } (${rule})` });
    }
  });
  return found;
}

const SIZE_PROPS = new Set(["size", "width", "height", "strokeWidth", "fontSize", "absoluteStrokeWidth"]);

/** Colors and lengths written in a component, a number given as an icon's or an element's
 *  size, and any literal in an inline `style` other than a token (`var(--x)`). */
export function codeViolations(file, code) {
  const source = ts.createSourceFile(file, code, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const found = [];
  const report = (node, text) =>
    found.push({ line: source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1, text });
  function insideStyle(node) {
    for (let parent = node.parent; parent; parent = parent.parent) {
      if (ts.isJsxAttribute(parent)) return parent.name.getText(source) === "style";
    }
    return false;
  }
  function visit(node) {
    if (ts.isStringLiteralLike(node) && !ts.isImportDeclaration(node.parent) && !ts.isLiteralTypeNode(node.parent)) {
      const value = unquoted(`(${node.text})`);
      if (explicitColor.test(value)) report(node, `"${node.text}" (color)`);
      else if (length.test(value)) report(node, `"${node.text}" (size)`);
      else if (insideStyle(node) && !/^var\(--[\w-]+\)$/.test(node.text.trim())) report(node, `"${node.text}" (style)`);
    }
    if (ts.isNumericLiteral(node)) {
      if (insideStyle(node)) report(node, `${node.text} (style)`);
      const attribute = ts.isJsxExpression(node.parent) && ts.isJsxAttribute(node.parent.parent) ? node.parent.parent : null;
      if (attribute && SIZE_PROPS.has(attribute.name.getText(source))) report(node, `${attribute.name.getText(source)}={${node.text}} (size)`);
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  return found;
}

function sourceFiles(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return entry.name === "locales" ? [] : sourceFiles(path);
    return /\.(?:ts|tsx)$/.test(entry.name) && entry.name !== "bindings.ts" ? [path] : [];
  });
}

function main() {
  const src = resolve(import.meta.dirname, "../src");
  const css = postcss.parse(readFileSync(join(src, "styles.css"), "utf8"), { from: "src/styles.css" });
  const problems = cssViolations(css).map(({ line, text }) => `src/styles.css:${line}: ${text}`);
  for (const path of sourceFiles(src)) {
    const file = relative(src, path).replaceAll("\\", "/");
    for (const { line, text } of codeViolations(file, readFileSync(path, "utf8"))) problems.push(`src/${file}:${line}: ${text}`);
  }
  if (problems.length > 0) {
    console.error(`Use the tokens of styles.css (docs/ui-guidelines.md); a missing one is added to both blocks:\n${problems.join("\n")}`);
    process.exitCode = 1;
  } else {
    console.log("UI tokens: no literal outside the token blocks.");
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
