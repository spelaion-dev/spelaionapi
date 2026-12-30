# Contributing to SpelaionAPI

Thanks for wanting to help. Bug reports, ideas and pull requests are all welcome.

## Before you start
- **Read [`AGENTS.md`](AGENTS.md).** It holds the project's rules: what must never happen and
  what "done" means. It is written for AI coding agents, which write most of this code, and it
  applies to people just the same.
- **Decisions live in [`docs/adr/`](docs/adr/README.md).** If a change contradicts one, propose
  a new ADR instead of working around it.
- **Big changes:** open an issue first, so we can agree on the approach before you spend time
  on it.
- The maintainers plan their work in Plane; GitHub issues are where anyone else reports bugs
  and proposes ideas.

## Building and testing
With a stable Rust toolchain:

```bash
cargo build --workspace
```

The checks a pull request must pass:

```bash
cargo fmt --all --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

```bash
cargo test -p spelaionapi-desktop --lib
```

```bash
cargo deny check
```

Tests that need a real server use the ones in [`testing/docker`](testing/docker/README.md).

For the desktop app, in `apps/desktop` (its [`README.md`](apps/desktop/README.md) has the rest):

```bash
npm ci
```

```bash
npm run build
```

```bash
npm run smoke:build
```

```bash
npm run smoke
```

CI runs them on Windows and Linux for every pull request, and the Rust ones on macOS too for
each push to `dev` and `main`.

## Pull requests
- Pull requests target `dev`, one change each, with tests that would fail without it.
- **Sign off every commit** (`git commit -s`): the `Signed-off-by` line certifies the
  [Developer Certificate of Origin](https://developercertificate.org/), that you have the right
  to submit the change under the project's license. There is no CLA.
- Commit subjects go into the release notes as they are, so write them to be read there.
- One that touches a security file (`.github/CODEOWNERS`) also needs a maintainer's approval.

## Reporting problems
- **Bugs and ideas:** [open an issue](https://github.com/spelaion-dev/spelaionapi/issues/new).
- **Security problems:** never in a public issue. See [`SECURITY.md`](SECURITY.md).

By contributing you agree that your contribution is licensed under the
[Apache License 2.0](LICENSE).
