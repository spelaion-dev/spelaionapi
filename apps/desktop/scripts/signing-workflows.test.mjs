// What the release workflows may do and with which secrets (.github/workflows/release*.yml and
// update-key-check.yml), what may leave a cache where they run (caches.yml), which commits
// .github/scripts/release-source.sh lets be released, and what
// .github/scripts/signing-environment.mjs asks of the environment that has the key.
import assert from "node:assert/strict";
import { execFile, execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { missingRules } from "../../../.github/scripts/signing-environment.mjs";
import { UPDATE_TARGETS } from "./release.mjs";

/** A workflow as text, without the lines that are a comment. */
const workflow = (name) =>
  readFileSync(new URL(`../../../.github/workflows/${name}.yml`, import.meta.url), "utf8").replaceAll("\r\n", "\n").replaceAll(/^ *#.*\n/gm, "");

function job(workflow, name) {
  const body = workflow.split(`\n  ${name}:\n`)[1];
  assert.ok(body, `Missing ${name} job`);
  return body.split(/\n  [\w-]+:\n/)[0];
}

/** Every job of a workflow, by its name, and what comes before them all. */
function jobs(name) {
  const [head, body, ...more] = workflow(name).split("\njobs:\n");
  assert.ok(body !== undefined && more.length === 0, `${name} has no jobs`);
  const parts = `\n${body}`.split(/\n  ([\w-]+):\n/);
  return { head, jobs: new Map(parts.slice(1).flatMap((part, at, all) => (at % 2 === 0 ? [[part, all[at + 1]]] : []))) };
}

/** What a job runs in its steps, line by line. */
function commands(job) {
  return [...job.matchAll(/^( +)(?:- )?run: (?:\|\n((?:\1 .*\n|\n)*)|(.+))/gm)].flatMap(([, , block, line]) => (block ?? line).split("\n"));
}

// The jobs that may have the key of the updates, by their workflow.
const SIGNING = { release: "sign", "update-key-check": "sign" };
const WORKFLOWS = readdirSync(new URL("../../../.github/workflows/", import.meta.url)).map((file) => file.replace(/\.ya?ml$/, ""));

test("no job has a secret or an environment but the ones that sign", () => {
  assert.ok(WORKFLOWS.length >= 6);
  // Any use of them: also all at once, by a name that is worked out, or given to another workflow.
  const secrets = /\bsecrets\b(?!\.GITHUB_TOKEN\b)/i;
  for (const name of WORKFLOWS) {
    const { head, jobs: all } = jobs(name);
    assert.doesNotMatch(head, secrets, name);
    for (const [job, body] of all) {
      const signs = SIGNING[name] === job;
      assert.equal(secrets.test(body), signs, `${name}, ${job}: secrets`);
      assert.equal(/^ +environment:/m.test(body), signs, `${name}, ${job}: environment`);
    }
  }
});

test("a job that has the key runs nothing of the project nor of what it depends on", () => {
  const signers = Object.entries(SIGNING).map(([name, sign]) => {
    const job = jobs(name).jobs.get(sign);
    assert.match(job, /^    permissions: \{\}$/m, name);
    // With no checkout there is nothing of the project here, and with no other action nothing is installed.
    for (const [, action] of job.matchAll(/uses: ([^@\s]+)/g)) assert.match(action, /^actions\/(?:download|upload)-artifact$/, name);
    const lines = commands(job);
    assert.ok(lines.length > 10, name);
    for (const line of lines) {
      assert.doesNotMatch(line, /\b(?:npm|npx|pnpm|yarn|corepack|node|cargo(?!-tauri)|rustup|rustc|python3?|pip|apt|apt-get|git|gh|docker|make|chmod|eval|source|bash|sh)\b/, name);
    }
    // Only one step is given the key, and not the ones that download.
    const steps = job.split("\n      - ");
    const withKey = steps.filter((step) => /\bsecrets\b/i.test(step));
    assert.equal(withKey.length, 1, name);
    assert.doesNotMatch(withKey[0], /\b(?:curl|wget|uses)\b/, name);
    // What signs is known by its SHA-256 before it is taken out, and comes after what was built.
    const get = steps.findIndex((step) => step.startsWith("name: Get Tauri's signer\n"));
    assert.ok(get > 0 && get < steps.indexOf(withKey[0]), name);
    assert.ok(steps.every((step, at) => at < get || !step.startsWith("uses: actions/download-artifact")), name);
    const said = steps[get];
    const [address, sum, out] = [/https:\/\/github\.com\/tauri-apps\/tauri\/releases\/download\/tauri-cli-v[\d.]+\/\S+/, /echo "[0-9a-f]{64}  \S+" \| sha256sum --check --strict\n/, /tar -xzf/].map((part) => said.search(part));
    assert.ok(address > 0 && address < sum && sum < out, name);
    assert.match(said, /set -euo pipefail/, name);
    return said.trimEnd();
  });
  assert.equal(signers[0], signers[1]);
});

test("a build is given no secret, and its own signatures are not the ones that are published", () => {
  const app = jobs("release").jobs.get("app");
  assert.match(app, /signer generate -w "\$key" --ci/);
  assert.match(app, /export TAURI_SIGNING_PRIVATE_KEY="\$key" TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""/);
  assert.doesNotMatch(app, /\.sig\b/);
});

test("a release reads no cache, and neither does the check of its key", () => {
  // GitHub enforces it: what runs in them is given no way to read one, whatever its steps ask for.
  for (const name of Object.keys(SIGNING)) {
    const { head, jobs: all } = jobs(name);
    assert.match(head, /^cache-mode: none$/m, name);
    for (const [job, body] of all) {
      assert.doesNotMatch(body, /cache-mode:/, `${name}, ${job}`);
      assert.doesNotMatch(body, /rust-cache@|actions\/cache|^ +cache: /m, `${name}, ${job}`);
      for (const [, step] of body.matchAll(/uses: \.\/\.github\/actions\/system-packages\n((?: {8}.*\n)+)/g)) assert.match(step, /^          keep: "false"$/m, `${name}, ${job}`);
    }
  }
});

test("only what is in dev leaves a cache in main", () => {
  // With these, a pull request or a comment of anybody would run in the name of `main`.
  for (const name of WORKFLOWS) assert.doesNotMatch(jobs(name).head, /\b(?:pull_request_target|workflow_run|issue_comment|pull_request_review\w*|discussion\w*|issues)\b/, name);

  const { head, jobs: all } = jobs("caches");
  const triggers = head.split("\non:\n")[1].split(/^\w/m)[0];
  assert.deepEqual([...triggers.matchAll(/^  (\w+):/gm)].map(([, event]) => event), ["schedule", "workflow_dispatch", "pull_request"]);
  assert.match(triggers, /^  workflow_dispatch:\n  \w/m);
  assert.match(head, /\npermissions:\n  contents: read\n\n/);
  assert.deepEqual([...all.keys()], ["build"]);
  const build = all.get("build");
  assert.doesNotMatch(build, /permissions:|secrets|environment:|cache-mode:/);
  assert.match(build, /^    if: github\.ref == 'refs\/heads\/main' \|\| github\.event_name == 'pull_request'$/m);
  // Its two steps: `dev`, and what it says to build. A pull request builds itself, and saves nothing.
  assert.equal(build.split("\n      - ").length, 3);
  assert.match(build, /^          ref: \$\{\{ github\.event_name != 'pull_request' && 'dev' \|\| '' \}\}$/m);
  assert.match(build, /^          persist-credentials: false$/m);
  assert.match(build, /^          rehearsal: \$\{\{ github\.event_name == 'pull_request' \}\}$/m);
  const action = readFileSync(new URL("../../../.github/actions/build-caches/action.yml", import.meta.url), "utf8");
  // Built from nothing each time: what is in a cache does not go on to the next.
  assert.match(action, /^        lookup-only: true$/m);
  const saves = [...action.matchAll(/^        save(?:-if)?: (.+)$/gm)].map(([, when]) => when);
  assert.equal(saves.length, 5);
  for (const when of saves) assert.equal(when, "${{ inputs.rehearsal != 'true' }}");
});

test("nothing is signed until each app was started on a computer of its own", () => {
  const release = jobs("release").jobs;
  const app = release.get("app");
  // Both are built on Apple Silicon, where the one for Intel would run in Rosetta or not at all.
  assert.match(app, /if: runner\.os == 'macOS' && matrix\.arch == 'arm64'\n(?:.*\n){4}.*start-on-mac\.sh "\$ARCH" "\$VERSION"$/m);
  const intel = release.get("start-intel");
  assert.match(intel, /^    needs: \[version, app\]$/m);
  assert.match(intel, /^    runs-on: macos-[\w-]*intel$/m);
  assert.match(intel, /^          name: installers-macOS Intel$/m);
  assert.match(app, /^          - name: macOS Intel$/m);
  assert.match(intel, /start-on-mac\.sh x86_64 "\$VERSION"$/m);
  assert.doesNotMatch(intel, /^ +(?:if|continue-on-error):/m);
});

test("every kind of update that the app takes is signed, each one once", () => {
  const kinds = [...jobs("release").jobs.get("sign").match(/for kind in (.+); do/)[1].matchAll(/'\*([^']+)'/g)].map(([, end]) => end);
  const files = ["SpelaionAPI_1.2.3_x64-setup.exe", "SpelaionAPI_1.2.3_apple-silicon.app.tar.gz", "SpelaionAPI_1.2.3_intel.app.tar.gz", "SpelaionAPI_1.2.3_amd64.AppImage", "SpelaionAPI_1.2.3_amd64.deb", "SpelaionAPI-1.2.3-1.x86_64.rpm"];
  assert.equal(kinds.length, UPDATE_TARGETS.length);
  for (const { keys, match } of UPDATE_TARGETS) {
    const file = files.find((name) => match.test(name));
    assert.equal(kinds.filter((end) => file.endsWith(end)).length, 1, keys[0]);
  }
});

test("the rules of the signing environment are checked before any job names it", () => {
  const release = jobs("release").jobs;
  const version = release.get("version");
  const strict = /^ +node \.github\/scripts\/signing-environment\.mjs$/m;
  // A tag is checked in earnest, by `main`'s script: before the tag's own files are there.
  const asked = version.search(/if \[ -n "\$RELEASE_TAG" \]; then\n +node \.github\/scripts\/signing-environment\.mjs\n +else\n +node \.github\/scripts\/signing-environment\.mjs --report\n +fi\n/);
  assert.ok(asked > version.indexOf(".github/scripts/release-source.sh") && asked < version.indexOf("git checkout --detach"));
  assert.match(version, /RELEASE_TAG: \$\{\{ steps\.source\.outputs\.tag \}\}\n        run: \|\n          if \[ -n/);
  assert.match(version, /^      actions: read$/m);
  assert.doesNotMatch(version, /continue-on-error|\|\| true/);
  assert.match(version, strict);
  assert.match(release.get("sign"), /^    needs: \[version, app, start-intel\]$/m);

  const check = jobs("update-key-check").jobs;
  assert.match(check.get("rules"), /^        run: node \.github\/scripts\/signing-environment\.mjs$/m);
  assert.match(check.get("rules"), /^      actions: read$/m);
  assert.doesNotMatch(check.get("rules"), /continue-on-error/);
  assert.match(check.get("sign"), /^    needs: rules$/m);
  for (const job of [release.get("sign"), check.get("sign")]) assert.doesNotMatch(job, /always\(\)|failure\(\)|cancelled\(\)|continue-on-error/);
});

const REVIEWERS = { type: "required_reviewers", reviewers: [{ type: "User", reviewer: { login: "someone" } }] };
const BRANCHES = { type: "branch_policy" };
const SELECTED = { protected_branches: false, custom_branch_policies: true };
const MAIN = { name: "main", type: "branch" };
const ready = { name: "release-signing", protection_rules: [REVIEWERS, BRANCHES], deployment_branch_policy: SELECTED, can_admins_bypass: false };

test("the signing environment must exist, be only for main and wait for a person", () => {
  assert.deepEqual(missingRules(ready, [MAIN]), []);
  assert.match(missingRules(undefined, []).join(), /^there is no environment release-signing$/);

  const reviewer = /^release-signing has no required reviewer/;
  for (const rules of [[BRANCHES], [BRANCHES, { ...REVIEWERS, reviewers: [] }], [BRANCHES, { type: "wait_timer", wait_timer: 30 }]]) {
    const missing = missingRules({ ...ready, protection_rules: rules }, [MAIN]);
    assert.equal(missing.length, 1);
    assert.match(missing[0], reviewer);
  }
  const branch = /^release-signing must have one deployment rule, the branch main/;
  for (const [policy, branches] of [
    [null, []],
    [{ protected_branches: true, custom_branch_policies: false }, []],
    [SELECTED, []],
    [SELECTED, [MAIN, { name: "dev", type: "branch" }]],
    [SELECTED, [{ name: "*", type: "branch" }]],
    [SELECTED, [{ name: "main", type: "tag" }]],
  ]) {
    const missing = missingRules({ ...ready, deployment_branch_policy: policy }, branches);
    assert.equal(missing.length, 1, JSON.stringify([policy, branches]));
    assert.match(missing[0], branch);
  }
  // What GitHub does not say is not taken for a no.
  for (const can_admins_bypass of [true, undefined, null]) {
    const missing = missingRules({ ...ready, can_admins_bypass }, [MAIN]);
    assert.equal(missing.length, 1, String(can_admins_bypass));
    assert.match(missing[0], /^release-signing must not let administrators bypass/);
  }
  // As GitHub makes it when a job names one that does not exist.
  assert.equal(missingRules({ name: "release-signing", protection_rules: [], deployment_branch_policy: null, can_admins_bypass: true }, []).length, 3);
});

test("a release stops at an environment that is not ready or cannot be read, and a rehearsal says it", async (t) => {
  let answers = {};
  const server = createServer((request, response) => {
    const { pathname } = new URL(request.url, "http://localhost");
    const [status, body] = request.headers.authorization === "Bearer the-token" ? (answers[pathname] ?? [404, {}]) : [401, {}];
    response.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  t.after(() => server.close());
  const script = fileURLToPath(new URL("../../../.github/scripts/signing-environment.mjs", import.meta.url));
  const run = (args, given) => {
    answers = given;
    const env = { ...process.env, GITHUB_API_URL: `http://127.0.0.1:${server.address().port}`, GITHUB_REPOSITORY: "o/r", GH_TOKEN: "the-token" };
    return new Promise((done) => execFile(process.execPath, [script, ...args], { env }, (error, stdout, stderr) => done({ code: error === null ? 0 : error.code, stdout, stderr })));
  };
  const list = "/repos/o/r/environments";
  const policies = `${list}/release-signing/deployment-branch-policies`;
  const other = { name: "another", protection_rules: [], deployment_branch_policy: null };
  const good = { [list]: [200, { environments: [other, ready] }], [policies]: [200, { branch_policies: [MAIN] }] };
  const none = { [list]: [200, { environments: [other] }] };

  assert.equal((await run([], good)).code, 0);
  assert.equal((await run(["--report"], good)).code, 0);

  const stopped = await run([], none);
  assert.equal(stopped.code, 1);
  assert.match(stopped.stderr, /^::error::there is no environment release-signing\. .*Nothing was built or signed\.$/m);
  const said = await run(["--report"], none);
  assert.equal(said.code, 0);
  assert.match(said.stdout, /^::notice .*A release would stop here: there is no environment release-signing/m);

  const open = await run([], { ...good, [policies]: [200, { branch_policies: [MAIN, { name: "dev", type: "branch" }] }] });
  assert.equal(open.code, 1);
  assert.match(open.stderr, /one deployment rule/);
  const bypassed = await run([], { ...good, [list]: [200, { environments: [{ ...ready, can_admins_bypass: true }] }] });
  assert.equal(bypassed.code, 1);
  assert.match(bypassed.stderr, /administrators bypass/);

  // What cannot be read is not taken for something that is not there, nor for something that is right.
  for (const args of [[], ["--report"]]) {
    for (const [unread, why] of [
      [{ [list]: [403, {}] }, /GitHub answered 403/],
      [{ ...good, [policies]: [500, {}] }, /GitHub answered 500/],
      [{ [list]: [200, {}] }, /could not be read: ./],
    ]) {
      const result = await run(args, unread);
      assert.equal(result.code, 1);
      assert.match(result.stderr, /::error::The rules of release-signing could not be read/);
      assert.match(result.stderr, why);
    }
  }
  assert.equal((await run(["v1.2.3"], good)).code, 1);
});

test("the update key check can only run by hand on main in the signing environment", () => {
  const check = workflow("update-key-check");
  assert.match(jobs("update-key-check").head, /\non:\s*\n  workflow_dispatch:\s*\n+permissions: \{\}\s*\n+cache-mode: none\s*$/);
  assert.match(check, /\n    if: github\.ref == 'refs\/heads\/main'\n    environment: release-signing/);
  assert.match(check, /secrets\.RELEASE_UPDATE_KEY\b/);
  assert.match(jobs("update-key-check").jobs.get("check"), /release\.mjs verify-signature probe\/probe\.txt probe\/probe\.txt\.sig/);
});

test("the tag workflow only dispatches the main workflow with the pushed tag and SHA", () => {
  const dispatcher = workflow("release-tag");
  assert.match(dispatcher, /\non:\n  push:\n    tags: \["v\*"\]/);
  assert.match(dispatcher, /^    if: github\.ref_type == 'tag' && !github\.event\.deleted$/m);
  assert.match(dispatcher, /\bactions: write\b/);
  assert.doesNotMatch(dispatcher, /environment:|contents: write|actions\/checkout/);
  assert.match(dispatcher, /gh workflow run release\.yml .*--ref main\b/);
  assert.match(dispatcher, /"release_tag=\$GITHUB_REF_NAME"/);
  assert.match(dispatcher, /"release_sha=\$RELEASE_SHA"/);
  assert.match(dispatcher, /RELEASE_SHA: \$\{\{ github\.event\.after \}\}/);
  for (const [, secret] of dispatcher.matchAll(/\bsecrets\.([A-Z_]+)/g)) {
    assert.equal(secret, "GITHUB_TOKEN");
  }
});

test("release eligibility runs without signing secrets before source code from the tag runs", () => {
  const release = workflow("release");
  const triggers = release.split("\non:\n")[1].split(/^\w/m)[0];
  assert.doesNotMatch(triggers, /^  push:/m);
  assert.match(triggers, /^  pull_request:/m);
  assert.match(triggers, /^      - \.github\/workflows\/release-tag\.yml$/m);
  assert.match(triggers, /^      - \.github\/scripts\/release-source\.sh$/m);
  assert.match(triggers, /^  workflow_dispatch:/m);
  assert.match(triggers, /^      release_tag:/m);
  assert.match(triggers, /^      release_sha:/m);

  const version = job(release, "version");
  assert.doesNotMatch(version, /secrets\.|environment:|contents: write/);
  const validate = version.indexOf(".github/scripts/release-source.sh");
  const checkout = version.indexOf("git checkout --detach");
  const versionScript = version.indexOf("node apps/desktop/scripts/");
  assert.ok(validate >= 0 && validate < checkout && checkout < versionScript);
  assert.match(version, /RELEASE_TAG: \$\{\{ inputs\.release_tag \}\}/);
  assert.match(version, /RELEASE_SHA: \$\{\{ inputs\.release_sha \}\}/);
  assert.doesNotMatch(version.slice(0, version.indexOf("RELEASE_TAG:")), /\binputs\./);
  assert.match(version, /REVISION: \$\{\{ steps\.source\.outputs\.sha \}\}\n +run: git checkout --detach "\$REVISION"/);
  assert.match(version, /^      sha: \$\{\{ steps\.source\.outputs\.sha \}\}$/m);
  assert.match(version, /^      tag: \$\{\{ steps\.source\.outputs\.tag \}\}$/m);

  for (const name of ["app", "manifest"]) {
    assert.match(job(release, name), /^          ref: \$\{\{ needs\.version\.outputs\.sha \}\}$/m, name);
  }
});

test("only verified releases on main reach the signing environment and publish", () => {
  const release = workflow("release");
  assert.match(job(release, "app"), /^    needs: version$/m);
  const sign = job(release, "sign");
  const production = "github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main' && needs.version.outputs.tag != ''";
  assert.equal(sign.match(/^    environment: (.+)$/m)?.[1],
    "${{ " + production + " && 'release-signing' || '' }}");
  for (const name of ["app", "sign", "manifest"]) {
    assert.equal(job(release, name).match(/^      PRODUCTION: (.+)$/m)?.[1], "${{ " + production + " }}", name);
  }
  assert.match(sign, /env\.PRODUCTION == 'true' && secrets\.RELEASE_UPDATE_KEY \|\| ''/);
  assert.match(sign, /env\.PRODUCTION == 'true' && secrets\.RELEASE_UPDATE_KEY_PASSWORD \|\| ''/);
  assert.doesNotMatch(release + workflow("update-key-check"), /secrets\.TAURI_SIGNING_PRIVATE_KEY/);

  const publish = job(release, "release");
  assert.equal(publish.match(/^    if: (.+)$/m)?.[1], production);
  assert.doesNotMatch(release.replace(publish, ""), /^\s*contents: write$/m);
  assert.match(publish, /RELEASE_TAG: \$\{\{ needs\.version\.outputs\.tag \}\}/);
  assert.match(publish, /EXPECTED_TAG_OBJECT: \$\{\{ needs\.version\.outputs\.tag_object \}\}/);
  assert.doesNotMatch(publish, /GITHUB_REF_NAME/);
  const checkTag = publish.indexOf('gh api "repos/$GH_REPO/git/ref/tags/$RELEASE_TAG"');
  const rejectMovedTag = publish.indexOf('if [ "$current" != "$EXPECTED_TAG_OBJECT" ]; then');
  const releaseCommand = publish.indexOf("gh release");
  assert.ok(checkTag >= 0 && checkTag < rejectMovedTag && rejectMovedTag < releaseCommand);
  assert.match(publish.slice(rejectMovedTag, releaseCommand), /\bexit 1\b/);
});

test("the release validator binds the requested tag to an exact commit on the dispatch revision", (t) => {
  const repo = mkdtempSync(join(tmpdir(), "spelaionapi-release-"));
  t.after(() => rmSync(repo, { recursive: true, force: true }));
  const env = {
    ...process.env,
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: join(repo, "gitconfig"),
  };
  const git = (...args) => execFileSync("git", args, { cwd: repo, env, encoding: "utf8" }).trim();
  git("init", "--quiet", "--initial-branch=main");
  git("config", "user.name", "Release workflow test");
  git("config", "user.email", "test@example.invalid");
  const commit = (subject) => {
    git("commit", "--quiet", "--allow-empty", "-m", subject);
    return git("rev-parse", "HEAD");
  };
  const tagged = commit("Release commit");
  git("tag", "-a", "v1.2.3", "-m", "Release notes");
  const tagObject = git("rev-parse", "refs/tags/v1.2.3");
  git("tag", "v1.2.4-rc.1");
  const dispatch = commit("Main at workflow dispatch");
  git("switch", "--quiet", "--create", "off-main");
  const offMain = commit("Outside main");
  git("tag", "v1.2.5");
  git("switch", "--quiet", "main");
  const later = commit("Main advanced after workflow dispatch");
  git("tag", "v1.2.6");

  // Use Git for Windows' Bash even if a WSL launcher appears first on PATH.
  const bash = process.platform === "win32" ? resolve(git("--exec-path"), "../../../bin/bash.exe") : "bash";
  const script = fileURLToPath(new URL("../../../.github/scripts/release-source.sh", import.meta.url));
  const output = join(repo, "outputs");
  function run(description, options, expected) {
    const { event = "workflow_dispatch", ref = "refs/heads/main", sha = dispatch, tag = "", inputSha = "" } = options;
    writeFileSync(output, "");
    const result = spawnSync(bash, [script], {
      cwd: repo,
      encoding: "utf8",
      timeout: 10_000,
      env: {
        ...env,
        GITHUB_EVENT_NAME: event,
        GITHUB_REF: ref,
        GITHUB_SHA: sha,
        GITHUB_OUTPUT: output,
        RELEASE_TAG: tag,
        RELEASE_SHA: inputSha,
      },
    });
    assert.ifError(result.error);
    assert.equal(result.signal, null, description);
    const values = readFileSync(output, "utf8").trim();
    if (expected) {
      assert.equal(result.status, 0, `${description}: ${result.stderr}${result.stdout}`);
      assert.deepEqual(Object.fromEntries(values.split(/\r?\n/).map((line) => line.split("="))), expected, description);
    } else {
      assert.notEqual(result.status, 0, description);
      assert.equal(values, "", description);
    }
  }

  const release = { tag: "v1.2.3", sha: tagged, tag_object: tagObject };
  run("annotated tag object", { tag: release.tag, inputSha: tagObject }, release);
  run("peeled annotated tag", { tag: release.tag, inputSha: tagged }, release);
  run("lightweight pre-release tag", { tag: "v1.2.4-rc.1", inputSha: tagged },
    { tag: "v1.2.4-rc.1", sha: tagged, tag_object: tagged });
  run("manual rehearsal", { ref: "refs/heads/off-main", sha: offMain }, { tag: "", sha: offMain, tag_object: "" });
  run("pull request rehearsal", { event: "pull_request", ref: "refs/pull/42/merge", sha: offMain },
    { tag: "", sha: offMain, tag_object: "" });

  run("release input on a pull request", { event: "pull_request", tag: release.tag, inputSha: tagged });
  run("release dispatch on a branch other than main", { ref: "refs/heads/off-main", tag: release.tag, inputSha: tagged });
  run("release dispatch on a tag called main", { ref: "refs/tags/main", tag: release.tag, inputSha: tagged });
  run("tag without SHA", { tag: release.tag });
  run("SHA without tag", { inputSha: tagged });
  run("inexact SHA", { tag: release.tag, inputSha: tagged.slice(0, 7) });
  run("invalid tag name", { tag: "v1.2.3^{commit}", inputSha: tagged });
  run("missing tag", { tag: "v9.9.9", inputSha: tagged });
  run("mismatched tag and SHA", { tag: release.tag, inputSha: dispatch });
  run("tag outside main", { tag: "v1.2.5", inputSha: offMain });
  run("tag on main after the dispatch", { tag: "v1.2.6", inputSha: later });
});

test("nothing is published before every installer was built, checked and signed by the key the app trusts", () => {
  const release = workflow("release");
  assert.match(job(release, "app"), /release\.mjs runtime \$app \$cli/);
  const manifest = job(release, "manifest");
  assert.match(manifest, /^    needs: \[version, app, sign\]$/m);
  // In a release, against the public key of the repository. The rehearsal's is only for a rehearsal.
  assert.match(manifest, /if \[ "\$PRODUCTION" = true \]; then\n +node apps\/desktop\/scripts\/release\.mjs update-config "\$config"\n +else\n +node \S+ update-config "\$config" signatures\/rehearsal\.key\.pub\n +fi/);
  const verified = manifest.indexOf('release.mjs verify-artifacts dist "$config"');
  assert.ok(verified > 0 && verified < manifest.indexOf("release.mjs manifest "));
  const publish = job(release, "release");
  assert.match(publish, /^    needs: \[version, app, sign, manifest\]$/m);
  const checked = publish.indexOf("sha256sum --check --strict SHA256SUMS");
  assert.ok(checked >= 0 && checked < publish.indexOf("gh release"));
  // A draft left by a run that failed is not taken for a release that was published.
  const draft = publish.indexOf('if [ "$draft" = true ]; then');
  assert.ok(draft > publish.indexOf("gh release upload"));
  assert.match(publish.slice(draft, publish.indexOf("gh release create")), /\bexit 1\b/);
});

test("every action is pinned to a commit, the one ci.yml has", () => {
  const used = (name) => [...workflow(name).matchAll(/uses: ([\w./-]+)@(\S+)/g)].map(([, action, at]) => [action, at]);
  const ci = new Map(used("ci"));
  for (const [action, at] of ["release", "release-tag", "update-key-check", "caches"].flatMap(used)) {
    assert.match(at, /^[0-9a-f]{40}$/, action);
    if (ci.has(action)) assert.equal(at, ci.get(action), action);
  }
});
