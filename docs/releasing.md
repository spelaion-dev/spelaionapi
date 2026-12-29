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

The tag starts `release-tag.yml`, which starts `release.yml` on `main` with the tag and the
commit that was pushed. It refuses a tag that is not on `main`, that moved, or that differs from
the versions. It builds that commit, installs and starts what it built, and only then publishes:
the release is a draft until it has every file. Its notes are the tag's message and the subject
of each commit since the last tag; a version with a suffix (`v0.1.0-rc.1`) is a pre-release. When
the tag has a release already, the files are added to it and its notes and state stay. If that one
is a draft, which a run that failed halfway leaves, the run ends in red and says so: read it on
GitHub and publish it there.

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

1. In any folder, `npx @tauri-apps/cli signer generate -w spelaionapi-update.key`. It asks for a
   password, and writes the private key there and the public one in `spelaionapi-update.key.pub`.
2. In the repository's settings, make the environment `release-signing`, with one deployment
   rule: the branch `main`.
3. Give that environment the secrets `RELEASE_UPDATE_KEY`, with everything that the private file
   has, and `RELEASE_UPDATE_KEY_PASSWORD`.
4. Put what the `.pub` file has in `pubkey` of `tauri.update.conf.json`, in a pull request.
5. Once that is on `main`, run **Update key check** there: it signs a file with the secret and
   verifies it with the public key of the app.

## Signing by Windows and by Apple

Not done: it waits for the owners' certificates. Until then the installers work and the systems
warn:

- **Windows** says "Windows protected your PC": **More info**, then **Run anyway**.
- **macOS** blocks the first start: **System Settings → Privacy & Security → Open Anyway**, or on
  macOS 12 to 14, Control-click the app and **Open**.

The workflow uses these secrets of `release-signing` when they exist, and warns when they do not:

| Secret | What it has |
|---|---|
| `WINDOWS_CERTIFICATE`, `WINDOWS_CERTIFICATE_PASSWORD` | The code-signing certificate, a `.pfx` in base64, and its password |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD` | The "Developer ID Application" certificate, a `.p12` in base64, and its password |
| `APPLE_SIGNING_IDENTITY` | Its name: `Developer ID Application: Name (TEAMID)` |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | To notarize: the account, an app-specific password and the team |

## Rehearsing

A pull request that changes the workflow, its scripts, the app's configuration or the update code
runs all of it but the last job, with no secret and a key that is made on the runner and goes with
it. The installers stay for 14 days as the run's artifacts. So does **Run workflow** on any branch,
with its fields empty.

What it checks, and a release too:

- **Windows**: installs it in silence, looks for DLLs that a new Windows does not have, runs
  `spelaionapi --version`, starts the app and looks for its window, and uninstalls it.
- **macOS**: on a Mac of each architecture, takes the app out of the dmg, checks its architecture,
  its signature and the oldest macOS that it asks for, runs the command line and starts the app.
- **Linux**: in new containers of Ubuntu 22.04, Debian 13, Fedora and Ubuntu 24.04, which have
  nothing but a virtual display (`apps/desktop/scripts/start-in-container.sh`).
- **Updates**: each signature against the key that the build gave the app.

What refuses a bad update is tested on every pull request, with no app built (the tests of
`src-tauri/src/update.rs`). What no run shows: a person at a real screen, and an installed copy
that finds an update, installs it and starts as the new version. Try that by hand on each system
before a release that changes how the app updates, and with the second release of all.
