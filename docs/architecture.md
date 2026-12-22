# Architecture

Rust, Tauri 2, React and TypeScript, SQLite and TOML: the stack of SpelaionDB and SpelaionSSH.

## The shape
```text
apps/desktop    apps/cli    crates/spelaionapi-mcp      thin adapters
        \           |           /
           crates/spelaionapi-core                      everything they share
```

The core owns every lifecycle and every security decision. An adapter turns what a person or an
agent asks into a call to the core, and shows what it answers. The core never depends on Tauri.

## What exists today

| Where | What |
|---|---|
| `crates/spelaionapi-core` | The core. Today, the person's settings: where they live, reading, checking and saving them without losing what the person wrote in the file. |
| `apps/cli` | The `spelaionapi` command. Today, `--version`. |
| `apps/desktop` | The page of the app, in React. Its `README.md` says how to run it; [`ui-guidelines.md`](ui-guidelines.md), how it looks. |
| `apps/desktop/src-tauri` | The app itself, in Tauri 2: its window and the commands the page calls. |
| `apps/desktop/macros` | `#[command]`: a Tauri command that answers with an error when it panics, instead of never. |
| `testing/docker` | The servers tests run against: HTTP, HTTPS and a route of two bastions. Its README says what each is for. |
| `spikes` | Throwaway code behind an ADR's evidence. Each is its own Cargo workspace: the product never depends on one, and CI does not build them. |

Two crates come from [`spelaion-common`](https://github.com/spelaion-dev/spelaion-common), by tag
([ADR-001](adr/0001-shared-code.md)): `spelaion-transport`, the proxies and SSH hops, and
`spelaion-files`, the files a team shares with the other products. The core depends on both; only
a test uses them yet.

A new crate is added by the item that needs it, with its row here.
