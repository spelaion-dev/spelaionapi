# Releasing

How a version is built and published, what its installers are, how the app updates itself, and
what the owners set up once. The workflow is `.github/workflows/release.yml`, after
SpelaionSSH's and SpelaionDB's.

## Making a release

1. Set the version in the three places that say it, in a pull request to `dev`:
   `apps/desktop/src-tauri/tauri.conf.json`, `apps/desktop/package.json` (and its lock file) and
   `[workspace.package]` in `Cargo.toml` (and `Cargo.lock`).
2. Merge `dev` into `main`, with a merge commit.
3. Tag that commit of `main` and push the tag: `git tag -a v0.1.0 -m "…"` and
   `git push origin v0.1.0`.
4. Approve it once it is built, which takes up to an hour. GitHub tells the reviewers when the
   installers are built and checked: in the repository, **Actions → Release**, the run that is
   waiting, **Review deployments**, tick `release-signing`, **Approve and deploy**. Look first
   that the tag and the commit are the ones that you meant. Rejecting it, or leaving it for 30
   days, publishes nothing.

The tag starts `release-tag.yml`, which starts `release.yml` on `main` with the tag and the
commit that was pushed. It refuses a tag that is not on `main`, that moved, or that differs from
the versions, and it stops before building when nobody would have to approve the release. It
builds that commit, installs and starts what it built, waits for the approval, signs the updates
and only then publishes: the release is a draft until it has every file. Its notes are the tag's
message and the subject of each commit since the last tag; a version with a suffix
(`v0.1.0-rc.1`) is a pre-release. When the tag has a release already, the files are added to it
and its notes and state stay. If that one is a draft, which a run that failed halfway leaves, the
run ends in red and says so: read it on GitHub and publish it there.

## What is published

| System | File | |
|---|---|---|
| Windows 10 and 11 | `SpelaionAPI_X.Y.Z_x64-setup.exe` | Per user, in `%LOCALAPPDATA%\SpelaionAPI`, with no administrator. In English or Spanish, as the system. Installs WebView2 if it is not there. |
| macOS 12 or later, Apple Silicon | `SpelaionAPI_X.Y.Z_apple-silicon.dmg` | |
| macOS 12 or later, Intel | `SpelaionAPI_X.Y.Z_intel.dmg` | |
| Linux, x86-64 | `.deb`, `.rpm`, `.AppImage` | Built on Ubuntu 22.04. The deb and the rpm take WebKitGTK 4.1 from the system; the AppImage carries it. |
| Each of them | `spelaionapi-cli_X.Y.Z_….zip` or `.tar.gz` | The command line by itself, for a CI that runs `spelaionapi check`. |

- **The command line** is also inside every installer, beside the app: `spelaionapi.exe` in the
  app's folder on Windows, `SpelaionAPI.app/Contents/MacOS/spelaionapi` on macOS and
  `/usr/bin/spelaionapi` on Linux. No installer changes the `PATH`.
- **`SHA256SUMS`** has the SHA-256 of every file: `sha256sum --check --ignore-missing SHA256SUMS`.
- **`latest.json`**, the `.sig` files and the `.app.tar.gz` are for the updater.
- **Visual C++'s redistributable is not needed.** A new Windows does not have it. Tauri links its
  runtime into the app, `apps/cli/build.rs` into the command line, and the release checks the two
  programs that its installer installed (`release.mjs runtime`).

## Updates

- The app reads `releases/latest/download/latest.json`, which GitHub serves from the latest
  release and never from a pre-release. It looks when it starts, unless **Settings → Updates**
  says not to, and with **Check now**. Only a newer version is offered.
- Nothing is installed until the person chooses **Install and restart**. The dialog says first
  what they would lose: what is being sent, and what the open tabs do not keep. While another copy
  of the app is open it installs nothing and says so: on Windows the installer would close it
  without asking.
- The update is downloaded and checked against the public key that the app carries, with the
  version that it was signed for. One that does not match is refused, and nothing changes.
- On Windows its installer replaces the app and starts it again; on macOS and with the AppImage
  the app replaces itself. The deb and the rpm ask for the administrator's password.
- Any other build (from source, the smoke test's) has no updater and says so in Settings.

`apps/desktop/src-tauri/tauri.update.conf.json` is what an installer has over `tauri.conf.json`:
the updater, its public key and the command line. `release.mjs update-config` stops the build when
it has no public key, does not ask for signed versions, turns on an option that weakens the
check, or looks outside this repository's releases.

## The update key

A release needs it, and there is none yet. Whoever has its private half can give an update to
every installed copy, and without it no copy can be updated again: only an owner makes it, on
their own computer, and keeps it and its password offline too.

Do this in order. The environment goes before the key: GitHub makes one that does not exist as
soon as a workflow names it, with no rule, and a key put there could be read from any branch. The
workflows check its rules first and stop, so that they never make it themselves
(`.github/scripts/signing-environment.mjs`).

1. In the repository, **Settings → Environments → New environment**, with the name
   `release-signing`. If it is there already, open it: what follows has to be so before it has
   any secret.
2. In it, tick **Required reviewers**, add who may approve a release, and **Save protection
   rules**. One of them is enough to approve it. **Prevent self-review** changes nothing here: it
   is a workflow that starts the release, not whoever pushed the tag.
3. Untick **Allow administrators to bypass configured protection rules**, and save.
4. In **Deployment branches and tags**, choose **Selected branches and tags**, and add one rule:
   the branch `main`. No other, and no tag.
5. In any folder of your own computer, `npx @tauri-apps/cli signer generate -w
   spelaionapi-update.key`. It asks for a password, and writes the private key there and the
   public one in `spelaionapi-update.key.pub`.
6. In the environment, **Add environment secret** twice: `RELEASE_UPDATE_KEY`, with everything
   that the private file has, and `RELEASE_UPDATE_KEY_PASSWORD`. In the environment, and not in
   the secrets of the repository, which every branch can read.
7. Put what the `.pub` file has in `pubkey` of `tauri.update.conf.json`, in a pull request.
8. Once that is on `main`, run **Update key check** there, and approve it: it signs a file with
   the secret and verifies it with the public key of the app.

### Who has the key while a release is made

Building the app runs code of hundreds of packages, each with its own authors: the build script of
any crate, and the page's tools. Tauri leaves the key of its environment within their reach. So the
builds are given no secret, and the key is only in a job of its own, `sign`:

- It takes the installers as files, and runs none of them. It has no copy of the repository and
  installs no package.
- It signs with Tauri's command line, downloaded from its release and checked against the SHA-256
  that is in the workflow. To change its version, change both in `release.yml` and in
  `update-key-check.yml`, with the digest that GitHub shows for that file.
- Another job checks each signature against the public key of the repository.

The builds start from nothing too. CI keeps in `main` what the dependencies compile to
(`caches.yml`), and nobody signs a cache: whoever read a bad one would build with it. So
`cache-mode: none` in `release.yml` has GitHub give a release no way to read them.

The first time that `main` gets `caches.yml`, run it by hand right after the merge: Actions, Caches,
"Run workflow", on `main`. From that moment the pushes to `dev` save no cache for Linux or Windows,
and its schedule can take four hours or more to start: until then nobody would save them.

`apps/desktop/scripts/signing-workflows.test.mjs` fails when any other job of any workflow has a
secret or an environment, when the one that signs runs something else, when the rules of the
environment are not checked first, and when a release can read a cache. What this does not stop is
a package that puts something of its own in the program: what gets into it is looked at when the
dependencies change (`deny.toml`).

## Signing by Windows and by Apple

Not done: it waits for the owners' certificates. Until then the installers work and the systems
warn:

- **Windows** says "Windows protected your PC": **More info**, then **Run anyway**.
- **macOS** blocks the first start: **System Settings → Privacy & Security → Open Anyway**, or on
  macOS 12 to 14, Control-click the app and **Open**.

When there are certificates, they are worth as much as the update key: they go in a job that builds
nothing, as `sign` does, and never to `tauri build`. That job comes before `sign`, since
certifying a file changes it and its update signature would no longer match.

## Rehearsing

A pull request that changes the workflow, its scripts, the app's configuration or the update code
runs all of it but the last job, with no secret and with keys that are made on the runners and go
with them. So does **Run workflow** on any branch, with its fields empty. Nobody has to approve it,
and it says whether a release would stop at the rules of the environment. The installers stay for
14 days as the run's artifacts.

What it checks, and a release too:

- **Windows**: installs it in silence, looks for DLLs that a new Windows does not have, runs
  `spelaionapi --version`, starts the app and looks for its window, and uninstalls it.
- **macOS**: on a Mac of each architecture, takes the app out of the dmg, checks its architecture,
  its signature and the oldest macOS that it asks for, runs the command line and starts the app
  (`apps/desktop/scripts/start-on-mac.sh`). Both are built on Apple Silicon, which is much quicker.
- **Linux**: in new containers of Ubuntu 22.04, Debian 13, Fedora and Ubuntu 24.04, which have
  nothing but a virtual display (`apps/desktop/scripts/start-in-container.sh`).
- **Updates**: each signature against the public key: in a release the one in the repository, and
  in a rehearsal the one of the key that signed it.

What refuses a bad update is tested on every pull request, with no app built (the tests of
`src-tauri/src/update.rs`). What no run shows: a person at a real screen, and an installed copy
that finds an update, installs it and starts as the new version. Try that by hand on each system
before a release that changes how the app updates, and with the second release of all.
