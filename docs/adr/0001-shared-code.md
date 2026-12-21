# ADR-001: What the three products share: `spelaion-common`

- **Status:** Accepted (2026-12-21, by @frglez)
- **Date:** 2026-12-21
- **Work item:** API-1
- **Affects:** SpelaionSSH's ADR-003 (the transport is a crate of its repository), superseded in
  that part by SSH-309; SpelaionDB's own SSH and configuration code, decided in SDB-560

## Context
SpelaionAPI needs two things its siblings already have: a way through proxies and SSH hops, and
the files a team shares in `.spelaion/`. Today each product has its own copy of both. This was
read in the two repositories on 2026-12-21 (SpelaionSSH `2fbe733`, SpelaionDB `c3fbc774`).

**The transport is ready to leave.** SpelaionSSH's `spelaion-transport` depends on no other
crate of its repository, except `spelaionssh-testing` in its tests. It started as a copy of
SpelaionDB's `spelaion-ssh`. Since 2026-12-01 it has had 51 commits, and SpelaionDB's crate 9.

**The code of the shared files is not.** In both products it is tied to that product's own
model: reading, resolving and trusting take a `Config` of connections or of servers. SpelaionSSH
mirrors SpelaionDB's structures by hand, "field for field".

**The hand-made mirrors have already come apart.** Both cases were found by reading the code;
neither was reproduced in the apps:

1. *Environment types.* SpelaionDB writes `confirm_agent_writes` and `waive_smart_commit` in
   `connection-types.toml`. SpelaionSSH's mirror has neither field and refuses unknown ones, so
   the whole file fails to load, and with it every server that has an environment type.
2. *Keychain names.* SpelaionDB's ADR-113 names a repository's entries `repo:<root>//…`.
   SpelaionSSH still reads `repo:<root>/…`, so a bastion's password in a team folder is no
   longer typed once for both products.

A third copy would make this worse, in the code where a mistake costs a password.

## Decision

### 1. A repository of its own, with two crates
`spelaion-dev/spelaion-common`, public, Apache-2.0. It depends on no product.

| Crate | Holds | Starts from |
|---|---|---|
| `spelaion-transport` | Proxies, hops, authentication, host keys, the authenticated connection and the byte stream | SpelaionSSH's crate, as it is |
| `spelaion-files` | The shared files, below | SpelaionSSH's modules, checked against SpelaionDB's |

`testing/support` and the bastions of `testing/docker` go with them, so the original tests run
there.

### 2. What `spelaion-files` holds
- **The formats, whole:** `tunnels/*.toml`, `connection-types.toml` and `user.toml`, with every
  field of every product, their validation and their JSON Schemas. A product ignores a setting
  it has no use for; it never fails on one.
- **Variables:** `${user.name}`, `${env:NAME}` and `$$`.
- **Secret references** and the name of the keychain entry each one reads, with SpelaionDB's
  ADR-111 and ADR-113 as the rule.
- **Reading a secret:** the system keychain, and running `op` or a `cmd:` with a time limit.
  Asking the person stays in each product.
- **Trust:** taking a snapshot, comparing it, and saying what changed field by field.
- **Atomic writes** that keep a file's comments and order.

### 3. What stays in each product
- Its own items: connections, servers, requests, environments, and their imports.
- What a setting means there. The crate says a type has `confirm_data_changes`; SpelaionAPI
  decides that this covers every method but GET, HEAD and OPTIONS.
- **Its trust file.** `trusted-workspaces.toml` and `ssh/trusted-folders.toml` have different
  shapes and count hops differently. Each product gives the crate its snapshots and keeps
  storing them as it does, so a folder already trusted stays trusted.
- **Who may run a program from a team folder.** SpelaionSSH refuses `op://` and `cmd:` there;
  SpelaionDB allows them once the folder is trusted. The caller must say which: there is no
  default. SpelaionAPI refuses them, as SpelaionSSH does.
- AWS SSM, Kubernetes and the local-port tunnel, which are SpelaionDB's.
- The interface, which is copied for now (API-37).

### 4. Versions
- One version for the whole repository, in tags `vX.Y.Z`. Before 1.0, a change that breaks a
  caller raises the minor. Nothing is published on crates.io.
- Products depend on a tag, as our plugins take their SDK (SpelaionDB's ADR-042).
  `Cargo.lock` pins the commit, and CI builds with `--locked`.
- Tags are protected: nobody moves or deletes one.
- Each product's `deny.toml` keeps `unknown-git = "deny"` and allows this one address:

  ```toml
  [sources]
  unknown-git = "deny"
  required-git-spec = "tag"
  allow-git = ["https://github.com/spelaion-dev/spelaion-common"]
  ```

- **A new field in a shared file is read before it is written.** All three products release a
  version that reads it before any of them writes it. This is the rule that was missing.

### 5. Who approves
@petilolz and @frglez own the repository's security files, and one approves the other's
changes. These are the whole transport's authentication, host keys and log; secrets and
references; trust; `deny.toml`; and CI. Taking a new version is an ordinary pull request in each
product, except for the first, which changes its `deny.toml`.

### 6. Until everyone has moved
- **Order:** SpelaionAPI, then SpelaionSSH as soon as the first version is tagged, then
  SpelaionDB. SpelaionSSH goes early because its transport changes the most: every week of
  waiting is more to reconcile.
- **From the first tag, `spelaion-common` is where the shared code changes.** The old copies
  receive fixes only.
- **A fix** opens an item in each product that still has a copy, linked from the pull request.
- **A security fix** is merged in every product that has the code before it is made public.
- The README records the commit each file came from, and which products still hold a copy.

## Alternatives
- **Depend on `spelaion-transport` by tag, inside SpelaionSSH's repository.** The cheapest, and
  enough for the transport alone. But the shared files would live in one product's repository,
  behind its owners, its releases and its CI, and SpelaionDB would depend on a sibling
  application.
- **One repository for the three products.** No versions to manage, but it joins three release
  cycles and undoes SpelaionDB's ADR-042.
- **Another copy.** Fastest today. The context shows what two copies did in three weeks.
- **Share only the transport.** Leaves the hand-made mirrors, which are what has failed.

## Consequences
- A change to shared code takes two pull requests: one there and one in the product.
- API-5 is more than moving files. The transport moves as it is, but the shared files have to
  be separated from SpelaionSSH's `Config` first. The two can be tagged one after the other, so
  the transport does not wait.
- The two differences in the context need fixing in SpelaionSSH now, without waiting for this.
- Someone who works on shared code and a product needs both checkouts.

## Not verified
- That `cargo deny` accepts the configuration above with our versions. API-5 checks it first.
- That SpelaionDB's tunnel can sit on the shared transport unchanged. SDB-560 answers it.

## Revisit if
- Most changes to `spelaion-common` turn out to serve a single product.
- Someone outside the family wants to use the crates: then crates.io, and a stable interface.
