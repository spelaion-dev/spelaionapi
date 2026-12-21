# Security

SpelaionAPI will hold the credentials of people's APIs and, if they turn it on, let AI agents
send requests. This page says how to report a weakness and what the project promises.

## Reporting a vulnerability
**Do not open a public issue.** Report it privately through GitHub: the repository's
**Security** tab, then **Report a vulnerability**
([direct link](https://github.com/spelaion-dev/spelaionapi/security/advisories/new)). Only the
maintainers see it.

Say what an attacker can do, how to reproduce it, and the version or commit you tried. If you
want to be credited in the advisory, say so.

## Supported versions
There is no release yet. Once there is, fixes go into the latest one and `dev`.

## What is in scope
A way around any of these is a vulnerability. They are the rules the code is written to; each
arrives with the part of the product it protects:

- a secret written to a file, a log, the history, an error or a result given to an agent;
- a credential sent to a host or an environment it was not meant for;
- a request sent again without anyone asking;
- something of a team folder used before it was trusted, or after it changed without review;
- a repository's file that runs a program, turns TLS verification off or gives an agent access;
- a changed SSH host key accepted without a blocking error.
