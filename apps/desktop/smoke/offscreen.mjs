// The smoke test shows nothing on the computer it runs on and never takes its focus: people use it
// meanwhile, and what they type or click would reach the app. Two copies can run it at once.
//
// On Windows all of it is in the configuration of the smoke build (`build.mjs`), and nothing in the
// app's own code, so the app that is published has none of it. Its windows are never shown nor can
// be activated. WebView2 draws their pages as ever, and the page driven is told it has the focus
// (`drivers.mjs`). On Linux the virtual display of `xvfb-run` does it.
//
// To watch it, build with SMOKE_SHOW_WINDOW=1: every run of that build opens them on the screen. Leave
// the mouse and the keyboard alone until it ends.
import { readFileSync } from "node:fs";
import { join } from "node:path";

/** Whether whoever builds the app asked to watch the test. */
export const showsWindow = (env = process.env) => env.SMOKE_SHOW_WINDOW === "1";

/** What WebView2 is started with, in place of Tauri's own default: the features that Tauri turns off, in
 *  the same list as ours because Chromium takes only the last one of a command line, and what keeps a
 *  window that is not seen drawing, with its timers running.
 *
 *  The port is WebView2's to choose, a free one each time: two copies of the app never have the same.
 *  It must be asked for here: the runners' WebView2 ignores WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS and
 *  the per-app policy. */
const BROWSER_ARGS = [
  "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion",
  "--disable-backgrounding-occluded-windows",
  "--disable-renderer-backgrounding",
  "--disable-background-timer-throttling",
  "--remote-debugging-port=0",
].join(" ");

/** The windows of `tauri.conf.json` as the smoke build has them on Windows. */
export function testWindows(windows, env = process.env) {
  const hidden = showsWindow(env) ? {} : { visible: false, focus: false, focusable: false };
  return windows.map((window) => ({ ...window, ...hidden, additionalBrowserArgs: BROWSER_ARGS }));
}

/** Where WebView2 writes the port it chose, in the folder it was given for its profile. */
export const portFile = (profile) => join(profile, "EBWebView", "DevToolsActivePort");

/** The debugging port of the WebView2 of `profile`, or `null` while it has not written it. */
export function openedPort(profile) {
  try {
    const [, port] = /^(\d+)\n./.exec(readFileSync(portFile(profile), "utf8")) ?? [];
    return port === undefined ? null : Number(port);
  } catch {
    return null;
  }
}
