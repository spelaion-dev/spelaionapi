// Fails the build when a text of the interface is missing in English or in Spanish (PLAT-3):
// both locales have the same namespaces, the same keys and the same `{{placeholders}}`, no text
// is empty, and every literal key the code asks for (`t("a.b")`, `t("ns:a.b")`) exists.
// Taken from SpelaionDB's check.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { pathToFileURL } from "node:url";

export const LOCALES = ["en", "es"];

/** `{ a: { b: "x" } }` → `{ "a.b": "x" }`; anything but text or a nested object is refused. */
export function flatten(value, prefix = "", output = {}) {
  for (const [key, entry] of Object.entries(value)) {
    const path = prefix ? `${prefix}.${key}` : key;
    if (typeof entry === "string") output[path] = entry;
    else if (entry && typeof entry === "object" && !Array.isArray(entry)) flatten(entry, path, output);
    else throw new Error(`Invalid translation: ${path}`);
  }
  return output;
}

export function placeholders(text) {
  return [...new Set([...text.matchAll(/{{\s*([^{},\s]+)(?:\s*,[^}]*)?\s*}}/g)].map((m) => m[1]))].sort();
}

/** Compares the locales, `{ en: { shell: {...} }, es: { shell: {...} } }`: what differs. */
export function localeProblems(locales) {
  const problems = [];
  const [source, ...others] = LOCALES;
  const namespaces = Object.keys(locales[source] ?? {}).sort();
  for (const other of others) {
    const theirs = Object.keys(locales[other] ?? {}).sort();
    for (const ns of namespaces) if (!theirs.includes(ns)) problems.push(`${other}: missing namespace ${ns}`);
    for (const ns of theirs) if (!namespaces.includes(ns)) problems.push(`${source}: missing namespace ${ns}`);
  }
  for (const ns of namespaces) {
    const tables = Object.fromEntries(LOCALES.map((locale) => [locale, flatten(locales[locale]?.[ns] ?? {})]));
    const keys = [...new Set(LOCALES.flatMap((locale) => Object.keys(tables[locale])))].sort();
    for (const key of keys) {
      for (const locale of LOCALES) {
        const text = tables[locale][key];
        if (text === undefined) problems.push(`${locale}: missing ${ns}:${key}`);
        else if (text.trim() === "") problems.push(`${locale}: empty ${ns}:${key}`);
      }
      const expected = tables[source][key];
      for (const other of others) {
        const text = tables[other][key];
        if (expected !== undefined && text !== undefined &&
            JSON.stringify(placeholders(expected)) !== JSON.stringify(placeholders(text))) {
          problems.push(`${other}: placeholders differ from ${source} in ${ns}:${key}`);
        }
      }
    }
  }
  return problems;
}

/** The words that a thing is not called by in a language, and the one that it is. */
const ONE_WORD = { es: [[/\bficheros?\b/iu, "archivo"]] };

/** Where a text calls a thing by a word that is not its own. */
export function wordProblems(locales) {
  return Object.entries(ONE_WORD).flatMap(([locale, words]) =>
    Object.entries(locales[locale] ?? {}).flatMap(([ns, table]) =>
      Object.entries(flatten(table)).flatMap(([key, text]) =>
        words.filter(([wrong]) => wrong.test(text)).map(([wrong, word]) => `${locale}: ${ns}:${key} says "${text.match(wrong)[0]}", and here it is "${word}"`),
      ),
    ),
  );
}

/** The literal keys a source file asks for that the English locale lacks. A file's namespaces
 *  are the ones its `useTranslation(...)` names; keys built at run time are not checked. */
export function missingKeys(code, locale) {
  const namespaces = [...code.matchAll(/(?:useTranslation\(|TFunction<)\s*(\[[^\]]*\]|"[^"]+")/g)].flatMap((m) =>
    [...m[1].matchAll(/"([^"]+)"/g)].map((n) => n[1]),
  );
  const tables = Object.fromEntries(Object.entries(locale).map(([ns, table]) => [ns, flatten(table)]));
  // A key may name a group of texts, taken whole (`returnObjects`).
  const exists = (ns, key) => key in (tables[ns] ?? {}) || Object.keys(tables[ns] ?? {}).some((other) => other.startsWith(`${key}.`));
  const missing = [];
  for (const [, key] of code.matchAll(/\bt\(\s*"([A-Za-z0-9_.:]+)"/g)) {
    const [ns, path] = key.includes(":") ? key.split(":") : [null, key];
    const found = ns ? exists(ns, path) : namespaces.some((n) => exists(n, path));
    if (!found) missing.push(key);
  }
  return missing;
}

function sources(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return name === "locales" ? [] : sources(path);
    return /\.(tsx|ts)$/.test(name) && name !== "bindings.ts" ? [path] : [];
  });
}

function main() {
  const src = resolve(import.meta.dirname, "../src");
  const read = (locale) => {
    const dir = join(src, "locales", locale);
    const files = readdirSync(dir).filter((name) => name.endsWith(".json"));
    return Object.fromEntries(files.map((f) => [f.replace(/\.json$/, ""), JSON.parse(readFileSync(join(dir, f), "utf8"))]));
  };
  const locales = Object.fromEntries(LOCALES.map((locale) => [locale, read(locale)]));
  const problems = [...localeProblems(locales), ...wordProblems(locales)];
  for (const file of sources(src)) {
    for (const key of missingKeys(readFileSync(file, "utf8"), locales.en)) {
      problems.push(`${relative(src, file).replaceAll("\\", "/")}: asks for ${key}, which en lacks`);
    }
  }
  if (problems.length > 0) {
    console.error(`The translations are not right (every text needs English and Spanish, and each thing has one word):\n${problems.join("\n")}`);
    process.exitCode = 1;
  } else {
    console.log(`Translations: ${LOCALES.join(" and ")} have the same texts.`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
