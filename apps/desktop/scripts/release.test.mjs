// The release workflow's checks (scripts/release.mjs) and the versions the repository says now.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import test from "node:test";
import { buildManifest, checkVersions, checksums, cratesVersion, formatNotes, redistributableDlls, signedVersion, updateConfig, verifyArtifacts, verifySignature } from "./release.mjs";

const root = resolve(import.meta.dirname, "../../..");

test("a tag that matches every version gives the version, and a plain one is no pre-release", () => {
  assert.deepEqual(checkVersions("v0.2.0", { app: "0.2.0", page: "0.2.0", crates: "0.2.0" }), {
    version: "0.2.0",
    prerelease: false,
  });
});

test("a version with a suffix is a pre-release", () => {
  assert.deepEqual(checkVersions("v0.2.0-rc.1", { app: "0.2.0-rc.1", page: "0.2.0-rc.1", crates: "0.2.0-rc.1" }), {
    version: "0.2.0-rc.1",
    prerelease: true,
  });
});

test("a rehearsal has no tag, and the versions must still agree", () => {
  assert.equal(checkVersions("", { app: "0.2.0", page: "0.2.0", crates: "0.2.0" }).version, "0.2.0");
  assert.throws(() => checkVersions("", { app: "0.2.0", page: "0.1.0", crates: "0.2.0" }), /package\.json 0\.1\.0/);
  assert.throws(() => checkVersions("", { app: "0.2.0", page: "0.2.0", crates: "0.1.0" }), /Cargo\.toml 0\.1\.0/);
});

test("a tag that differs from the app's version is refused, naming the tag to push", () => {
  assert.throws(() => checkVersions("v0.2.1", { app: "0.2.0", page: "0.2.0", crates: "0.2.0" }), /tag v0\.2\.0/);
  assert.throws(() => checkVersions("0.2.0", { app: "0.2.0", page: "0.2.0", crates: "0.2.0" }), /does not match/);
});

test("a version that is not X.Y.Z is refused", () => {
  assert.throws(() => checkVersions("", { app: "0.2", page: "0.2", crates: "0.2" }), /not X\.Y\.Z/);
  assert.throws(() => checkVersions("", { app: "v0.2.0", page: "v0.2.0", crates: "v0.2.0" }), /not X\.Y\.Z/);
});

test("the crates' version is read from [workspace.package], not from a dependency", () => {
  const toml = '[workspace]\nmembers = []\n\n[workspace.package]\nedition = "2024"\nversion = "1.2.3"\n\n[workspace.dependencies]\nserde = { version = "1" }\n';
  assert.equal(cratesVersion(toml), "1.2.3");
  assert.throws(() => cratesVersion('[workspace.dependencies]\nversion = "1"\n'), /no version/);
});

test("the repository's versions agree now", () => {
  const versions = {
    app: JSON.parse(readFileSync(resolve(root, "apps/desktop/src-tauri/tauri.conf.json"), "utf8")).version,
    page: JSON.parse(readFileSync(resolve(root, "apps/desktop/package.json"), "utf8")).version,
    crates: cratesVersion(readFileSync(resolve(root, "Cargo.toml"), "utf8")),
  };
  assert.doesNotThrow(() => checkVersions("", versions));
});

test("the notes are the tag's message, then every commit's subject", () => {
  const notes = formatNotes({ version: "0.2.0", message: "Requests and teams.\n", subjects: ["Add installers", "Fix a header"] });
  assert.equal(notes, "Requests and teams.\n\n## Changes\n\n- Add installers\n- Fix a header\n");
});

test("a lightweight tag's notes start with the version", () => {
  assert.match(formatNotes({ version: "0.2.0", message: "", subjects: ["Add installers"] }), /^SpelaionAPI 0\.2\.0\.\n/);
});

test("a program that needs Visual C++'s redistributable is told from one that does not", () => {
  const program = (...dlls) => Buffer.concat([Buffer.from([0x4d, 0x5a, 0x90, 0, 0xff]), ...dlls.map((dll) => Buffer.from(`${dll}\0`, "latin1"))]);
  assert.deepEqual(redistributableDlls(program("KERNEL32.dll", "api-ms-win-crt-runtime-l1-1-0.dll", "ucrtbase.dll")), []);
  assert.deepEqual(redistributableDlls(program("KERNEL32.dll", "VCRUNTIME140_1.dll", "VCRUNTIME140.dll", "MSVCP140.dll")), ["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"]);
});

test("the checksums are of what a person downloads, as sha256sum reads them", () => {
  const files = ["b.deb", "SHA256SUMS", "a.zip", "a.zip.sig", "latest.json"].map((name) => ({ name, data: Buffer.from("abc") }));
  const abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
  assert.equal(checksums(files), `${abc}  a.zip\n${abc}  b.deb\n${abc}  latest.json\n`);
});

// ── Signed updates ────────────────────────────────────────────────────────────────

const committed = JSON.parse(readFileSync(resolve(root, "apps/desktop/src-tauri/tauri.update.conf.json"), "utf8"));

/** A Tauri update signature's shape: minisign's two comments, made for `version`. */
function signature(version) {
  const lines = ["untrusted comment: signature from tauri secret key", "RUQ9", `trusted comment: timestamp:1796288305 file:x version:${version}`, "P4vs", ""];
  return Buffer.from(lines.join(String.fromCharCode(10))).toString("base64");
}

test("an installer carries the command line, and verifies signed versions from the project's releases only", () => {
  const updater = committed.plugins.updater;
  assert.equal(updater.requireSignedVersion, true);
  assert.equal(committed.bundle.createUpdaterArtifacts, true);
  assert.deepEqual(committed.bundle.externalBin, ["binaries/spelaionapi"]);
  assert.ok(updater.endpoints.every((url) => url.startsWith("https://github.com/spelaion-dev/spelaionapi/releases/")));
  assert.deepEqual(Object.keys(updater).filter((option) => /^dangerous|downgrade/i.test(option)), []);
});

test("a build without the public key is refused, saying where the key goes", () => {
  const empty = structuredClone(committed);
  empty.plugins.updater.pubkey = "";
  assert.throws(() => updateConfig(empty, null), /no public key.*docs\/releasing\.md/);
  assert.equal(updateConfig(empty, " dGhyb3dhd2F5 ").plugins.updater.pubkey, "dGhyb3dhd2F5");
});

test("an update configuration that weakens verification or looks elsewhere is refused", () => {
  const keyed = structuredClone(committed);
  keyed.plugins.updater.pubkey = "a2V5";
  assert.doesNotThrow(() => updateConfig(keyed, null));
  const unsigned = structuredClone(keyed);
  unsigned.plugins.updater.requireSignedVersion = false;
  assert.throws(() => updateConfig(unsigned, null), /requireSignedVersion/);
  for (const option of ["dangerousInsecureTransportProtocol", "dangerous-accept-invalid-certs", "allowDowngrades", "allow-downgrades"]) {
    const weaker = structuredClone(keyed);
    weaker.plugins.updater[option] = true;
    assert.throws(() => updateConfig(weaker, null), new RegExp(`must not turn on ${option}`));
  }
  const elsewhere = structuredClone(keyed);
  elsewhere.plugins.updater.endpoints = ["https://example.com/latest.json"];
  assert.throws(() => updateConfig(elsewhere, null), /endpoint/);
});

test("the version a signature was made for is read from its trusted comment", () => {
  assert.equal(signedVersion(signature("0.2.0")), "0.2.0");
  const unversioned = ["untrusted comment: x", "RUQ", "trusted comment: timestamp:1 file:x", "AA", ""].join(String.fromCharCode(10));
  assert.equal(signedVersion(Buffer.from(unversioned).toString("base64")), null);
});

const artifacts = (version) => [
  { name: "SpelaionAPI_0.2.0_x64-setup.exe", signature: signature(version) },
  { name: "SpelaionAPI_0.2.0_apple-silicon.app.tar.gz", signature: signature(version) },
  { name: "SpelaionAPI_0.2.0_intel.app.tar.gz", signature: signature(version) },
  { name: "SpelaionAPI_0.2.0_amd64.AppImage", signature: signature(version) },
  { name: "SpelaionAPI_0.2.0_amd64.deb", signature: signature(version) },
  { name: "SpelaionAPI-0.2.0-1.x86_64.rpm", signature: signature(version) },
  { name: "spelaionapi-cli_0.2.0_apple-silicon.tar.gz", signature: null },
  { name: "spelaionapi-cli_0.2.0_intel.tar.gz", signature: null },
  { name: "SpelaionAPI_0.2.0_apple-silicon.dmg", signature: null },
  { name: "SpelaionAPI_0.2.0_intel.dmg", signature: null },
];

test("the manifest names every platform's signed artifact on the tag's release", () => {
  const manifest = buildManifest({ tag: "v0.2.0", version: "0.2.0", notes: "Notes", date: "2026-12-03T00:00:00Z", files: artifacts("0.2.0") });
  assert.equal(manifest.version, "0.2.0");
  assert.deepEqual(Object.keys(manifest.platforms).sort(), [
    "darwin-aarch64", "darwin-aarch64-app", "darwin-x86_64", "darwin-x86_64-app",
    "linux-x86_64", "linux-x86_64-appimage", "linux-x86_64-deb", "linux-x86_64-rpm", "windows-x86_64", "windows-x86_64-nsis",
  ]);
  assert.equal(manifest.platforms["windows-x86_64"].url, "https://github.com/spelaion-dev/spelaionapi/releases/download/v0.2.0/SpelaionAPI_0.2.0_x64-setup.exe");
  const releases = "https://github.com/spelaion-dev/spelaionapi/releases/download/v0.2.0";
  for (const key of ["darwin-aarch64", "darwin-aarch64-app"]) {
    assert.equal(manifest.platforms[key].url, `${releases}/SpelaionAPI_0.2.0_apple-silicon.app.tar.gz`, `${key} takes the Apple Silicon app`);
  }
  for (const key of ["darwin-x86_64", "darwin-x86_64-app"]) {
    assert.equal(manifest.platforms[key].url, `${releases}/SpelaionAPI_0.2.0_intel.app.tar.gz`, `${key} takes the Intel app`);
  }
});

test("a manifest with an artifact missing or unsigned, or signed for another version, is refused", () => {
  const unsigned = artifacts("0.2.0").map((file) => (file.name.endsWith(".AppImage") ? { ...file, signature: null } : file));
  assert.throws(() => buildManifest({ tag: "v0.2.0", version: "0.2.0", notes: "", date: "", files: unsigned }), /linux-x86_64.*no \.sig/);
  const missing = artifacts("0.2.0").filter((file) => !file.name.endsWith("-setup.exe"));
  assert.throws(() => buildManifest({ tag: "v0.2.0", version: "0.2.0", notes: "", date: "", files: missing }), /windows-x86_64/);
  const noIntel = artifacts("0.2.0").filter((file) => !file.name.endsWith("_intel.app.tar.gz"));
  assert.throws(() => buildManifest({ tag: "v0.2.0", version: "0.2.0", notes: "", date: "", files: noIntel }), /darwin-x86_64/, "each Mac has its own app");
  assert.throws(() => buildManifest({ tag: "v0.2.0", version: "0.2.0", notes: "", date: "", files: artifacts("0.1.0") }), /signed for version 0\.1\.0/);
});

// ── The update key ─────────────────────────────────────────────────────────────────
// fixtures/update-probe.*: SpelaionSSH's file, signed by the Tauri CLI for version 0.2.0 with a
// key whose private half was thrown away, and `.other-key.sig`, signed by a second one. The app's
// own check of them is tested in src-tauri/src/update.rs.

const fixtures = resolve(import.meta.dirname, "fixtures");
const probe = readFileSync(resolve(fixtures, "update-probe.txt"));
const probeSignature = readFileSync(resolve(fixtures, "update-probe.txt.sig"), "utf8");
const probeKey = readFileSync(resolve(fixtures, "update-probe.key.pub"), "utf8");
const NL = String.fromCharCode(10);

/** `base64Text` (minisign's text in base64) with its line `index` replaced by `line`. */
function withLine(base64Text, index, line) {
  const lines = Buffer.from(base64Text.trim(), "base64").toString("utf8").split(NL);
  lines[index] = line;
  return Buffer.from(lines.join(NL)).toString("base64");
}

test("a signature the Tauri CLI made verifies against its key, and gives its trusted comment", () => {
  assert.match(verifySignature(probe, probeSignature, probeKey), /version:0\.2\.0/);
});

test("a file changed after signing is refused", () => {
  const changed = Buffer.from(probe);
  changed[0] ^= 1;
  assert.throws(() => verifySignature(changed, probeSignature, probeKey), /does not match the data/);
});

test("a signature checked against another key is refused, naming both key ids", () => {
  const keyLine = Buffer.from(Buffer.from(probeKey.trim(), "base64").toString("utf8").split(NL)[1], "base64");
  const other = Buffer.from(keyLine);
  other[2] ^= 1;
  assert.throws(() => verifySignature(probe, probeSignature, withLine(probeKey, 1, other.toString("base64"))), /Signed by key [0-9A-F]{16}, not by the app's key [0-9A-F]{16}/);
});

test("the same file signed by another key, for the same version, is refused", () => {
  const otherSignature = readFileSync(resolve(fixtures, "update-probe.other-key.sig"), "utf8");
  assert.throws(() => verifySignature(probe, otherSignature, probeKey), /Signed by key [0-9A-F]{16}, not by the app's key [0-9A-F]{16}/);
});

test("a trusted comment changed after signing is refused", () => {
  const forged = withLine(probeSignature, 2, "trusted comment: timestamp:1 file:update-probe.txt version:9.9.9");
  assert.throws(() => verifySignature(probe, forged, probeKey), /trusted comment does not match/);
});

test("what is not a minisign key or signature is refused", () => {
  assert.throws(() => verifySignature(probe, probeSignature, Buffer.from("nothing").toString("base64")), /not a minisign Ed25519 key/);
  assert.throws(() => verifySignature(probe, Buffer.from("nothing").toString("base64"), probeKey), /not a minisign signature/);
});

// Until the owners make the update key, tauri.update.conf.json has none and no release is built.
test("the committed public key, when there is one, is a minisign Ed25519 key", (t) => {
  const { pubkey } = committed.plugins.updater;
  if (pubkey === "") return t.skip("there is no update key yet (docs/releasing.md)");
  const key = Buffer.from(Buffer.from(pubkey, "base64").toString("utf8").split(NL)[1], "base64");
  assert.equal(key.length, 42);
  assert.equal(key.subarray(0, 2).toString("latin1"), "Ed");
});

test("update artifacts signed by the key the app trusts pass, and a release signed by another key is refused before publishing", () => {
  const artifact = { name: "update-probe.txt", data: probe, signature: probeSignature };
  assert.deepEqual(verifyArtifacts([artifact], probeKey), ["update-probe.txt"]);
  const otherSignature = readFileSync(resolve(fixtures, "update-probe.other-key.sig"), "utf8");
  assert.throws(
    () => verifyArtifacts([artifact, { ...artifact, name: "other.txt", signature: otherSignature }], probeKey),
    /other\.txt\.sig does not verify .*Signed by key [0-9A-F]{16}, not by the app's key.*The key that signed is not the one whose.*Nothing was published/,
  );
  assert.throws(() => verifyArtifacts([], probeKey), /No update artifact/);
});
