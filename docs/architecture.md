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
| `crates/spelaionapi-core` | The core. Today, its version. |
| `apps/cli` | The `spelaionapi` command. Today, `--version`. |
| `testing/docker` | The servers tests run against: HTTP, HTTPS and a route of two bastions. Its README says what each is for. |

A new crate is added by the item that needs it, with its row here.
