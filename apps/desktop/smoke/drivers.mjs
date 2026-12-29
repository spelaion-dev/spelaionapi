// The two ways the smoke test drives the built app: Chrome DevTools Protocol for WebView2 on
// Windows, WebDriver (tauri-driver over WebKitWebDriver) on Linux. Both give the same few
// operations; everything else is JavaScript evaluated in the page (`page.mjs`). After
// SpelaionSSH's (`a854f14`).
//
// - `evaluate(expression)`: the value of a JavaScript expression in the page (a promise is
//   awaited), as JSON.
// - `typeInto(selector, text)`: real keystrokes into the element, as a person types.
// - `pressKey(selector, key, { shift, ctrl, alt })`: a key pressed in the element: one of `KEYS`,
//   a letter or a digit.
// - `screenshot(file)`: a PNG of the window.
// - `alive()`: whether what drives the app still runs (it may outlive the app on WebDriver).
// - `ended()`: whether the app itself has ended.
// - `resize(size)`: gives the page `{ width, height }`, or with `null` what its window has. Only
//   where the driver can.
// - `askToClose()`: closes the window from outside the page, as the system does. Only where
//   the driver can.
// - `otherWindows()`: the ones that the app has besides its own, each with its `id`, `evaluate`
//   (no promises), `screenshot` and, only where the driver can, `write(html)`, which puts a page in it.
// - `quit()`: ends the session and the app.
import { execFileSync, spawn } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { connect } from "node:net";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

/** The keys `pressKey` presses besides letters: the CDP virtual key code and the WebDriver code
 *  of each. */
const KEYS = {
  Tab: { code: 9, webdriver: "\uE004" },
  // With what it types: a form is sent by the character, not by the key.
  Enter: { code: 13, text: "\r", webdriver: "\uE007" },
  Escape: { code: 27, webdriver: "\uE00C" },
  PageUp: { code: 33, webdriver: "\uE00E" },
  PageDown: { code: 34, webdriver: "\uE00F" },
  End: { code: 35, webdriver: "\uE010" },
  Home: { code: 36, webdriver: "\uE011" },
  ArrowUp: { code: 38, webdriver: "\uE013" },
  ArrowDown: { code: 40, webdriver: "\uE015" },
  ArrowLeft: { code: 37, webdriver: "\uE012" },
  ArrowRight: { code: 39, webdriver: "\uE014" },
  ".": { code: 190, webdriver: "." },
  Delete: { code: 46, webdriver: "\uE017" },
  F2: { code: 113, webdriver: "\uE032" },
  F5: { code: 116, webdriver: "\uE035" },
  F6: { code: 117, webdriver: "\uE036" },
  F10: { code: 121, webdriver: "\uE03A" },
};

function keyOf(key) {
  const named = KEYS[key];
  if (named) return { ...named, name: key };
  if (/^\d$/.test(key)) return { code: key.charCodeAt(0), name: `Digit${key}`, webdriver: key };
  if (!/^[A-Z]$/.test(key)) throw new Error(`${key} is not a key this driver presses`);
  return { code: key.charCodeAt(0), name: `Key${key}`, webdriver: key.toLowerCase() };
}

/** Sends keys or text (`send`) and waits for the answer, which WebView2 gives once the page has
 *  handled them. On a Windows runner WebView2
 *  sometimes holds `Input.insertText` until a screenshot is taken (SpelaionSSH's SSH-287). So a call
 *  still unanswered after `screenshotAfterMs` gets one screenshot (`takeScreenshot`) and is waited for as
 *  before. The keys are never sent again: nothing is typed twice. */
async function inputAnswered(what, send, takeScreenshot, log, screenshotAfterMs = 3_000) {
  const answer = send();
  const stop = new AbortController();
  const held = await Promise.race([
    answer.then(
      () => false,
      () => false,
    ),
    sleep(screenshotAfterMs, true, { signal: stop.signal }).catch(() => false),
  ]);
  stop.abort();
  if (!held) return answer;
  log(`${what} unanswered after ${screenshotAfterMs} ms: a screenshot taken for the page`);
  await takeScreenshot().catch((error) => log(`the screenshot failed: ${error.message}`));
  const result = await answer;
  log(`${what} answered after the screenshot`);
  return result;
}

/** Polls `probe` until it returns a value that is not undefined, or fails after `ms`. */
async function until(what, ms, probe) {
  const deadline = Date.now() + ms;
  let last;
  while (Date.now() < deadline) {
    try {
      const value = await probe();
      if (value !== undefined) return value;
    } catch (error) {
      last = error;
    }
    await sleep(250);
  }
  throw new Error(`timed out waiting for ${what}${last ? `: ${last.message}` : ""}`);
}

/** What the system shows when WebView2's debugging port never answers: its processes, the
 *  ports listening, and the port its profile says it opened. */
function diagnose(port, env, log) {
  const run = (command, args) => {
    try {
      return execFileSync(command, args, { encoding: "utf8", timeout: 20_000 });
    } catch (error) {
      return String(error);
    }
  };
  log(
    `WebView2 processes:\n${run("powershell", [
      "-NoProfile",
      "-Command",
      "Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | Where-Object { $_.CommandLine -notlike '*--type=*' } | ForEach-Object { $_.CommandLine }",
    ])}`,
  );
  for (const key of ["HKLM\\SOFTWARE\\Policies\\Microsoft\\Edge", "HKCU\\SOFTWARE\\Policies\\Microsoft\\Edge"]) {
    log(`policies ${key}:\n${run("reg", ["query", key, "/s"])}`);
  }
  log(`listening:\n${run("netstat", ["-ano", "-p", "tcp"]).split("\n").filter((l) => l.includes("LISTENING")).join("\n")}`);
  const profile = env.WEBVIEW2_USER_DATA_FOLDER;
  if (profile) {
    for (const file of [join(profile, "DevToolsActivePort"), join(profile, "EBWebView", "DevToolsActivePort")]) {
      if (existsSync(file)) log(`${file}: ${readFileSync(file, "utf8")}`);
    }
    log(`profile ${profile}: ${existsSync(profile) ? readdirSync(profile).join(", ") : "absent"}`);
  }
  log(`asked for port ${port}`);
  // The whole screen, where the page cannot be reached to take its own.
  if (process.platform === "win32" && env.SMOKE_SCREEN_FILE) {
    const script = `Add-Type -AssemblyName System.Windows.Forms,System.Drawing;
      $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds;
      $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height;
      [System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size);
      $i.Save('${env.SMOKE_SCREEN_FILE.replaceAll("'", "''")}')`;
    log(`screen: ${run("powershell", ["-NoProfile", "-Command", script]) || env.SMOKE_SCREEN_FILE}`);
  }
}

/** WebView2 over CDP: the app is started with a remote debugging port of its own. */
export async function cdp({ app, env, port, log }) {
  // Every window's page, as the debugging port lists them.
  const pages = async () => {
    for (const host of ["127.0.0.1", "[::1]"]) {
      try {
        const listed = await (await fetch(`http://${host}:${port}/json`)).json();
        return listed.filter((p) => p.type === "page" && !p.url.startsWith("devtools:"));
      } catch {
        // Not this address.
      }
    }
    return [];
  };
  /** What answers on the port before the app starts, or `null`. */
  async function listening() {
    for (const host of ["127.0.0.1", "[::1]"]) {
      try {
        const listed = await (await fetch(`http://${host}:${port}/json/version`, { signal: AbortSignal.timeout(2_000) })).json();
        return listed.Browser ?? "a debugging port";
      } catch {
        // Nothing there.
      }
    }
    return null;
  }
  // Something already answers on the port: another copy of the app (another session's smoke,
  // built with the same port) would be the one driven, its windows clicked and closed. Seen with
  // several worktrees running the smoke at once; each needs a port of its own (SMOKE_CDP_PORT,
  // at the build and at the run). A restart's earlier app may hold it a moment after it ended
  // (WebView2's processes end after the app's), so it is given 10 s to let go.
  let answering = await listening();
  for (const deadline = Date.now() + 10_000; answering !== null && Date.now() < deadline; ) {
    await new Promise((done) => setTimeout(done, 500));
    answering = await listening();
  }
  if (answering !== null) {
    throw new Error(
      `port ${port} already answers (${answering}): another app's WebView2 would be driven. ` +
        "Build and run with a free SMOKE_CDP_PORT.",
    );
  }
  const child = spawn(app, [], {
    env: {
      ...env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --remote-debugging-address=127.0.0.1`,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout.on("data", (d) => log(`app: ${d}`));
  child.stderr.on("data", (d) => log(`app: ${d}`));
  const exited = new Promise((resolve) =>
    child.on("exit", (code) => {
      log(`the app exited with ${code}`);
      resolve(code);
    }),
  );
  let page;
  try {
    page = await until("the app's page over CDP", 120_000, async () => (await pages())[0]);
  } catch (error) {
    diagnose(port, env, log);
    throw error;
  }
  let id = 0;
  const pending = new Map();
  const connect = async (target) => {
    const socket = new WebSocket(target.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => {
      socket.addEventListener("open", resolve, { once: true });
      socket.addEventListener("error", reject, { once: true });
    });
    socket.addEventListener("message", (event) => {
      const message = JSON.parse(event.data);
      const waiting = pending.get(message.id);
      if (!waiting) return;
      pending.delete(message.id);
      if (message.error) waiting.reject(new Error(JSON.stringify(message.error)));
      else waiting.resolve(message.result);
    });
    return socket;
  };
  const ws = await connect(page);
  // A call that never answers fails, saying which, rather than holding the test.
  const callOn = (socket, method, params = {}) =>
    new Promise((resolve, reject) => {
      const me = ++id;
      const timer = setTimeout(() => {
        pending.delete(me);
        reject(new Error(`CDP ${method} did not answer`));
      }, 20_000);
      pending.set(me, {
        resolve: (value) => {
          clearTimeout(timer);
          resolve(value);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      });
      socket.send(JSON.stringify({ id: me, method, params }));
    });
  const call = (method, params = {}) => callOn(ws, method, params);
  const input = (method, params) =>
    inputAnswered(`CDP ${method}`, () => call(method, params), () => call("Page.captureScreenshot", { format: "png" }), log);
  const focus = async (selector) => {
    const found = await call("Runtime.evaluate", {
      expression: `(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return false; e.focus(); return true; })()`,
      returnByValue: true,
    });
    if (!found.result.value) throw new Error(`no element ${selector}`);
  };
  const evaluateOn = async (socket, expression) => {
    const result = await callOn(socket, "Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    return result.result.value;
  };
  const others = new Map();
  // The page has the focus whatever window the person is in: without it nothing shows its ring.
  await call("Emulation.setFocusEmulationEnabled", { enabled: true });
  return {
    name: "CDP (WebView2)",
    evaluate: (expression) => evaluateOn(ws, expression),
    async otherWindows() {
      const open = (await pages()).filter(({ id }) => id !== page.id);
      for (const other of open) {
        if (others.has(other.id)) continue;
        try {
          others.set(other.id, await connect(other));
        } catch (error) {
          // It may have closed since it was listed.
          if ((await pages()).some(({ id }) => id === other.id)) throw error;
        }
      }
      return open.filter(({ id }) => others.has(id)).map(({ id }) => ({ id, socket: others.get(id) })).map(({ id, socket }) => ({
        id,
        evaluate: (expression) => evaluateOn(socket, expression),
        async screenshot(file) {
          const result = await callOn(socket, "Page.captureScreenshot", { format: "png" });
          writeFileSync(file, Buffer.from(result.data, "base64"));
        },
        async write(html) {
          const { frameTree } = await callOn(socket, "Page.getFrameTree");
          await callOn(socket, "Page.setDocumentContent", { frameId: frameTree.frame.id, html });
        },
      }));
    },
    async typeInto(selector, text) {
      await focus(selector);
      await input("Input.insertText", { text });
    },
    async pressKey(selector, key, { shift = false, ctrl = false, alt = false } = {}) {
      const { code, name, text } = keyOf(key);
      await focus(selector);
      for (const type of [text === undefined ? "rawKeyDown" : "keyDown", "keyUp"]) {
        await input("Input.dispatchKeyEvent", { type, key, text: type === "keyDown" ? text : undefined, code: name, windowsVirtualKeyCode: code, modifiers: (alt ? 1 : 0) | (ctrl ? 2 : 0) | (shift ? 8 : 0) });
      }
    },
    async screenshot(file) {
      const result = await call("Page.captureScreenshot", { format: "png" });
      writeFileSync(file, Buffer.from(result.data, "base64"));
    },
    /** Loads the page again, with `script` run before anything of its own, from now on. */
    async reloadWith(script) {
      await call("Page.enable");
      await call("Page.addScriptToEvaluateOnNewDocument", { source: script });
      await call("Page.reload");
    },
    /** What the page is told of `prefers-reduced-motion`: `reduce`, `no-preference`, or with
     *  `null` what the system says. GitHub's Windows says `reduce`. */
    async motion(preference) {
      await call("Emulation.setEmulatedMedia", { features: preference === null ? [] : [{ name: "prefers-reduced-motion", value: preference }] });
    },
    async resize(size) {
      if (size === null) await call("Emulation.clearDeviceMetricsOverride");
      else await call("Emulation.setDeviceMetricsOverride", { ...size, deviceScaleFactor: 0, mobile: false });
    },
    askToClose() {
      // Without /F it only asks: every window of the process is sent WM_CLOSE.
      execFileSync("taskkill", ["/PID", String(child.pid)]);
    },
    alive: () => child.exitCode === null,
    /** The most memory that the app itself has had, in bytes; not its page's. */
    mostMemory: () => Number(execFileSync("powershell", ["-NoProfile", "-Command", `(Get-Process -Id ${child.pid}).PeakWorkingSet64`]).toString()),
    // A child killed by a signal keeps `exitCode` null and has a `signalCode` instead.
    ended: async () => child.exitCode !== null || child.signalCode !== null,
    async quit() {
      ws.close();
      child.kill();
      await Promise.race([exited, sleep(5000)]);
    },
  };
}

/** Waits until nothing listens on `port`. */
async function untilFree(port) {
  const listening = () =>
    new Promise((resolve) => {
      const socket = connect(port, "127.0.0.1");
      const answer = (value) => {
        socket.destroy();
        resolve(value);
      };
      socket.once("connect", () => answer(true));
      socket.once("error", () => answer(false));
    });
  for (const deadline = Date.now() + 10_000; await listening(); await sleep(100)) {
    if (Date.now() >= deadline) throw new Error(`port ${port} is taken: another WebDriver would be driven`);
  }
}

/** The programs that run, on Linux, without those that have ended and are not gone yet. */
export const programs = () =>
  [...execFileSync("ps", ["-Ao", "pid=,ppid=,stat=,args="], { encoding: "utf8" }).matchAll(/^ *(\d+) +(\d+) +([^Z ]\S*) +(.+)$/gm)].map(([, pid, parent, , command]) => ({ pid: Number(pid), parent: Number(parent), command }));

/** WebKitWebDriver through tauri-driver, started here with `env` so that the app, which it
 *  starts, inherits it. `nativeDriver` is WebKitWebDriver's path when it is not on PATH. */
export async function webdriver({ app, env, port, tauriDriver, nativeDriver, log }) {
  const nativePort = port + 1;
  // A restart's earlier drivers hold their ports a moment after they are told to end, and
  // tauri-driver gives up at once on a port that is taken.
  await untilFree(port);
  await untilFree(nativePort);
  const args = ["--port", String(port), "--native-port", String(nativePort)];
  if (nativeDriver) args.push("--native-driver", nativeDriver);
  const server = spawn(tauriDriver, args, { env, stdio: ["ignore", "pipe", "pipe"] });
  server.stdout.on("data", (d) => log(`tauri-driver: ${d}`));
  server.stderr.on("data", (d) => log(`tauri-driver: ${d}`));
  const exited = new Promise((resolve) =>
    server.on("exit", (code) => {
      log(`tauri-driver exited with ${code}`);
      resolve(code);
    }),
  );
  const url = `http://127.0.0.1:${port}`;
  await Promise.race([
    until("tauri-driver", 30_000, async () => ((await fetch(`${url}/status`)).ok ? true : undefined)),
    exited.then((code) => {
      throw new Error(`tauri-driver ended with ${code} before it answered`);
    }),
  ]);
  const request = async (method, path, body) => {
    const response = await fetch(`${url}${path}`, {
      method,
      headers: { "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const json = await response.json();
    if (!response.ok || json.value?.error) {
      throw new Error(`${method} ${path}: ${json.value?.error ?? response.status} ${json.value?.message ?? ""}`);
    }
    return json.value;
  };
  const session = await until("a WebDriver session", 120_000, () =>
    request("POST", "/session", {
      capabilities: { alwaysMatch: { "tauri:options": { application: app } } },
    }),
  );
  const base = `/session/${session.sessionId}`;
  log(`WebDriver session ${session.sessionId}`);
  // tauri-driver starts WebKitWebDriver, which starts the app.
  const native = programs().filter(({ parent }) => parent === server.pid);
  const started = programs().find(({ command, parent }) => command.startsWith(app) && native.some(({ pid }) => pid === parent));
  if (!started) throw new Error("the app that the driver started is not among the programs that run");
  const element = async (selector) => {
    const found = await request("POST", `${base}/element`, { using: "css selector", value: selector });
    return Object.values(found)[0];
  };
  const evaluate = (expression) =>
    request("POST", `${base}/execute/async`, {
      script: `const done = arguments[arguments.length - 1];
               Promise.resolve().then(() => (${expression})).then((v) => done({ ok: v }), (e) => done({ error: String(e && e.stack || e) }));`,
      args: [],
    }).then((value) => {
      if (value && value.error) throw new Error(value.error);
      return value?.ok;
    });
  const screenshot = async (file) => {
    const png = await request("GET", `${base}/screenshot`);
    writeFileSync(file, Buffer.from(png, "base64"));
  };
  const own = await request("GET", `${base}/window`);
  /** Does something in the window `handle`, and goes back to the app's own. */
  const inWindow = async (handle, act) => {
    await request("POST", `${base}/window`, { handle });
    try {
      return await act();
    } finally {
      await request("POST", `${base}/window`, { handle: own });
    }
  };
  return {
    name: "WebDriver (WebKitGTK)",
    evaluate,
    async otherWindows() {
      const others = (await request("GET", `${base}/window/handles`)).filter((handle) => handle !== own);
      return others.map((other) => ({
        id: other,
        // It runs no script of its own: a promise would never be told.
        evaluate: (expression) => inWindow(other, () => request("POST", `${base}/execute/sync`, { script: `return (${expression});`, args: [] })),
        screenshot: (file) => inWindow(other, () => screenshot(file)),
      }));
    },
    async typeInto(selector, text) {
      const id = await element(selector);
      await request("POST", `${base}/element/${id}/value`, { text });
    },
    async pressKey(selector, key, { shift = false, ctrl = false, alt = false } = {}) {
      const id = await element(selector);
      // A modifier is held for the keys after it until the null key lets it go.
      const held = `${alt ? "\uE00A" : ""}${ctrl ? "\uE009" : ""}${shift ? "\uE008" : ""}`;
      const text = `${held}${keyOf(key).webdriver}`;
      await request("POST", `${base}/element/${id}/value`, { text });
    },
    screenshot,
    alive: () => server.exitCode === null,
    // tauri-driver outlives the app: the app has ended when it has no window left.
    async ended() {
      try {
        const handles = await request("GET", `${base}/window/handles`);
        return handles.length === 0;
      } catch {
        return true;
      }
    },
    async quit() {
      await request("DELETE", base).catch(() => {});
      // WebKitWebDriver ends the app a moment after it answers, and never if it is ended first: the
      // app would go on, with the open tabs, and the next one would come without them.
      const runs = () => programs().some(({ pid, command }) => pid === started.pid && command === started.command);
      for (const deadline = Date.now() + 10_000; runs() && Date.now() < deadline; ) await sleep(20);
      if (runs()) {
        log("the driver left the app running: it is ended here");
        process.kill(started.pid, "SIGKILL");
      }
      server.kill();
      await Promise.race([exited, sleep(5_000)]);
      // One that has ended still has its files, and the tabs, until its last thread goes.
      for (const deadline = Date.now() + 10_000; existsSync(`/proc/${started.pid}`); await sleep(20)) if (Date.now() > deadline) throw new Error("the app has ended and is not gone");
    },
  };
}
