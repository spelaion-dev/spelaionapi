// The release workflow's checks (`.github/workflows/release.yml`), after SpelaionSSH's:
//
//   node scripts/release.mjs version [vX.Y.Z]   the tag, the app, its page and the crates agree;
//                                               prints `version=…` and `prerelease=…`
//   node scripts/release.mjs notes [vX.Y.Z]     the notes a new release gets, in Markdown
//   node scripts/release.mjs update-config OUT [PUBKEY_FILE]
//                                               the configuration an installer is built with:
//                                               tauri.update.conf.json, which must hold the
//                                               public key; a rehearsal gives one of its own
//   node scripts/release.mjs runtime FILE…      whether these Windows programs start without
//                                               Visual C++'s redistributable
//   node scripts/release.mjs manifest vX.Y.Z NOTES DIR
//                                               DIR/latest.json, the signed update manifest, from
//                                               the update artifacts in DIR and their `.sig` files
//   node scripts/release.mjs checksums DIR      DIR/SHA256SUMS, of every file in it but the
//                                               update signatures, as `sha256sum --check` reads it
//   node scripts/release.mjs verify-artifacts DIR CONFIG
//                                               every update artifact in DIR against its `.sig`
//                                               and the public key of CONFIG, the configuration
//                                               that the build used: before publishing
//   node scripts/release.mjs verify-signature FILE SIG
//                                               whether SIG, a Tauri update signature, is FILE
//                                               signed by the key of tauri.update.conf.json
//
// Without a tag (a rehearsal) the versions must still agree, and the notes run up to HEAD.
import { execFileSync } from "node:child_process";
import { createHash, createPublicKey, verify } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const root = resolve(import.meta.dirname, "../../..");

const VERSION = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;

/**
 * The version every part says, checked against the tag when there is one. A version with a
 * suffix (`0.2.0-rc.1`) is a pre-release.
 */
export function checkVersions(tag, { app, page, crates }) {
  if (!VERSION.test(app)) throw new Error(`tauri.conf.json's version "${app}" is not X.Y.Z or X.Y.Z-suffix`);
  if (page !== app || crates !== app) {
    throw new Error(`The versions differ: tauri.conf.json ${app}, package.json ${page}, Cargo.toml ${crates}. Set all three.`);
  }
  if (tag && tag !== `v${app}`) throw new Error(`The tag ${tag} does not match the app's version ${app}: tag v${app}.`);
  return { version: app, prerelease: app.includes("-") };
}

/** The version in the `[workspace.package]` table of the root Cargo.toml. */
export function cratesVersion(cargoToml) {
  const table = cargoToml.split(/^\[/m).find((part) => part.startsWith("workspace.package]"));
  const match = table?.match(/^version\s*=\s*"([^"]+)"/m);
  if (!match) throw new Error("Cargo.toml has no version in [workspace.package]");
  return match[1];
}

/**
 * A new release's notes: the tag's own message when it has one, then the subject of every
 * commit since the previous release.
 */
export function formatNotes({ version, message, subjects }) {
  const intro = message.trim() || `SpelaionAPI ${version}.`;
  const changes = subjects.length ? subjects.map((subject) => `- ${subject}`).join("\n") : "- (no commits since the previous release)";
  return `${intro}\n\n## Changes\n\n${changes}\n`;
}

/**
 * The DLLs of Visual C++'s redistributable that a Windows program names, in lower case: those it
 * imports and those it asks for as it runs, which it has in plain ASCII. A new Windows has none
 * of them, and there the program does not start. The Universal C Runtime
 * (`api-ms-win-crt-*.dll`) is part of Windows.
 */
export function redistributableDlls(program) {
  const names = program.toString("latin1").toLowerCase().match(/(?:vcruntime|msvcp|concrt)\d+[\w-]*\.dll/g);
  return [...new Set(names ?? [])].sort();
}

/** The lines of `SHA256SUMS`, by name: every file but the update signatures and itself. */
export function checksums(files) {
  return files
    .filter(({ name }) => !name.endsWith(".sig") && name !== "SHA256SUMS")
    .sort((a, b) => (a.name < b.name ? -1 : 1))
    .map(({ name, data }) => `${createHash("sha256").update(data).digest("hex")}  ${name}\n`)
    .join("");
}

/** Where every update the app accepts comes from: the project's own GitHub releases. */
export const RELEASES = "https://github.com/spelaion-dev/spelaionapi/releases";

/**
 * The updater's configuration for a build: the committed `tauri.update.conf.json`, or in a
 * rehearsal the same with a throwaway key's `pubkey`. Refused without a public key, without
 * signed versions, or with a source other than the project's releases: an update the app could
 * not verify is never built.
 */
export function updateConfig(committed, pubkey) {
  const config = structuredClone(committed);
  const updater = config.plugins?.updater;
  if (!updater) throw new Error("tauri.update.conf.json has no plugins.updater");
  if (pubkey !== null) updater.pubkey = pubkey.trim();
  if (typeof updater.pubkey !== "string" || updater.pubkey.trim() === "") {
    throw new Error(
      "tauri.update.conf.json has no public key, so no update could be verified: the owner generates the update key and puts its public half there (docs/releasing.md, \"The update key\").",
    );
  }
  if (updater.requireSignedVersion !== true) throw new Error("tauri.update.conf.json must keep requireSignedVersion true");
  // Each of them by the two names that the updater takes: `allowDowngrades`, `allow-downgrades`.
  const weak = Object.keys(updater).filter((option) => /^dangerous|^allow-?downgrades$/i.test(option) && updater[option] !== false);
  if (weak.length > 0) throw new Error(`tauri.update.conf.json must not turn on ${weak.join(", ")}: an update could be another than the one signed, or an older one`);
  const endpoints = updater.endpoints ?? [];
  if (endpoints.length === 0 || !endpoints.every((url) => url.startsWith(`${RELEASES}/`))) {
    throw new Error(`Every updater endpoint must be on ${RELEASES}/`);
  }
  if (config.bundle?.createUpdaterArtifacts !== true) throw new Error("tauri.update.conf.json must set bundle.createUpdaterArtifacts");
  return config;
}

/**
 * The platforms of the update manifest and the artifact each takes, as the updater looks them
 * up (`{os}-{arch}-{installer}`, then `{os}-{arch}`). Each Mac takes its own architecture's
 * app, named after the Mac it is for.
 */
export const UPDATE_TARGETS = [
  { keys: ["windows-x86_64", "windows-x86_64-nsis"], match: /-setup\.exe$/ },
  { keys: ["darwin-aarch64", "darwin-aarch64-app"], match: /_apple-silicon\.app\.tar\.gz$/ },
  { keys: ["darwin-x86_64", "darwin-x86_64-app"], match: /_intel\.app\.tar\.gz$/ },
  { keys: ["linux-x86_64", "linux-x86_64-appimage"], match: /\.AppImage$/ },
  { keys: ["linux-x86_64-deb"], match: /\.deb$/ },
  { keys: ["linux-x86_64-rpm"], match: /\.rpm$/ },
];

/** The version a Tauri update signature was made for, from its trusted comment. */
export function signedVersion(signature) {
  const text = Buffer.from(signature.trim(), "base64").toString("utf8");
  const comment = text.split("\n").find((line) => line.startsWith("trusted comment:"));
  return comment?.match(/(?:^|\s)version:(\S+)/)?.[1] ?? null;
}

/**
 * The update manifest (`latest.json`) for `tag`: each platform's artifact, its signature and
 * its address on the tag's release. Refused when an artifact or its signature is missing, or
 * when a signature was made for another version: whoever has that installer would not hear of
 * the updates, or would have them refused.
 */
export function buildManifest({ tag, version, notes, date, files }) {
  const platforms = {};
  for (const { keys, match } of UPDATE_TARGETS) {
    const artifact = files.find((file) => match.test(file.name));
    if (!artifact || artifact.signature === null) {
      throw new Error(`No signed update artifact for ${keys[0]} (${artifact ? `${artifact.name} has no .sig` : "nothing matches"})`);
    }
    const signed = signedVersion(artifact.signature);
    if (signed !== version) throw new Error(`${artifact.name} was signed for version ${signed ?? "(none)"}, not ${version}`);
    const url = `${RELEASES}/download/${encodeURIComponent(tag)}/${encodeURIComponent(artifact.name)}`;
    for (const key of keys) platforms[key] = { signature: artifact.signature.trim(), url };
  }
  return { version, notes, pub_date: date, platforms };
}

/** The second line of a minisign text that Tauri wraps in base64: a public key or a signature. */
function minisignLines(base64Text) {
  return Buffer.from(base64Text.trim(), "base64").toString("utf8").split(String.fromCharCode(10)).map((line) => line.trimEnd());
}

/**
 * Whether `signature` (a Tauri update signature: minisign's, in base64) is `data` signed by
 * `pubkey` (the updater's public key: minisign's, in base64), as the app's updater checks it:
 * the same key id, the signature over the data (BLAKE2b-512 of it for minisign's "ED"), and the
 * global signature over the signature and its trusted comment. Throws saying which part does
 * not hold; returns the trusted comment.
 */
export function verifySignature(data, signature, pubkey) {
  const key = Buffer.from(minisignLines(pubkey)[1] ?? "", "base64");
  if (key.length !== 42 || key.subarray(0, 2).toString("latin1") !== "Ed") throw new Error("The public key is not a minisign Ed25519 key");
  const lines = minisignLines(signature);
  const sig = Buffer.from(lines[1] ?? "", "base64");
  const comment = (lines[2] ?? "").replace(/^trusted comment: /, "");
  const global = Buffer.from(lines[3] ?? "", "base64");
  if (sig.length !== 74 || global.length !== 64 || !(lines[2] ?? "").startsWith("trusted comment: ")) {
    throw new Error("The signature is not a minisign signature");
  }
  const id = (bytes) => Buffer.from(bytes).reverse().toString("hex").toUpperCase();
  if (!sig.subarray(2, 10).equals(key.subarray(2, 10))) {
    throw new Error(`Signed by key ${id(sig.subarray(2, 10))}, not by the app's key ${id(key.subarray(2, 10))}`);
  }
  const publicKey = createPublicKey({ key: { kty: "OKP", crv: "Ed25519", x: key.subarray(10).toString("base64url") }, format: "jwk" });
  const algorithm = sig.subarray(0, 2).toString("latin1");
  const message = algorithm === "ED" ? createHash("blake2b512").update(data).digest() : data;
  if (!verify(null, message, publicKey, sig.subarray(10))) throw new Error("The signature does not match the data");
  if (!verify(null, Buffer.concat([sig.subarray(10), Buffer.from(comment, "utf8")]), publicKey, global)) {
    throw new Error("The trusted comment does not match its signature");
  }
  return comment;
}

/**
 * Every update artifact (`files`: its name, its bytes and its `.sig`) verified against
 * `pubkey`, the key the app built with them trusts. Throws on the first that does not verify,
 * saying that the secret that signed is not the key whose public half the app carries: a
 * release with it would have its updates refused by every installed copy.
 */
export function verifyArtifacts(files, pubkey) {
  if (files.length === 0) throw new Error("No update artifact to verify");
  for (const { name, data, signature } of files) {
    try {
      verifySignature(data, signature, pubkey);
    } catch (error) {
      throw new Error(
        `${name}.sig does not verify against the public key the app trusts (${error.message}). The key that signed is not the one whose public half is in tauri.update.conf.json: installed copies would refuse this release's updates. Nothing was published.`,
      );
    }
  }
  return files.map(({ name }) => name);
}

function git(...args) {
  return execFileSync("git", args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
}

function readVersions() {
  const desktop = join(root, "apps", "desktop");
  return {
    app: JSON.parse(readFileSync(join(desktop, "src-tauri", "tauri.conf.json"), "utf8")).version,
    page: JSON.parse(readFileSync(join(desktop, "package.json"), "utf8")).version,
    crates: cratesVersion(readFileSync(join(root, "Cargo.toml"), "utf8")),
  };
}

function notes(tag) {
  const { version } = checkVersions(tag, readVersions());
  const ref = tag || "HEAD";
  // An annotated tag's message; a lightweight tag has none (its `contents` is the commit's).
  const message = tag && git("cat-file", "-t", `refs/tags/${tag}`) === "tag"
    ? git("for-each-ref", `refs/tags/${tag}`, "--format=%(contents)")
    : "";
  let previous = "";
  try {
    previous = git("describe", "--tags", "--abbrev=0", "--match", "v*", `${ref}^`);
  } catch {
    // No release before this one: every commit is new.
  }
  const range = previous ? `${previous}..${ref}` : ref;
  const log = git("log", "--no-merges", "--format=%s", range);
  return formatNotes({ version, message, subjects: log ? log.split("\n") : [] });
}

function main([command, ...args]) {
  switch (command) {
    case "version": {
      const { version, prerelease } = checkVersions(args[0] || "", readVersions());
      console.log(`version=${version}\nprerelease=${prerelease}`);
      return;
    }
    case "notes":
      process.stdout.write(notes(args[0] || ""));
      return;
    case "runtime": {
      if (args.length === 0) throw new Error("No program given");
      for (const file of args) {
        const dlls = redistributableDlls(readFileSync(file));
        if (dlls.length > 0) throw new Error(`${basename(file)} needs ${dlls.join(", ")}, which a Windows without Visual C++ does not have (apps/cli/build.rs)`);
        console.log(`${basename(file)}: starts without Visual C++'s redistributable`);
      }
      return;
    }
    case "update-config": {
      const [out, pubkeyFile] = args;
      if (!out) throw new Error("No output file given");
      const committed = JSON.parse(readFileSync(join(root, "apps", "desktop", "src-tauri", "tauri.update.conf.json"), "utf8"));
      const pubkey = pubkeyFile ? readFileSync(pubkeyFile, "utf8") : null;
      writeFileSync(out, `${JSON.stringify(updateConfig(committed, pubkey), null, 2)}\n`);
      return;
    }
    case "manifest": {
      const [tag, notesFile, dir] = args;
      if (!tag || !notesFile || !dir) throw new Error("usage: release.mjs manifest vX.Y.Z NOTES DIR");
      const { version } = checkVersions(tag, readVersions());
      const files = readdirSync(dir)
        .filter((name) => !name.endsWith(".sig") && name !== "latest.json")
        .map((name) => {
          const sig = join(dir, `${name}.sig`);
          return { name, signature: existsSync(sig) ? readFileSync(sig, "utf8") : null };
        });
      const manifest = buildManifest({
        tag,
        version,
        notes: readFileSync(notesFile, "utf8").trim(),
        date: new Date().toISOString(),
        files,
      });
      writeFileSync(join(dir, "latest.json"), `${JSON.stringify(manifest, null, 2)}\n`);
      console.log(`latest.json for ${version}: ${Object.keys(manifest.platforms).join(", ")}`);
      return;
    }
    case "checksums": {
      const [dir] = args;
      if (!dir) throw new Error("usage: release.mjs checksums DIR");
      writeFileSync(join(dir, "SHA256SUMS"), checksums(readdirSync(dir).map((name) => ({ name, data: readFileSync(join(dir, name)) }))));
      return;
    }
    case "verify-artifacts": {
      const [dir, config] = args;
      if (!dir || !config) throw new Error("usage: release.mjs verify-artifacts DIR CONFIG");
      const pubkey = JSON.parse(readFileSync(config, "utf8")).plugins.updater.pubkey;
      const files = readdirSync(dir)
        .filter((name) => name.endsWith(".sig"))
        .map((sig) => {
          const name = sig.slice(0, -".sig".length);
          return { name, data: readFileSync(join(dir, name)), signature: readFileSync(join(dir, sig), "utf8") };
        });
      for (const name of verifyArtifacts(files, pubkey)) console.log(`${name}: signed by the key the app trusts`);
      return;
    }
    case "verify-signature": {
      const [file, sig] = args;
      if (!file || !sig) throw new Error("usage: release.mjs verify-signature FILE SIG");
      const committed = JSON.parse(readFileSync(join(root, "apps", "desktop", "src-tauri", "tauri.update.conf.json"), "utf8"));
      verifySignature(readFileSync(file), readFileSync(sig, "utf8"), committed.plugins.updater.pubkey);
      console.log("The signature is the file signed by the key the app trusts (tauri.update.conf.json).");
      return;
    }
    default:
      throw new Error("usage: release.mjs version [tag] | notes [tag] | update-config OUT [PUBKEY_FILE] | runtime FILE… | manifest TAG NOTES DIR | checksums DIR | verify-artifacts DIR CONFIG | verify-signature FILE SIG");
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(`::error::${error.message}`);
    process.exitCode = 1;
  }
}
