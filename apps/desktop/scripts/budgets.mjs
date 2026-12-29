#!/usr/bin/env node
// What the app promises to take, measured in the app that is installed: how long it is until its
// window can be used, the memory of that window, and the size of an installer. The limits, what
// was measured and how are in docs/performance.md. After SpelaionSSH's script of the same name.
//
//   node scripts/budgets.mjs launch <app binary> [out.json]
//                      Opens the app's window six times over a personal folder of its own, and
//                      does not count the first. The computer has to be doing nothing else.
//   node scripts/budgets.mjs installers <folder> [out.json]
//
// Each ends with an error when a limit is not met, or when the computer was busy. A build whose window opens outside the screen
// (`--config`) can be measured beside a person: it is the same but for where the window is.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { cpus, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { performance } from "node:perf_hooks";
import { setTimeout as sleep } from "node:timers/promises";
import { pathToFileURL } from "node:url";

/** The line the app writes on stderr when its window can be used (src-tauri/src/startup.rs). */
export const READY_LINE = "spelaionapi: the window can be used";

/** MB are millions of bytes, as whoever downloads a file is told. */
const MB = 1_000_000;
/** The limits, the same in every system but where docs/performance.md says why not. */
export const LIMITS = {
  launchMs: { Windows: 1500, Linux: 1500, macOS: 1500 },
  memoryBytes: { Windows: 150 * MB, Linux: 375 * MB, macOS: 150 * MB },
  installerBytes: 20 * MB,
};

/** How busy the computer may be with other things, from 0 to 1. */
const MAX_BUSY = 0.15;
/** Launches timed, after one that is not: the first reads the app from the disk. */
const RUNS = 5;
/** How long the window is left alone before its memory is read. */
const SETTLE_MS = 3_000;
const READINGS = 3;

/** The middle value, and the range, of a list of numbers. */
export function summarize(values) {
  if (values.length === 0) throw new Error("nothing to summarize");
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return { median: sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2, min: sorted[0], max: sorted.at(-1) };
}

/** A process's proportional set size, from its `/proc/<pid>/smaps_rollup`, in bytes. */
export function pssBytes(smapsRollup) {
  const match = /^Pss:\s+(\d+) kB$/m.exec(smapsRollup);
  if (!match) throw new Error("no Pss line in smaps_rollup");
  return Number(match[1]) * 1024;
}

/** A process's parent, from its `/proc/<pid>/stat`, whose name may have spaces and parentheses. */
export function parentFromStat(stat) {
  return Number(stat.slice(stat.lastIndexOf(")") + 2).split(" ")[1]);
}

/** The process `root` and every one below it, from `[pid, parent]` pairs. */
export function descendants(root, pairs) {
  const found = new Set([root]);
  for (let before = 0; before !== found.size; ) {
    before = found.size;
    for (const [pid, parent] of pairs) if (found.has(parent)) found.add(pid);
  }
  return found;
}

/** The memory of the app and of its web engine's processes, which are below it: on Windows the
 *  private working set (what Task Manager shows), on Linux the proportional set size, where what
 *  several processes share is counted once. */
function memoryOf(root) {
  if (process.platform === "win32") return windowsMemory(root);
  if (process.platform === "linux") return linuxMemory(root);
  return null;
}

function windowsMemory(root) {
  const script = [
    "$p = Get-CimInstance Win32_Process | ForEach-Object { @($_.ProcessId, $_.ParentProcessId, $_.Name) }",
    "$m = Get-CimInstance Win32_PerfRawData_PerfProc_Process | ForEach-Object { @($_.IDProcess, $_.WorkingSetPrivate) }",
    "@{ processes = $p; memory = $m } | ConvertTo-Json -Compress -Depth 3",
  ].join("; ");
  const result = spawnSync("powershell", ["-NoProfile", "-NonInteractive", "-Command", script], { encoding: "utf8", windowsHide: true });
  if (result.status !== 0) throw new Error(`the processes could not be read: ${result.stderr}`);
  const { processes, memory } = JSON.parse(result.stdout);
  const pairs = [];
  const names = new Map();
  for (let i = 0; i < processes.length; i += 3) {
    pairs.push([processes[i], processes[i + 1]]);
    names.set(processes[i], processes[i + 2]);
  }
  const bytes = new Map();
  for (let i = 0; i < memory.length; i += 2) bytes.set(memory[i], Number(memory[i + 1]));
  return [...descendants(root, pairs)].filter((pid) => names.has(pid)).map((pid) => ({ name: names.get(pid), bytes: bytes.get(pid) ?? 0 }));
}

function linuxMemory(root) {
  const pairs = readdirSync("/proc").filter((entry) => /^\d+$/.test(entry)).flatMap((entry) => {
    try {
      return [[Number(entry), parentFromStat(readFileSync(`/proc/${entry}/stat`, "utf8"))]];
    } catch {
      // It ended while the list was read.
      return [];
    }
  });
  return [...descendants(root, pairs)].flatMap((pid) => {
    try {
      return [{ name: readFileSync(`/proc/${pid}/comm`, "utf8").trim(), bytes: pssBytes(readFileSync(`/proc/${pid}/smaps_rollup`, "utf8")) }];
    } catch (error) {
      if (error.code === "ENOENT" || error.code === "ESRCH") return [];
      throw new Error(`the memory of process ${pid} could not be read: ${error.message}`);
    }
  });
}

const total = (processes) => processes.reduce((sum, { bytes }) => sum + bytes, 0);

function stop(child) {
  if (process.platform === "win32") spawnSync("taskkill", ["/pid", String(child.pid), "/T", "/F"], { stdio: "ignore", windowsHide: true });
  else {
    try {
      process.kill(-child.pid, "SIGKILL");
    } catch {
      // It has ended.
    }
  }
}

/** One start of the app: how long until its window can be used, and then its memory. */
async function start(binary, env) {
  const started = performance.now();
  const child = spawn(binary, [], { env, stdio: ["ignore", "ignore", "pipe"], detached: process.platform !== "win32" });
  const ended = new Promise((done) => child.once("exit", done));
  try {
    const usableMs = await new Promise((done, fail) => {
      let said = "";
      const timer = setTimeout(() => fail(new Error(`no window that can be used in 60 s. The app wrote:\n${said}`)), 60_000);
      child.once("error", fail);
      child.once("exit", (code) => fail(new Error(`the app ended with ${code} before its window could be used. It wrote:\n${said}`)));
      child.stderr.setEncoding("utf8");
      child.stderr.on("data", (text) => {
        said += text;
        if (!said.includes(READY_LINE)) return;
        clearTimeout(timer);
        done(performance.now() - started);
      });
    });
    await sleep(SETTLE_MS);
    const readings = [];
    for (let i = 0; i < READINGS; i++) {
      if (i > 0) await sleep(500);
      const processes = memoryOf(child.pid);
      if (processes !== null) readings.push(processes);
    }
    readings.sort((a, b) => total(a) - total(b));
    return { usableMs, processes: readings[Math.floor(readings.length / 2)] ?? null };
  } finally {
    stop(child);
    await Promise.race([ended, sleep(10_000, undefined, { ref: false })]);
  }
}

/** How busy the computer is with other things, from 0 to 1: a time that is taken while it works
 *  says nothing of the app. */
async function busy() {
  const now = () => cpus().reduce(([idle, all], { times }) => [idle + times.idle, all + Object.values(times).reduce((a, b) => a + b)], [0, 0]);
  const [idle, all] = now();
  await sleep(2_000);
  const [idleThen, allThen] = now();
  return 1 - (idleThen - idle) / (allThen - all);
}

async function launch(binary) {
  const system = { win32: "Windows", linux: "Linux", darwin: "macOS" }[process.platform];
  const folder = mkdtempSync(join(tmpdir(), "spelaionapi-budgets-"));
  const env = { ...process.env, SPELAION_REPORT_STARTUP: "1", SPELAION_USER_DIR: join(folder, "personal"), WEBVIEW2_USER_DATA_FOLDER: join(folder, "webview") };
  const load = [await busy()];
  try {
    const first = await start(binary, env);
    const runs = [];
    for (let i = 0; i < RUNS; i++) {
      runs.push(await start(binary, env));
      const { usableMs, processes } = runs.at(-1);
      console.log(`start ${i + 1}: ${Math.round(usableMs)} ms${processes === null ? "" : `, ${(total(processes) / MB).toFixed(1)} MB in ${processes.length} processes`}`);
    }
    load.push(await busy());
    const hasMemory = runs.every(({ processes }) => processes !== null);
    return {
      system,
      cpus: cpus().length,
      cpu: cpus()[0]?.model.trim(),
      busyBefore: load[0],
      busyAfter: load[1],
      firstMs: first.usableMs,
      launchMs: summarize(runs.map(({ usableMs }) => usableMs)),
      memoryBytes: hasMemory ? summarize(runs.map(({ processes }) => total(processes))) : null,
      processes: runs.at(-1).processes,
    };
  } finally {
    // WebView2 lets go of its profile a moment after the app ends.
    rmSync(folder, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
  }
}

/** What an installer is, by its name; an AppImage carries the web engine with it. */
const INSTALLERS = /(-setup\.exe|\.msi|\.dmg|\.deb|\.rpm|\.AppImage)$/;

/** Each installer in `folder` and its size. */
export function installersIn(folder) {
  return readdirSync(folder, { recursive: true })
    .map(String)
    .filter((name) => INSTALLERS.test(name))
    .sort()
    .map((name) => ({ name: name.split(/[\\/]/).at(-1), bytes: statSync(join(folder, name)).size }));
}

/** What does not meet its limit, as sentences. */
export function missed({ launch = null, installers = [] }) {
  const problems = [];
  if (launch !== null) {
    const { system, launchMs, memoryBytes } = launch;
    const load = Math.max(launch.busyBefore, launch.busyAfter);
    if (load > MAX_BUSY) problems.push(`the computer was doing other things (${Math.round(load * 100)} % of it), so its times are not the app's`);
    if (launchMs.median >= LIMITS.launchMs[system]) problems.push(`the window can be used after ${Math.round(launchMs.median)} ms on ${system}, over ${LIMITS.launchMs[system]}`);
    if (memoryBytes !== null && memoryBytes.median >= LIMITS.memoryBytes[system]) {
      problems.push(`one window takes ${(memoryBytes.median / MB).toFixed(1)} MB on ${system}, over ${LIMITS.memoryBytes[system] / MB}`);
    }
  }
  for (const { name, bytes } of installers) {
    if (!name.endsWith(".AppImage") && bytes >= LIMITS.installerBytes) problems.push(`${name} has ${(bytes / MB).toFixed(1)} MB, over ${LIMITS.installerBytes / MB}`);
  }
  return problems;
}

async function main([what, target, out]) {
  if (!["launch", "installers"].includes(what) || target === undefined) {
    console.error("budgets.mjs launch <app binary> [out.json] | budgets.mjs installers <folder> [out.json]");
    return 2;
  }
  const result = what === "launch" ? { launch: await launch(resolve(target)) } : { installers: installersIn(target) };
  if (what === "installers" && result.installers.length === 0) throw new Error(`no installer in ${target}`);
  console.log(JSON.stringify(result, null, 2));
  if (out !== undefined) writeFileSync(out, `${JSON.stringify(result, null, 2)}\n`);
  const problems = missed(result);
  for (const problem of problems) console.error(`NOT MET: ${problem}`);
  return problems.length === 0 ? 0 : 1;
}

if (process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href) process.exitCode = await main(process.argv.slice(2));
