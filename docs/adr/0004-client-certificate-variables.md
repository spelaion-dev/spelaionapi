# ADR-004: `${…}` in an environment's client certificate and its key

- **Status:** Accepted (2026-12-23, by @petilolz, in
  [pull request 14](https://github.com/spelaion-dev/spelaionapi/pull/14#issuecomment-7993721481))
- **Date:** 2026-12-23
- **Work item:** API-27
- **Changes:** ADR-002, "Variables", in where `${user.name}`, `${env:NAME}` and `$$` can be. The
  rest of ADR-002 holds.

## Context
An environment's `[tls]` names a client certificate and its private key by their files. A team
wants to share the environment, but each person has their own certificate, in their own place, and
a key never goes in the repository.

ADR-002 leaves `[tls]` to its item, and lets `${…}` be only in an environment's `tunnel`, `hosts`
and `[variables]`. With that rule, a team could write only a fixed path, which would be of one
person's computer or of a file in the repository.

A file from a repository is also an attack: whoever changes it could name a file of the person's
who sends.

## Decision
- **`client_certificate` and `client_key` of an environment's `[tls]` take `${user.name}`,
  `${env:NAME}` and `$$` too**, with the meaning that ADR-002 gives them.
- **In a team's file, each of the two is one `${user.name}` or one `${env:NAME}`, and nothing
  else:** no text before or after it, no second variable and no `$$`. Anything else is an error,
  and the environment does not load.
- **What that variable is worth is a whole path.** One that is not stops the send.
- In a person's own file they can be any path, with variables or not. One that is not whole is
  from the folder of that environment's file.

```toml
# .spelaion/environments/live.toml
[tls]
client_certificate = "${user.shop_certificate}"
client_key = "${env:SHOP_KEY}"
```

## Alternatives
- **A path with a variable in it,** as `${user.certificates}/shop.pem`. The team would choose the
  file, and the person only the folder.
- **A path that is not whole.** It would be looked for from the team's folder, so the repository
  could put a file there.
- **No client certificate in a team's file.** Each person would copy the whole environment to
  their own folder to add two lines, and would no longer get the team's changes.

## Consequences
- The repository says that a certificate is needed and what its variable is called. Which file it
  is comes only from the person.
- A person who has not set the variable cannot send in that environment until they do. The error
  names the field's text, as `${user.shop_certificate}`.
- `spelaionapi check` refuses a team's file that breaks this, with its line.

## Added since
Nothing of the decision changes.

- **`client_key_password`** (API-84), one more field of `[tls]`: where the password of the client
  key is, or of the `.pfx` that has both. It is `{ secret = "…" }`, with the references of
  ADR-002 and no other way of writing it, so the password is never in the file. In a team's file
  it starts no program, as every other reference there, and a change of it is reviewed as one of
  the certificate's variable is.
- Its own keychain entry is `environment/<environment>/tls/client_key_password`, with the start
  that a variable's has. Not ending in `/value`, it is never a variable's, nor the siblings' own.
- Without the field, the person is asked for the password each time that a file has one.
- A `.pfx` or `.p12` is named in both `client_certificate` and `client_key`. Its kind is known by
  what it has, never by its name.

```toml
# .spelaion/environments/live.toml
[tls]
client_certificate = "${user.shop_certificate}"
client_key = "${user.shop_certificate}"
client_key_password = { secret = "keychain" }
```

## Revisit if
- A certificate or its key can be in the system's keychain, and not only in a file.
