// Builds the app the smoke test drives: a debug build with its page inside and no
// installer, `npx tauri build --debug --no-bundle`. On Windows the main window also gets
// WebView2's debugging port in its own configuration (`additionalBrowserArgs`, with Tauri's
// default switches kept): the runners' WebView2 ignores WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
// and the per-app policy, so the port must come from the app itself. Only this build has it.
//
//   node smoke/build.mjs        (SMOKE_CDP_PORT, default 9565, as smoke/run.mjs reads it)
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const desktop = resolve(import.meta.dirname, "..");
let folder = null;
const args = ["tauri", "build", "--debug", "--no-bundle"];
if (process.platform === "win32") {
  const port = Number(process.env.SMOKE_CDP_PORT ?? 9565);
  const conf = JSON.parse(readFileSync(join(desktop, "src-tauri", "tauri.conf.json"), "utf8"));
  // Tauri's own default for this field, which setting it replaces.
  const defaults = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";
  const windows = conf.app.windows.map((window) => ({
    ...window,
    additionalBrowserArgs: `${window.additionalBrowserArgs ?? defaults} --remote-debugging-port=${port}`,
  }));
  folder = mkdtempSync(join(tmpdir(), "spelaionapi-smoke-build-"));
  const file = join(folder, "smoke.conf.json");
  writeFileSync(file, JSON.stringify({ app: { windows } }));
  args.push("--config", file);
  console.log(`the smoke build's windows open WebView2's debugging port ${port}`);
}
const built = spawnSync("npx", args, { cwd: desktop, stdio: "inherit", shell: process.platform === "win32" });
if (folder) rmSync(folder, { recursive: true, force: true });
process.exit(built.status ?? 1);
