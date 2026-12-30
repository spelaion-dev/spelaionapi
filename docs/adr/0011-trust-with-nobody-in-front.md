# ADR-011: How a repository is trusted with nobody in front

- **Status:** Accepted (2026-12-30, by @petilolz)
- **Date:** 2026-12-29
- **Work item:** API-110
- **Builds on:** ADR-002, "Trust"; ADR-010, what a run is. It changes neither: it says who gives the
  yes when there is nobody to give it

## Context
`spelaionapi run` sends the requests of a repository from a terminal, above all in a CI. In the app,
a person reviews a team's folder before anything of it is sent, and again when it changes. A CI has
nobody to review, a new copy of the repository each time, and secrets worth taking. If it trusted
whatever is there, a change of one address in a pull request would send a token to another server.

A CI protects some of this itself, and not all. GitHub gives no secrets to a pull request from a
fork, but it does to a workflow started by `pull_request_target`, or to one that a colleague starts
by hand on another branch. Others have the job written outside the repository.

## Decision
**It never asks.** What would be a question in the app ends the run before anything is sent, says
what is missing and writes the option that allows it. Each thing has its own option, on the command
line, because that is what whoever set up the job wrote, and not whoever changed the repository.

| | Without it | The option |
|---|---|---|
| The folder is not trusted | It ends | `--trust-folder`: as it is in this copy, for this run only. Nothing is kept |
| A secret would be sent | It ends | `--secrets-to <host>`: where secrets can go, written as the environment's `hosts`. It can be repeated |
| The environment asks before a change, or before every send | It ends if the run has one | `--allow-changes-in <environment>`, with its name |
| A secret is asked for, or is in a keychain | It ends, and names the variable | `--secret <variable>=env:<NAME>`: from the CI's own variables |
| An SSH server is not known | It ends | None: its key goes in the team's `known_hosts` |

- **`--trust-folder` alone sends no secret.** With it, `--secrets-to` is needed, and both that and
  the environment's `hosts` have to allow the server. So a change in the repository cannot move a
  credential: it would have to change the command too.
- **On a computer where the person trusts the folder in the app,** that trust is used, and neither
  `--trust-folder` nor `--secrets-to` is needed. A folder that changed ends the run, and a guarded
  environment still needs its option. It does not ask there either: it says to review it in the app.
- **A secret's value is never an argument:** any program of the computer can read those. `--secret`
  takes only a reference to a variable of the system. `--var customer=42` is for texts.
- What a team's file can never do is the same: choose a program, turn off the verification of a
  server or give access to agents. No option allows it.
- A secret goes neither to the output nor to a report, by the same rules as the history.
- **It ends with** 0 when all passed, 1 when something failed, and 2 when it could not run: what
  this table says is always 2, so that nobody takes it for a test that failed.

### A complete example
```yaml
# .github/workflows/api.yml
name: API
on:
  push:
    branches: [main]
jobs:
  orders:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      # Installing `spelaionapi` is API-111's.
      - run: >
          spelaionapi run shop/orders
          --environment staging
          --trust-folder
          --secrets-to api.staging.shop.example
          --secret api_token=env:STAGING_TOKEN
          --report junit=orders.xml
        env:
          STAGING_TOKEN: ${{ secrets.STAGING_TOKEN }}
```

Without `--secrets-to`, it says:

```text
spelaionapi run: nothing was sent.
  `api_token` would go to api.staging.shop.example. If it may, add:
    --secrets-to api.staging.shop.example
```

## An earlier version
It has no `run`: it says that `run` is not a command, and ends with 2. No file of the team changes.

## In a review
What a CI may do is in the command, in one place, and each permission is a line of its own. A line
with `--secrets-to` that changes is where to look.

## What someone would try
- **To send the token to their server,** with a pull request that changes `base_url`, `hosts` or a
  variable: the command does not name that server, and the run ends with 2.
- **To follow it there with a redirect:** a credential goes to no other server (ADR-003), and what
  is followed has to be allowed too.
- **To take it to an allowed server and read it there:** possible if that server shows to others
  what it is sent. `--secrets-to` names servers and not paths.
- **To change the command too.** Whoever can change the workflow, and have it run with the secrets,
  already has them: one line that sends them is enough. This ADR cannot protect from that, and the
  documentation says it: branches and environments of the CI do.
- **To turn a harmless run into one that deletes,** in the environment of tests: if it asks for
  nothing, nothing stops it. That is what marking an environment is for.
- **To leave a trust behind** in a computer that others use: none is written.

## Alternatives
- **Trusting it because it is a CI,** as `CI=true` says. Any program can say so, and it is what this
  avoids.
- **Trusting one digest of the whole folder,** written in the job. The safest: any change ends the
  run until somebody writes the new one. But a change of a test would need it too, and people would
  automate the step that has to be read.
- **A file in the repository that says who trusts it.** Whoever changes a request changes that file.
- **One option for everything, `--yes`.** Copied from the first example that works, and then it
  allows what nobody thought of.
- **Asking when there is a terminal.** The same command would behave in two ways, and one of them
  would hang a job.

## Tested
- That `run` ends with 2 today was read in `apps/cli/src/main.rs`.
- GitHub's rules for secrets are from its documentation, read on 2026-12-29.
- **Not tested:** any of the options, and other CIs.

## Revisit if
- `--secrets-to` has so many lines that people write `*`.
