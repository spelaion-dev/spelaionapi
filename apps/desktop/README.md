# The desktop app

Tauri 2 (`src-tauri/`) around a React page (`src/`). It is a thin adapter: what it knows comes
from `spelaionapi-core`. How it looks is in [`docs/ui-guidelines.md`](../../docs/ui-guidelines.md).

## Running it
Node 24 and Rust stable. On Linux, also the libraries that the `rust` job of
`.github/workflows/ci.yml` installs.

```bash
npm ci
```

| Command | What it does |
|---|---|
| `npm run tauri dev` | The app, reloading as the page changes |
| `npm run build` | The checks, the tests, the types and the page |
| `npm run bindings` | Writes `src/bindings.ts` from the Rust types; run it when a command changes |
| `npm run smoke:build`, then `npm run smoke` | Builds the real app and drives it as a person would |

The settings are in `api/settings.toml` of the person's folder. `SPELAION_USER_DIR` moves that
folder: set it to try things without touching your own.

## Where it comes from
The interface is the family's, copied until a shared package exists:

- the shell, the settings, the checks and the smoke test's drivers from SpelaionSSH, at `a854f14`;
- the code editor from SpelaionDB, at `1057086c`.

A fix to one of these pieces probably belongs in the other products too.

## Provisional
`src-tauri/icons/` holds the family's mark: SpelaionAPI has no logo of its own yet.
