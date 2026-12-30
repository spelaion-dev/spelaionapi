# SpelaionAPI — rules for agents

An open-source (Apache-2.0) desktop HTTP client for teams, with an MCP server. **All the code
is written by an agent and nobody reviews it line by line**: the compiler, the tests and CI are
the only reviewer. Write accordingly.

## Before touching anything
- Read `docs/architecture.md`. Use `docs/adr/README.md` to find and read the decisions that
  govern what you touch. ADRs rule: if a change contradicts one, do not make it; propose a new
  ADR that supersedes it, and stop that part until an owner accepts it.
- Current state: the "Status" of `README.md` and the Plane modules. This file does not repeat
  it, so it cannot go stale.
- Everything in the repository is in English: code, comments, docs, tests and commit messages.
  The interface's texts are in English and Spanish, both, from the first screen.

## Branches
Several people and agents work at the same time: nobody pushes to `dev` or `main`.
- The repository is public: `spelaion-dev/spelaionapi`. Pull requests target `dev`; `main`
  receives releases from `dev`.
- **One task, one short branch**, named after who works on it and what
  (`paco/api-7-send`, `claude/…`), from an up-to-date `dev`. Never work on someone else's
  branch, and never stack one pull request on another.
- **Fetch before starting and before pushing**, and rebase on `origin/dev`. Never force-push a
  branch someone else uses.
- **Sign off every commit** (`git commit -s`): it certifies the Developer Certificate of
  Origin.
- **Commit subjects go into the release notes as they are.** Keep the work item's identifier
  out of them: it goes in the pull request's description.
- **Merging** goes through `dev`'s merge queue, once "CI passed" is green. The queue tests the
  pull request again on top of the current `dev` and rebases it in. Never merge with `--admin`
  or bypass the protection in any other way.
- **Security files need a person:** a pull request that touches a file listed in
  `.github/CODEOWNERS` waits for an owner who is not its author.
- To release, a pull request `dev` → `main`, merged with a merge commit; then `docs/releasing.md`.

## Work tracking
The tracker is **Plane**: workspace `spelaion`, project `spelaionapi`, identifier `API`
(agents reach it through the `plane` MCP server). GitHub issues are for reports from people
outside the team.
- Each release is a module. Labels give the type, the area and the size (S / M / L);
  `adr-needed` marks a decision.
- **Before starting:** assign the item to yourself and move it to In Progress. Its
  "Constraints" and "Done when" are part of the task.
- **"Needs: API-n"**, the last line of a description, lists what must be done first.
- **Opening the pull request:** move the item to In Review, and link each from the other.
  **Merged:** Done. Dropped: Cancelled, with why.
- Work found along the way becomes a new item in Backlog, not part of the current pull
  request.
- "Decide: …" items end in an ADR, in `docs/adr/`, never only in Plane.

## Non-negotiable rules
- **The core does not depend on Tauri.** The app, the CLI and the MCP server are thin adapters.
- **All security lives in the core or below it**: secrets, trust, guarded environments, agent
  access, the audit. Never in React or in a Tauri command.
- **A request is sent only because someone asked for it, and once.** Nothing is ever sent again
  on its own: not after a cut connection, not by the HTTP library.
- **Secrets are never written** to files, logs, history, errors or MCP results. The one exception
  is the cookies that a person chooses to keep, encrypted (ADR-018).
- **A credential goes only where it was meant to**: never to another host through a redirect,
  nor to another environment.
- **Nothing of a team folder is sent until it is trusted and unchanged.** A repository's file
  never chooses a program to run, never turns TLS verification off and never turns agent access
  on.
- **Files shared with SpelaionDB and SpelaionSSH keep their format**: never add a field to one,
  and keep what you do not read when you edit one.
- **Agents get nothing by default.** Every call is audited before its result is returned.
- **A changed SSH host key is a blocking error**, never a warning accepted with one click.

## Rust style
- Concurrency with actors: tokio tasks that communicate through channels with owned data. Do
  not hold `Mutex` guards across `.await`.
- No lifetimes in public APIs; use owned types (`String`, `Arc<…>`).
- No `unsafe`: the workspace forbids it.
- Errors with `thiserror` in libraries and `anyhow` only in binaries. A message names what
  failed in the person's terms.
- Exhaustive `match` over our own enums: no `_ =>` that hides new variants.
- A lifecycle is one enum owned by the core, with its transitions in one place: no flags or
  `Option`s that together mean a state, no status as text.

## Frontend style
- React + strict TypeScript. Types that cross from Rust are generated, not handwritten.
- A response's body never goes into React state: it lives in the core and is read in windows.
- A state the core has is read as its generated type, never rebuilt from events or flags.
- No text written in a component: every text has a key in English and Spanish.

## Before calling something done
- `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`.
- `cargo test --workspace`, and `cargo test -p spelaionapi-desktop --lib`, which it leaves
  out. A test that was skipped does **not** count as tested.
- `cargo deny check` if dependencies change.
- A change to a security barrier has tests that try to get around it.
- If something could not be tested, say so in the pull request.

## What can be tested, and where
- Windows 11 is the main machine, with Docker and WSL.
- macOS is built and tested only on GitHub's runners, on each push to `dev` and `main`.
- Several sessions may build at once: use `CARGO_BUILD_JOBS=4`.
