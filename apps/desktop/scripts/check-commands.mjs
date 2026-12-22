// Fails the build when a Tauri command of the app is declared with `#[tauri::command]` (or
// `#[specta::specta]`) instead of the app's `#[command]`: only `#[command]` makes it answer when
// it panics and types it for TypeScript (`src-tauri/src/panics.rs`, `apps/desktop/macros`).
// A `#[command]` without `#[tauri::command]` cannot exist the other way round, so this is the
// one direction to check.
import { readdirSync, readFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { pathToFileURL } from "node:url";

/** The lines of a Rust source that declare a command with Tauri's or specta's attribute. */
export function directCommands(code) {
  const found = [];
  code.split(/\r?\n/).forEach((line, index) => {
    const code = line.replace(/\/\/.*$/, "");
    if (/#\[\s*(?:::)?\s*(?:tauri\s*::\s*command|specta\s*::\s*specta)\b/.test(code)) {
      found.push({ line: index + 1, text: line.trim() });
    }
  });
  return found;
}

function rustFiles(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return rustFiles(path);
    return entry.name.endsWith(".rs") ? [path] : [];
  });
}

function main() {
  const root = resolve(import.meta.dirname, "../src-tauri/src");
  const problems = [];
  for (const path of rustFiles(root)) {
    const file = relative(root, path).replaceAll("\\", "/");
    for (const { line, text } of directCommands(readFileSync(path, "utf8"))) {
      problems.push(`src-tauri/src/${file}:${line}: ${text}`);
    }
  }
  if (problems.length > 0) {
    console.error(`Declare commands with #[command] (spelaionapi_desktop_macros), so they answer when they panic:\n${problems.join("\n")}`);
    process.exitCode = 1;
  } else {
    console.log("Commands: every one is declared with #[command].");
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
