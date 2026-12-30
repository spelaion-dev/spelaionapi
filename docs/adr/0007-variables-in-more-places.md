# ADR-007: Variables of a folder, of the person and of another environment

- **Status:** Accepted (2026-12-30, by @petilolz)
- **Date:** 2026-12-29
- **Work item:** API-93
- **Changes:** ADR-002, "Variables" and "An environment", and decides its "Variables of a
  collection, with no environment". The rest of ADR-002 holds

## Context
A `{{name}}` is worth what the active environment says. So a value that is the same everywhere is
written in every environment, a request with no environment can have no variable, and two
environments that differ in one address are two whole copies.

## Decision

### Where a value can be
From what wins to what loses:

| | Written in | For |
|---|---|---|
| 1 | The environment, and then the one it `extends` | What changes with the place |
| 2 | `[variables]` of the nearest `_folder.toml`, and so on up to the collection's | What is of an API |
| 3 | `api/variables.toml` of the personal folder | What is of the person, for everything |

- It is the order that a collection imported from Postman counts on: environment, collection,
  global.
- **Each name is looked for alone,** and the first that has it wins. The window says where each
  value comes from.
- The columns of a data file (API-109) go above all of them, in a run. What `[capture]` takes is its
  item's (API-24).
- **Only an environment has secrets.** In the other two, `{ secret = "…" }` is an error, so where a
  credential goes is still in one place. A `$` there is a plain character: `${user.name}` and
  `${env:NAME}` stay where ADR-002 and ADR-004 let them be.
- A value is still replaced once: a `{{` inside it is not read again.

### An environment that starts from another
- **`extends = "staging"`** names one of the same `environments/`. That one extends no other, so two
  files say it all.
- **It takes everything that it does not say itself:** `env`, `tunnel`, `hosts` and `[tls]`, each
  whole, and the variables one by one. None can be taken away, only given another value. `name` and
  `description` are its own.
- **A secret is the environment's that is active.** With `{ secret = "keychain" }` in the first, the
  second reads its own entry, and asks for it once: a credential does not go from one environment to
  another.
- If the one it names is not there or does not load, neither does this one.

### A complete example
```toml
# .spelaion/apis/shop/_folder.toml
schema_version = 1
name = "Shop"
base_url = "{{base_url}}"

[variables]
api_version = "2026-01"
customer = "42"
```
```toml
# .spelaion/apis/shop/orders/_folder.toml
schema_version = 1

[variables]
customer = "43"
```
```toml
# .spelaion/environments/staging.toml
schema_version = 1
name = "Staging"
env = "staging"
hosts = ["*.staging.shop.example"]

[variables]
base_url = "https://api.staging.shop.example/v2"
api_token = { secret = "keychain" }
```
```toml
# .spelaion/environments/staging-eu.toml
schema_version = 1
name = "Staging, Europe"
extends = "staging"

[variables]
base_url = "https://eu.staging.shop.example/v2"
```
```toml
# api/variables.toml, in the personal folder
schema_version = 1

[variables]
customer = "977"
reviewer = "ana"
```

A request of `shop/orders/` sent in "Staging, Europe" has `customer` 43, `api_version` 2026-01,
`reviewer` ana, the address of Europe, and the badge, the question and the `hosts` of Staging.

## An earlier version
- `[variables]` in a `_folder.toml` is a field it does not know: that file does not load, and
  nothing below it is sent.
- An environment with `extends` does not load, so it cannot be chosen.
- It does not look at `api/variables.toml`. A variable that is only there has no value, and stops
  the send with its name.

## In a review
A value that changes is one line, in the file of who it is for. All of it is part of what is
trusted: a send compares its folders, its environment and the one that this extends. A variable that
says which server is asked is shown whole, wherever it is written. The review also names the
variables of a team's request that nothing of the team's gives, because they would come from the
person.

## What someone would try
- **To move a request to another server,** with a `base_url` in a folder: what an environment says
  wins, and where it says nothing, the change is reviewed with the address whole.
- **To lose the question of production** with an environment that starts from it: `env` and `hosts`
  come too. Changing them is a line in the review.
- **To reach a secret** from a folder, or from the environment that another extends: the first
  cannot have one, and the second gives where to look and not what is there.
- **To read what the person has in `api/variables.toml`** by naming it in a request: it is only text
  that they wrote for their requests, and the review names it.

## Alternatives
- **The folder wins over the environment,** as the nearest to the request. A pull that changes a
  folder would then change what "Production" says, and imported collections would send something
  else.
- **`extends` gives only the variables.** An environment made from production, with its address and
  without its `env`, would not ask. What is forgotten has to leave more protection, not less.
- **A chain of environments, or several at once.** To know what one is worth, all would have to be
  read.
- **Names that say their place, as `{{folder.customer}}`.** Clear, but every imported request would
  have to be written again.
- **Variables of one request.** Its values are already in it.

## Tested
- The examples against today's JSON Schemas: refused in `variables` of a folder and in `extends`,
  and in nothing else. That a folder that does not load stops what is below it was read in the code.
- **Not tested:** the order against a collection sent by Postman. Its documentation says it; API-93
  has to send one.

## Not decided
- An environment of the person's that starts from a team's.

## Revisit if
- Teams write the same three levels of folders again and again to change one value.
