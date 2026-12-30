// Builds the app the smoke test drives: a debug build with its page inside and no
// installer, `npx tauri build --debug --no-bundle`. On Windows its windows are never shown and
// WebView2 opens a debugging port (`offscreen.mjs`), through a configuration that only this build
// has.
//
//   npm run smoke:build        (SMOKE_SHOW_WINDOW=1 to watch the test)
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { showsWindow, testWindows } from "./offscreen.mjs";

const desktop = resolve(import.meta.dirname, "..");
let folder = null;
const args = ["tauri", "build", "--debug", "--no-bundle"];
if (process.platform === "win32") {
  const conf = JSON.parse(readFileSync(join(desktop, "src-tauri", "tauri.conf.json"), "utf8"));
  folder = mkdtempSync(join(tmpdir(), "spelaionapi-smoke-build-"));
  const file = join(folder, "smoke.conf.json");
  writeFileSync(file, JSON.stringify({ app: { windows: testWindows(conf.app.windows) } }));
  args.push("--config", file);
  console.log(`the smoke build's windows are ${showsWindow() ? "shown on the screen" : "never shown"}`);
}
const built = spawnSync("npx", args, { cwd: desktop, stdio: "inherit", shell: process.platform === "win32" });
if (folder) rmSync(folder, { recursive: true, force: true });
process.exit(built.status ?? 1);
