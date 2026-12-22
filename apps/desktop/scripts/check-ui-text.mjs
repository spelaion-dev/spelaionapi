// Fails the build when a component writes a text of the interface itself instead of asking for
// its key (AGENTS.md, PLAT-3): words between JSX tags, a string written as a JSX child
// (`{"Save"}`), or a string literal given to an attribute a person reads or hears (`title`,
// `aria-label`, `placeholder`, `alt`…). Text that is not words (punctuation, numbers) passes.
import { readdirSync, readFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import ts from "typescript";

/** Attributes whose value is read or announced to the person. */
export const READ_ATTRIBUTES = new Set([
  "title", "alt", "placeholder", "label",
  "aria-label", "aria-description", "aria-roledescription", "aria-valuetext", "aria-placeholder",
]);

const words = /\p{L}/u;

/** The texts written in a component's source, each with its line. */
export function writtenTexts(file, code) {
  const source = ts.createSourceFile(file, code, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const found = [];
  const report = (node, text) =>
    found.push({ line: source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1, text: text.trim() });
  function visit(node) {
    if (ts.isJsxText(node) && words.test(node.text)) report(node, node.text);
    if (ts.isJsxExpression(node) && node.expression && ts.isStringLiteralLike(node.expression) &&
        (ts.isJsxElement(node.parent) || ts.isJsxFragment(node.parent)) && words.test(node.expression.text)) {
      report(node, node.expression.text);
    }
    if (ts.isJsxAttribute(node) && READ_ATTRIBUTES.has(node.name.getText(source)) && node.initializer) {
      const value = ts.isStringLiteral(node.initializer)
        ? node.initializer
        : ts.isJsxExpression(node.initializer) && node.initializer.expression &&
            ts.isStringLiteralLike(node.initializer.expression)
          ? node.initializer.expression
          : null;
      if (value && words.test(value.text)) report(node, `${node.name.getText(source)}="${value.text}"`);
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  return found;
}

function components(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return components(path);
    return entry.name.endsWith(".tsx") ? [path] : [];
  });
}

function main() {
  const src = resolve(import.meta.dirname, "../src");
  const problems = components(src).flatMap((path) => {
    const file = relative(src, path).replaceAll("\\", "/");
    return writtenTexts(file, readFileSync(path, "utf8")).map(({ line, text }) => `src/${file}:${line}: ${text}`);
  });
  if (problems.length > 0) {
    console.error(`Texts written in a component (give each a key in locales/en and locales/es):\n${problems.join("\n")}`);
    process.exitCode = 1;
  } else {
    console.log("Interface texts: every one comes from a translation key.");
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
