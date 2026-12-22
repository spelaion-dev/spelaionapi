# ADR-002: The schema of requests and environments

- **Status:** Accepted (2026-12-22, by @frglez)
- **Date:** 2026-12-22
- **Work item:** API-3
- **Builds on:** ADR-001 (the shared files); SpelaionDB's ADR-029 (environment types), ADR-111
  and ADR-113 (keychain names); SpelaionSSH's ADR-017 (its own files beside the shared ones)

## Context
A team keeps its requests and environments in git, in the `.spelaion/` folder it may already
share with SpelaionDB and SpelaionSSH. They are read in pull requests, edited by hand and by the
app, and merged. A file from a repository is also an attack: whoever changes a URL can take
someone's token elsewhere.

Both siblings refuse a field they do not know, so nothing can be added to a shared file. How
they treat directories they do not know was tested with the example below (see "Tested").

## Decision

### Where files are
| | Team folder (`.spelaion/`) | Personal folder (`spelaion/`) |
|---|---|---|
| SpelaionAPI's own | `apis/`, `environments/` | `apis/`, `environments/`, and everything under `api/` |
| Shared, never given a field | `tunnels/`, `known_hosts`, `connection-types.toml` | the same, and `user.toml` |
| The siblings', never read | `connections/`, `servers/`, `clusters/` | the same, `ssh/`, `db/`, `trusted-workspaces.toml` |

- `apis/<collection>/…/<request>.toml`: one file per request; directories are the tree's folders,
  and the first level are the collections. A request's id is its path without the extension.
- `_folder.toml` in any of those directories: defaults for everything below. No other name that
  starts with `_` is read.
- `environments/<name>.toml`: one file per environment, with no subfolders.
- **No request, environment or body file is named `agents.toml` or `tools.toml`**, in any case:
  `spelaionssh check` fails on those names anywhere in `.spelaion/`. The app picks another file
  name, and the request's `name` is still what the person wrote.
- `api/`, in the personal folder only, holds this person's state: trust, agent access, settings
  and the local store. Agent access has no place in a team folder, so one cannot turn it on.

### A complete example
```toml
# .spelaion/connection-types.toml (shared, in SpelaionDB's format)
schema_version = 1

[types.staging]
name = "Staging"
tone = "amber"
confirm_data_changes = true
```
```toml
# .spelaion/tunnels/bastion-eu.toml (shared, in SpelaionDB's format)
schema_version = 1

[[hops]]
host = "bastion.shop.example"
user = "${user.ssh_user}"
```
```toml
# .spelaion/environments/local.toml
schema_version = 1
name = "Local"
env = "dev"

[variables]
base_url = "http://localhost:8080"
api_user = "demo"
api_token = { secret = "prompt" }
```
```toml
# .spelaion/environments/production.toml
schema_version = 1
name = "Production"
env = "prod"
tunnel = "bastion-eu"
# This environment's secrets go to these hosts and nowhere else.
hosts = ["api.shop.example"]

[variables]
base_url = "https://api.shop.example/v2"
api_user = "${user.shop_user}"
api_token = { secret = "keychain" }
```
```toml
# .spelaion/apis/shop/_folder.toml
schema_version = 1
name = "Shop"
base_url = "{{base_url}}"
headers = [
  { name = "Accept", value = "application/json" },
  { name = "X-Requested-By", value = "{{api_user}}" },
]

[auth]
type = "bearer"
token = "{{api_token}}"
```
```toml
# .spelaion/apis/shop/orders/search.toml
schema_version = 1
name = "Search orders"
description = "By status. Repeat `status` for more than one."
method = "GET"
url = "/customers/{customer}/orders"
query = [
  { name = "status", value = "open" },
  { name = "status", value = "paid" },
  { name = "from", value = "2026-01-01", enabled = false, description = "Inclusive" },
  { name = "expand" },
]

[path]
customer = "42"

[options]
timeout = 30
```
```toml
# .spelaion/apis/shop/orders/create.toml
schema_version = 1
name = "Create an order"
method = "POST"
url = "/orders"
headers = [
  { name = "Idempotency-Key", value = "test-1" },
  # Not sent, and neither is the folder's.
  { name = "X-Requested-By", enabled = false },
]

[body]
type = "json"
text = '''
{
  "customer": 42,
  "requested_by": "{{api_user}}"
}
'''
```
```toml
# .spelaion/apis/shop/orders/import.toml
schema_version = 1
name = "Import orders"
method = "POST"
url = "/orders/import"

[body]
type = "json"
file = "import.body.json"
```
```json
// .spelaion/apis/shop/orders/import.body.json
[{ "customer": 42 }, { "customer": 43 }]
```

### A request
| Field | |
|---|---|
| `schema_version` | `1` |
| `name`, `description` | For people. `name` defaults to the file's name |
| `method` | A literal, never a variable: what a guarded environment asks about must be in the file |
| `url` | Relative to the folder's `base_url` when it starts with `/`; otherwise whole. A `?` or `#` in it is an error: the query has one place |
| `[path]` | The value of each `{name}` in `url`, encoded as one segment. One missing or left over is an error |
| `query`, `headers` | Ordered rows |
| `[auth]` | `none`, `basic` (`username`, `password`), `bearer` (`token`) or `api_key` (`name`, `value`, `in` = `header` or `query`) |
| `[body]` | Below |
| `[options]` | `connect_timeout` and `timeout` (the whole send) in seconds; `follow_redirects` (default `true`) |

**Rows** are inline tables, one per line, so a changed row is one line of a diff: `name`, `value`,
`enabled` (default `true`) and `description`. Order and repeated names are kept. Values are
written decoded and encoded when sent. A query row with no `value` is sent as `name`, with no
`=`; one with `value = ""` as `name=`.

**Body**, by `type`:

| `type` | |
|---|---|
| `json`, `xml`, `text` | `text`, or `file`. The type gives the `Content-Type`, unless a header does. `text` is sent with LF line ends, whatever git did to the file |
| `form` | `fields`: rows |
| `multipart` | `parts`: rows, where `file` may take the place of `value`, with an optional `content_type` |
| `file` | `file`, any bytes |

- A body file is sent byte for byte. Its path is relative to the request's file. In a team folder
  it must stay inside its collection: an absolute path, one that leaves with `..` or one that
  leaves through a link is refused. Otherwise a pull could send someone's private key.
- For a file each person has in another place, the person picks it for that send, and the path is
  not saved in the team's file.

Reserved, and fixed by their items: `[capture]` (API-24), the type `oauth2` (API-23), and an
environment's `[tls]` (API-27).

### What a folder gives
`_folder.toml` has `name`, `description`, `base_url` (whole), `headers`, `[auth]` and `[options]`.

- **`base_url` and `[auth]`:** the nearest one wins, whole. Two levels never mix into one
  credential. `type = "none"` stops an inherited one.
- **`[options]`:** field by field, the nearest wins.
- **`headers`:** all of them, from the outside in. A level's rows for a name, whatever its case,
  replace every inherited row of that name, disabled rows too: that is how one is turned off.
- **An inherited secret stays with its folder's `base_url`.** If the request ends up at another
  scheme, host or port, the send stops and says so; the request can have an `[auth]` of its own.
- A header `Authorization` together with an `[auth]` other than `none` is an error that names
  both files.

### An environment
| Field | |
|---|---|
| `schema_version`, `name`, `description` | As above |
| `env` | An environment type: its badge and what asks first |
| `tunnel` | A network profile. Absent, a direct connection |
| `hosts` | Where its secrets may go: `host`, `host:port` or `*.domain` (any depth, not the domain itself). Without a port, any port. Absent, no limit beyond the other rules |
| `[variables]` | Each one a text or `{ secret = "…" }` |

- **Secrets are written only here**, as references. In a request or folder, `token`, `password`
  and an API key's `value` must contain a variable: a literal one is an error. A literal
  `Authorization` or `Cookie` header is a warning of `spelaionapi check`.
- **References** are the family's: `keychain`, `keychain:<name>`, `prompt`, `env:<VAR>`, `op://…`
  and `cmd:<command>`. The last two start a program and are refused in a team folder (ADR-001).
- **A variable's own keychain entry** is `repo:<canonical root>//environment/<environment>/<variable>/value`
  in a team folder and `~/environment/<environment>/<variable>/value` in the personal one.
  Ending in `/value`, it is never the siblings' own entry, whose names end in `/password`. The
  environment is in the name, so one environment never reads another's.
- **`hosts` is optional**, so a first environment is two lines. Agents will need it (API-33): with
  no list, an environment cannot be opened to them.
- **Which environments a request can use:** its own folder's and the personal ones. A personal
  request can use any open one. A team's request never uses another team's. Two with the same
  name are both shown with where they come from, never merged.

### Variables
- **`{{name}}`** in any value of a request or folder, except `method`, names and descriptions. It
  is a variable of the active environment: letters, digits, `_`, `-` and `.`, with no spaces.
- **`${user.name}`, `${env:NAME}` and `$$`**, only in an environment's `tunnel`, `hosts` and
  `[variables]`. In a request, `$` is a plain character.
- Each is replaced once: what a value contains is never read as another variable.
- A variable with no value stops the send and is named. So does any other `{{`: a mistyped
  variable is never sent as text. A `text` body that needs `{{` sets `variables = false` in
  `[body]`. Body files have no variables.
- In a query, form or path, a value is encoded after replacing. In a JSON body it goes in as it
  is, with no quotes added. A line break in a header's value stops the send.

### Every file
- An unknown field is an error with its line. A file that does not load is shown beside the rest,
  which still loads. Nothing below a `_folder.toml` that does not load is sent.
- `schema_version` goes up only when something already written changes meaning. A newer one is
  refused and never rewritten. An older app also refuses a field added later: a team updates
  before it uses one.
- Saving changes only the lines that changed, atomically, and keeps comments and order.
- JSON Schemas are generated from the Rust types and checked by a test. A file may name its own in
  a `#:schema https://spelaion.dev/schema/api/…` comment.
- File names must work on Windows, macOS and Linux. `spelaionapi check` reports two that differ
  only in case.

### Trust
Pinned: every request, `_folder.toml` and environment, all but `name` and `description`; every
body file, by its content; and the shared files an environment uses. A request is sent only when
it, every folder above it, its environment and what that one names are as trusted. API-29 builds
it.

## Alternatives
- **One file per collection**, as Postman's export. Two people who add a request conflict, and a
  review shows one large file.
- **`.http` files**, or Bruno's format. Known by other tools, but neither has our environments,
  routes and types, and each needs a parser and a writer that keeps comments. We have both for
  TOML. An export to `.http` stays possible.
- **`[[query]]` and `[[headers]]` tables.** Four lines a row: a request with ten headers does not
  fit on a screen.
- **`${name}` in requests too.** One syntax, but `$` is common in bodies, and a request could then
  read a person's system variables. `{{name}}` is also what people know from Postman.
- **Secrets in requests and folders.** Then the environment no longer says where a credential
  goes.
- **Entries named `api-repo:…`**, as SpelaionSSH's `ssh-repo:…`. The siblings do not refuse that
  prefix in a reference written by hand; `repo:` and `~/` they already do.
- **`hosts` required with any secret.** Safer, but it makes the first token harder, and trust
  already shows a changed URL.

## Tested
On 2026-12-22, on Windows, the example above was extracted from this file and checked:

| | SpelaionDB 0.22.0 | SpelaionSSH 0.9.1 (`b88bf08`) |
|---|---|---|
| `check --strict`, with a connection and a server that use the shared files | No problems | No problems |
| The same without `apis/` and `environments/` | The same result | The same result |
| With a request and an environment that are not even TOML | No problems | No problems |
| With requests named `agents.toml` and `tools.toml` | No problems | **Two errors** |

SpelaionDB also lists the same connections with and without the two directories. Reading the code
of both agrees: they load only the directories they know by name, but both `check`s walk all of
`.spelaion/` looking for private keys, and SpelaionSSH's for those two names.

This was done once, by hand: nothing here would notice if a sibling changed. A test for it
belongs in each sibling's repository, where a change would break it.

## Consequences
- A request that is renamed or moved is another one: its history and its trust start again.
- A variable can be used by every collection, so a repository with two APIs names them apart
  (`shop_token`, `billing_token`).
- The tree is in alphabetical order.
- A body file with a private key in it fails the siblings' `check`, as it should.

## Not decided
- An order for the tree chosen by the team.
- Variables of a collection, with no environment.
- Sending a query value already encoded, for servers that want it their way.

## Revisit if
- Imports from Postman (API-31) or OpenAPI (API-32) lose something common that this cannot hold.
- A shared file changes format: ADR-001 says how.
