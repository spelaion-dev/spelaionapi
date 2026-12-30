# ADR-018: Cookies that are kept after closing the app

- **Status:** Accepted (2026-12-30, by @frglez)
- **Date:** 2026-12-30
- **Work item:** API-256
- **Changes:** the rule of `AGENTS.md` that secrets are never written to files, with one exception:
  the cookies of an environment, encrypted, when the person chooses it. The rest of it holds

## Context
The cookies of each environment are only in memory. After closing the app, the person signs in
again to every server whose session is a cookie. Postman, Bruno and Yaak keep them.

A session cookie is worth as much as a password while it lasts, and today none is written to a file.
The system's keychain, where the other secrets are, does not take them as they are: an entry of
Windows holds 2,560 bytes, and one cookie can have 4,096.

## Decision
- **Off, and chosen for each environment** in the window of its cookies. The choice is the person's
  and stays on their computer: no file of a team says it, and what a team's folder says is not
  looked at.
- **One file for each environment,** in the personal folder, outside of any `.spelaion/` of a team.
  All that a cookie says is encrypted, its name and its host included. The file's name does not say
  the environment.
- **Encrypted with AES-256-GCM, with a random key for each environment that is only in the system's
  keychain,** and a new nonce each time that it is written. The environment is part of what is
  authenticated: the file of one, put in the place of another's, does not open.
- **With no keychain nothing is kept,** and the app says so. There is no other place for the key.
- **A guarded environment asks before the choice is made,** and says what is kept.
- **None is kept for longer than 30 days without being used,** nor after its own end. One that says
  no end is kept too: most sessions are of those.
- **Turning it off, or deleting the environment, deletes the file and its key.** "Delete all" leaves
  the file with none.
- **A file that does not open is not used.** The app says it once and starts with none. It is
  written over only when there is something new to keep.
- **Only the app reads it.** The CLI and the MCP server have no cookie from it (`docs/mcp.md`), and
  neither the history nor a copy of an environment takes them.

## An earlier version
It does not look at the file: its cookies are in memory, as today.

## In a review
Nothing of this is in a repository.

## What someone would try
- **To read the file from a backup, a synchronized folder or a lost disk:** the key is not in it.
- **To have a team's file turn it on:** no file of a team can.
- **To move the sessions of production to an environment whose server is theirs,** by swapping the
  files: it does not open.
- **To run a program as the same person:** it can ask the keychain for the key, as for every other
  secret there. This does not stop it, and no program that keeps a session can.
- **To put an older file back:** it opens, with older sessions. Whoever can write there can
  already do more.

## Discarded
- **Each cookie as an entry of the keychain:** they do not fit, there can be a thousand, and some
  systems would ask for each.
- **A file with no encryption that only its owner can read:** it is readable in any copy.
- **A password that the person types when the app starts:** one more to remember, to save another.

## What would make us revisit it
- A keychain that cannot be used without asking for each start of the app.
- The products sharing a place for what is encrypted, in `spelaion-common`.
