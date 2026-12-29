// What the release workflows may do and with which secrets (.github/workflows/release*.yml and
// update-key-check.yml), and which commits .github/scripts/release-source.sh lets be released.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const workflow = (name) =>
  readFileSync(new URL(`../../../.github/workflows/${name}.yml`, import.meta.url), "utf8").replaceAll("\r\n", "\n");

function job(workflow, name) {
  const body = workflow.split(`\n  ${name}:\n`)[1];
  assert.ok(body, `Missing ${name} job`);
  return body.split(/\n  [\w-]+:\n/)[0];
}

test("the update key check can only run by hand on main in the signing environment", () => {
  const check = workflow("update-key-check");
  assert.match(check, /\non:\s*\n  workflow_dispatch:\s*\npermissions:/);
  assert.match(check, /\n    if: github\.ref == 'refs\/heads\/main'\n    environment: release-signing/);
  assert.match(check, /secrets\.RELEASE_UPDATE_KEY\b/);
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
  const app = job(release, "app");
  assert.match(app, /^    needs: version$/m);
  const production = "github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main' && needs.version.outputs.tag != ''";
  assert.equal(app.match(/^    environment: (.+)$/m)?.[1],
    "${{ " + production + " && 'release-signing' || '' }}");
  assert.equal(app.match(/^      PRODUCTION: (.+)$/m)?.[1], "${{ " + production + " }}");
  assert.match(app, /env\.PRODUCTION == 'true' && secrets\.RELEASE_UPDATE_KEY \|\| ''/);
  assert.match(app, /env\.PRODUCTION == 'true' && secrets\.RELEASE_UPDATE_KEY_PASSWORD \|\| ''/);
  assert.doesNotMatch(release.replace(app, ""), /secrets\.RELEASE_UPDATE_KEY(?:_PASSWORD)?\b|environment:.*release-signing/);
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
  assert.match(job(release, "app"), /release\.mjs verify-artifacts dist /);
  assert.match(job(release, "app"), /release\.mjs runtime \$app \$cli/);
  assert.match(job(release, "manifest"), /^    needs: \[version, app\]$/m);
  const publish = job(release, "release");
  assert.match(publish, /^    needs: \[version, app, manifest\]$/m);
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
  for (const [action, at] of ["release", "release-tag", "update-key-check"].flatMap(used)) {
    assert.match(at, /^[0-9a-f]{40}$/, action);
    if (ci.has(action)) assert.equal(at, ci.get(action), action);
  }
});
