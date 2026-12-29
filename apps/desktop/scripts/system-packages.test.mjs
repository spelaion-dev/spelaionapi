// What installs the system's packages in CI (.github/actions/system-packages), with an apt-get
// that is not the real one: what was kept between runs is only used when it is what the signed
// index says, and a download that does not end is cut and tried again.
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const SCRIPT = fileURLToPath(new URL("../../../.github/actions/system-packages/packages.sh", import.meta.url));
// On Windows, `bash` alone can be the one of WSL, which does not see these folders.
const BASH = process.platform === "win32" ? "C:/Program Files/Git/bin/bash.exe" : "bash";
function whySkip(platform) {
  // The script only runs on CI's Linux machines, with GNU tools such as `timeout`.
  if (platform === "darwin") return "macOS does not have the GNU tools that the script needs";
  return platform === "win32" && !existsSync(BASH) ? "there is no Git Bash here" : false;
}
const skip = whySkip(process.platform);

const PACKAGES = { "one_1%3a2.0_amd64.deb": "what one has", "two_3_all.deb": "what two has" };

// It downloads what is not in its folder, and installs what is there without looking at it.
const APT_GET = `#!/usr/bin/env bash
case " $* " in
  *" update "*) echo update >> "$FAKE/log" ;;
  *" Acquire::ForceHash=SHA256 "*" --print-uris "*) cat "$FAKE/index" ;;
  *" --print-uris "*) sed 's/SHA256:.*/MD5Sum:0123456789abcdef0123456789abcdef/' "$FAKE/index" ;;
  *" --download-only "*)
    if [ -s "$FAKE/slow" ]; then sed -i 1d "$FAKE/slow"; echo cut >> "$FAKE/log"; exec sleep 30; fi
    for file in "$FAKE"/mirror/*; do
      name=$(basename "$file")
      [ -f "$APT_ARCHIVES/$name" ] || { cp "$file" "$APT_ARCHIVES/$name"; echo "downloaded $name" >> "$FAKE/log"; }
    done ;;
  *" --no-download "*) cat "$APT_ARCHIVES"/* > "$FAKE/installed" ;;
esac
`;

/** `limit`: the seconds that a download gets. Only who waits for it to be reached has a short one: a
 *  busy computer needs more than one to start what is not slow. */
function machine(t, limit = 120) {
  const fake = mkdtempSync(join(tmpdir(), "system-packages-")).replaceAll("\\", "/");
  t.after(() => rmSync(fake, { recursive: true, force: true }));
  for (const folder of ["bin", "mirror", "archives", "kept"]) mkdirSync(join(fake, folder));
  const sha256 = (text) => `SHA256:${createHash("sha256").update(text).digest("hex")}`;
  const index = (sum) => writeFileSync(join(fake, "index"), Object.entries(PACKAGES).map(([name, text]) => `'mirror+file:/etc/apt/apt-mirrors.txt/pool/${name}' ${name} ${text.length} ${sum(text)}\n`).join(""));
  index(sha256);
  for (const [name, text] of Object.entries(PACKAGES)) writeFileSync(join(fake, "mirror", name), text);
  const program = (name, text) => writeFileSync(join(fake, "bin", name), text, { mode: 0o755 });
  program("apt-get", APT_GET);
  program("sudo", '#!/usr/bin/env bash\nexec "$@"\n');
  program("apt-cache", '#!/usr/bin/env bash\n[ "$2" = there ]\n');
  writeFileSync(join(fake, "mirrors"), "near\nfar\nfarther\n");
  const run = (...args) =>
    new Promise((done) => {
      const env = { ...process.env, FAKE: fake, APT_ARCHIVES: `${fake}/archives`, APT_MIRRORS: `${fake}/mirrors`, APT_LIMIT: String(limit) };
      // Its own programs go first, whatever Git Bash puts in PATH.
      const args_ = ["-c", 'PATH="$(cd "$FAKE/bin" && pwd):$PATH" exec bash "$@"', "bash", SCRIPT.replaceAll("\\", "/"), ...args];
      execFile(BASH, args_, { env }, (error, stdout, stderr) => done({ code: error === null ? 0 : error.code, stdout, stderr }));
    });
  const read = (name) => (existsSync(join(fake, name)) ? readFileSync(join(fake, name), "utf8") : "");
  return {
    run,
    index,
    install: () => run("install", `${fake}/kept`, "one", "two"),
    keep: (name, text) => writeFileSync(join(fake, "kept", name), text),
    kept: () => Object.fromEntries(readdirSync(join(fake, "kept")).map((name) => [name, read(`kept/${name}`)])),
    downloaded: () => [...read("log").matchAll(/^downloaded (.+)$/gm)].map(([, name]) => name),
    slow: (times) => writeFileSync(join(fake, "slow"), "x\n".repeat(times)),
    installed: () => read("installed"),
    mirrors: () => read("mirrors"),
  };
}
const [ONE, TWO] = Object.keys(PACKAGES);
const ALL = Object.values(PACKAGES).join("");

test("what was kept is not downloaded again, and what is no longer used goes", { skip }, async (t) => {
  const { install, installed, keep, kept, downloaded } = machine(t);
  keep("old_1_all.deb", "of another version");
  assert.equal((await install()).code, 0);
  assert.deepEqual(downloaded(), [ONE, TWO]);
  assert.equal(installed(), ALL);
  assert.deepEqual(kept(), PACKAGES);

  const next = machine(t);
  for (const [name, text] of Object.entries(kept())) next.keep(name, text);
  const second = await next.install();
  assert.match(second.stdout, /^2 of 2 packages were kept/m);
  assert.deepEqual(next.downloaded(), []);
  assert.equal(next.installed(), ALL);
});

test("a kept package that is not the one of the signed index is never installed", { skip }, async (t) => {
  const { install, installed, keep, kept, downloaded } = machine(t);
  // As long as the real one, which is all that apt-get would look at.
  keep(ONE, "WHAT ONE HAS");
  keep(TWO, PACKAGES[TWO]);
  assert.equal((await install()).code, 0);
  assert.deepEqual(downloaded(), [ONE]);
  assert.equal(installed(), ALL);
  assert.deepEqual(kept(), PACKAGES);

  // Nor one that the index says nothing of, or only with a sum that can be made to match.
  const weak = machine(t);
  weak.index((text) => (text === PACKAGES[ONE] ? `MD5Sum:${createHash("md5").update(text).digest("hex")}` : ""));
  weak.keep(ONE, PACKAGES[ONE]);
  weak.keep(TWO, PACKAGES[TWO]);
  assert.equal((await weak.install()).code, 0);
  assert.deepEqual(weak.downloaded(), [ONE, TWO]);
});

test("a download that does not end is cut and tried with another mirror, and not for ever", { skip }, async (t) => {
  const { install, installed, slow, mirrors } = machine(t, 3);
  slow(1);
  assert.equal((await install()).code, 0);
  assert.equal(installed(), ALL);
  assert.equal(mirrors(), "far\nfarther\n");

  const never = machine(t, 1);
  never.slow(99);
  assert.equal((await never.install()).code, 1);
  assert.equal(never.installed(), "");
  // There is always one left.
  assert.equal(never.mirrors(), "farther\n");
});

test("the plan changes with the packages and with their versions, and takes the first name that there is", { skip }, async (t) => {
  const { run, index } = machine(t);
  const plan = async (...names) => {
    const { code, stdout } = await run("plan", ...names);
    assert.equal(code, 0);
    const said = /^names=(\w{16})\nversions=(\w{16})\n$/.exec(stdout);
    assert.ok(said, stdout);
    return said.slice(1);
  };
  const first = await plan("one", "two");
  assert.deepEqual(await plan("two", "one"), first);
  assert.notEqual((await plan("one"))[0], first[0]);
  assert.deepEqual(await plan("one", "away|there"), await plan("one", "there"));
  index((text) => `SHA256:${createHash("sha256").update(`${text}, newer`).digest("hex")}`);
  assert.notEqual((await plan("one", "two"))[1], first[1]);
  assert.equal((await run("plan", "away|further")).code, 1);
});
