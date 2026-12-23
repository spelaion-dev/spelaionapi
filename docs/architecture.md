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
| `crates/spelaionapi-core` | The core. Today, the person's settings, and requests and folders as files (`collections`, [ADR-002](adr/0002-requests-and-environments.md)): reading and checking them, what a request takes from its folders and from which file, creating, moving and deleting them, and saving them without losing what a person wrote; and sending one (`send`, [ADR-003](adr/0003-http-client.md)): its states, its connections, the body it sends, read from its files as it goes, and each part's time, limit and error. An answer that points somewhere else is followed as `send/redirects.rs` says: to another scheme, host or port go no credential, no header that the person wrote, no body and no client certificate, that server is always verified, an address with a secret or a cookie that was sent is not followed there, and what the environment would ask about is not done. Each environment has its own cookies (`send/cookies.rs`), only in memory: they follow RFC 6265 with the prefixes and the public suffixes of browsers, but not `SameSite`, which is about pages; and one goes to any port of its host, as the RFC says. It reads a cURL command as text, and writes a request as one (`curl`), with what may be secret hidden unless the person asks for it (`secrets.rs`). An environment (`environments`) says what each variable is worth, where its secrets are read (`secret_values.rs`) and to which hosts they may go (`hosts_guard.rs`), and its type says what is asked before a send (`send_guard.rs`): the request that is asked about is inside the question, so no adapter has it without a yes. It also says which authorities are trusted, which client certificate is shown and whether the servers are verified (`tls_files.rs`), and a send says for itself that its server is not. Nothing of a team's folder is sent until the person has reviewed it, nor after it changed (`trust`): what a send uses, as it was read, and each file, by the name that is used and by the bytes that are sent, is compared with what they trusted, which is kept in `api/trusted-folders.toml` of the personal folder, without what looks to be secret by its name or its shape: one written in the repository where nothing says so, as in a variable called `db`, is kept there as it is; a send that is refused has the review inside, field by field, and a yes trusts what it shows and nothing else. What a team says of tunnels is not compared yet, since nothing goes through one. What a team shares is looked at whole by `check`, which reads the repository and nothing of the person's. It keeps the open tabs in `api/open-tabs.toml` of the personal folder (`open_tabs`), without what may be secret (`open_tabs/redacted.rs`) and for one running app at a time. Tabs that the page cannot even draw are put aside, in `api/open-tabs.old.toml`, so the app always opens. Who sends a request (`send/auth_secret.rs`) is written last, so what a folder gives goes only to its own server. What was sent is kept in `api/history.db` (`history`), in SQLite: `history/redacted.rs` hides what looks to be secret and every secret that was sent, in each way that `known_secrets.rs` knows to write it, before anything reaches the database; how much is kept has a limit, and the answers can be left out. An answer's body (`body`) stays there: in memory, or past 2 MB in a temporary file that the system deletes with it. It is read and searched in windows of rows, so no page has it whole, and what lays out JSON or XML to be read makes another body like it. |
| `schema` | The JSON Schemas of those files, for editors. Generated from the core's types: a test fails when they are not up to date, and says how to write them. |
| `apps/cli` | The `spelaionapi` command. Today, `--version` and `check`, which looks at a repository's `.spelaion/` for its CI or a pre-commit hook: it writes each problem as `file:line:column: error: …` and ends with 0 when the folder is well, 1 when it is not (with `--strict`, for a warning too) and 2 when it could not look. |
| `apps/desktop` | The page of the app, in React. Its `README.md` says how to run it; [`ui-guidelines.md`](ui-guidelines.md), how it looks. |
| `apps/desktop/src-tauri` | The app itself, in Tauri 2: its window and the commands the page calls. It keeps the sends of the open tabs (`sends.rs`), also the ones that wait for a secret or a yes, and tells the page each state of one, whole; what the page reads of an answer is in `answers.rs`, and of the cookies, whose values are given one at a time, in `cookies.rs`. It also keeps what each open request's file said (`requests.rs`): a tab saves only over what it was shown, and asks when the file says something else. When something moves, or a new request is saved in another folder, the tabs are told how they name the files of their bodies from then on. The page gives it the open tabs a second after they change at the most, and gets them back when the app starts (`open_tabs.rs`): that sends nothing. A send that ends goes to the history, though its tab was closed; one that is opened again (`history.rs`) is read by the page as any other answer. |
| `apps/desktop/macros` | `#[command]`: a Tauri command that answers with an error when it panics, instead of never. |
| `testing/docker` | The servers tests run against: HTTP, HTTPS and a route of two bastions. Its README says what each is for. |
| `spikes` | Throwaway code behind an ADR's evidence. Each is its own Cargo workspace: the product never depends on one, and CI does not build them. |

Two crates come from [`spelaion-common`](https://github.com/spelaion-dev/spelaion-common), by tag
([ADR-001](adr/0001-shared-code.md)): `spelaion-transport`, the proxies and SSH hops, and
`spelaion-files`, the files a team shares with the other products. The core depends on both; only
a test uses the first one yet.

A new crate is added by the item that needs it, with its row here.
