# ADR-016: Secrets from a company's secret store

- **Status:** Proposed. @petilolz said yes on 2026-12-30, for SpelaionDB and SpelaionSSH too, whose
  references these are. It waits for @frglez
- **Date:** 2026-12-29
- **Work item:** API-96
- **Changes:** ADR-001 and ADR-002, with one more secret reference and one more shared file. The
  rest of both holds

## Context
Many companies keep their secrets in HashiCorp Vault, AWS Secrets Manager, Azure Key Vault or Google
Secret Manager. Today they can only be reached with `cmd:`, which runs a program. A team's folder
cannot have it (ADR-001), so each person writes an environment of their own.

A reference that runs nothing could be in a team's file. But it would say to which server the person
signs in and which secret is read with their permissions, and that file comes from whoever can push.

## Decision

### The team says which secret; the person, where and as whom
- **`store:<store>/<path>`, with `#<field>` when a secret has several,** is a reference as the
  others. It does not say which product it is, nor its address.
- **`secret-stores.toml`, in the personal folder, says what each store is.** It is a new file,
  shared by the three products and read by `spelaion-files`. A team's folder has none: a `check`
  refuses it there.
- **A team's file reads nothing of a store until the person says which paths it may,** in `teams`.
  Without it, the reference works only in their own environments.
- **A team's environment that uses one needs `hosts`.**

```toml
# .spelaion/environments/production.toml
schema_version = 1
name = "Production"
env = "prod"
hosts = ["api.shop.example"]

[variables]
base_url = "https://api.shop.example/v2"
api_token = { secret = "store:company/secret/shop/production#api_token" }
```
```toml
# secret-stores.toml, in the personal folder
schema_version = 1

[stores.company]
type = "vault"
address = "https://vault.shop.example"
sign_in = "env:VAULT_TOKEN"
teams = ["secret/shop/*"]
```

### Reading one
- `type` is `vault`, `aws`, `azure` or `google`. Each one is its own piece of work, and Vault goes
  first: it is one HTTP request with a token.
- **Signing in is the person's, before:** `sign_in` is another reference (`env:`, `keychain` or
  `prompt`), or the file where the maker's own tool leaves its session. We run no program and open
  no page to sign in.
- With no session, the send stops and says how to start one with that tool.
- The value is kept in memory until the app closes, at most, and is hidden everywhere as the others
  are.
- The store's server is always verified. No file turns that off.

## An earlier version
`store:` is no reference that it knows: the environment does not load, and says so without repeating
the text. It does not look at `secret-stores.toml`. In the siblings, a connection with one does not
load either: **the three have to read it before any of them writes it** (ADR-001).

## In a review
A reference is shown whole, as today: `store:company/secret/shop/production#api_token`. One that
changes to another secret is one line.

## What someone would try
- **To read another secret with the permissions of whoever sends,** and take it to their server: the
  path is not in the person's `teams`, and nothing is read. If it is, the reference is a change to
  review, and `hosts` says where it may go.
- **To have the person sign in to a server of theirs,** and get the token: no file of a team has an
  address.
- **To write a path that leaves the ones allowed,** with `..` or an encoded `/`: it is compared once
  it is resolved, and those are refused.
- **To fill the store's record with readings:** a secret is read only for a send that somebody asked
  for.

## Alternatives
- **`vault://…`, `aws-sm://…`, each with its address.** What the makers' documentation has, but it
  is the team that would choose the server where the person signs in.
- **Only in a person's own environments.** Safe and simpler, and it can be the first step: it is
  this ADR without `teams`. It leaves each person copying the team's environment.
- **Staying with `cmd:`.** It works today for whoever writes it, and is what to use until this is
  done.
- **The makers' libraries.** They sign in in every way there is, and each brings many dependencies
  to three programs. To be looked at for AWS, whose sign-in is the hardest.
- **Encrypted secrets in the repository.** API-98, not decided: they stay in git for ever.

## Tested
- That `store:` is refused today, as anything that is not a reference, was read in `spelaion-files`
  (`reference.rs`). Its message for `vault:` says already that it is not supported.
- The environment of the example is accepted by today's JSON Schema, which does not look inside
  `secret`.
- **Not tested:** any of the four, nor whether Azure and Google leave a session that can be read
  with no program of theirs. If they do not, those two stay with `cmd:`.

## Not decided
- Reaching a store through a network profile, for one that is only seen from inside a company's
  network.

## Revisit if
- Two of the four cannot be done without running a program.
