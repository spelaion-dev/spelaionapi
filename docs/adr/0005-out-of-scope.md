# ADR-005: What SpelaionAPI leaves out

- **Status:** Accepted (2026-12-29, by @petilolz)
- **Date:** 2026-12-29
- **Work item:** API-158, which gathers API-144 and API-147 to API-157
- **Changes:** "Out of scope" in the `README.md`, which names five more. No file and no rule

## Context
SpelaionAPI sends requests that a team keeps in its repository, from each person's computer. Twelve
things that are near that were looked at one by one, to know what is not going to be built and what
to answer to whoever asks for it.

## Decision
None of these is built for now:

| What | Why not | What there is instead, or will be | What would change it |
|---|---|---|---|
| **An extension for editors** (API-144) | It is another product, with its own releases | The files have a JSON Schema, so an editor completes and checks them today | Not before 1.0: when the terminal can send and run requests, and people ask for it |
| **Monitors:** runs on a schedule that warn (API-147) | They need servers of ours, always on, that hold other people's secrets. And a request is sent only because someone asked for it | `spelaionapi run` (API-110) on the schedule of a CI or of a server, where the secrets already are | A service of ours, on servers of ours |
| **Load tests** (API-148) | An app with a window measures its own computer as much as the server, and makes it easy to bring down one that is not one's own | A collection written as a script for k6, a tool made for that, with the rest of "Copy as code" (API-121) | People ask for it |
| **Designing an API:** an editor of its OpenAPI, rules of style, client libraries (API-149) | It is the job of whoever makes the API, not of whoever uses it | What touches a collection: importing an OpenAPI (API-32), keeping up with it (API-120), exporting one (API-119) and testing an answer against its schema (API-107) | Nothing was named |
| **An AI assistant in the app** (API-150) | The app would keep keys of providers, and send them the names, addresses and answers of a company. SpelaionDB decided the same (its ADR-073) | The agent that each person already uses, through the MCP server, with permissions and a record | People who have no agent ask for it |
| **Plugins made by others** (API-151) | A plugin sees credentials and answers | What they would add goes in the app: ways to say who sends, importers, functions | Requests come for things that do not deserve to be in the app |
| **Accounts, a cloud and working together live** (API-152) | Servers, support, data protection and someone on call | Git gives everybody the same collection, with roles, comments and reviews, where a company already controls who enters. Making that easy for whoever does not use git is API-126 and API-127 | Nothing was named |
| **Flows drawn with boxes** (API-153) | It is a visual programming language: as much work as the rest of the app, for few people | Running a folder in order, with captures and tests (API-108) | If conditions are missed in a run, they are added to the run |
| **Capturing the traffic** of a browser or a phone, and receiving webhooks (API-154) | To read HTTPS, a proxy installs its own certificate authority, and whoever steals its key can read everything. An extension sees all of the browser. Webhooks need a server of ours | Importing the HAR file that every browser saves (API-116) | Webhooks, only on the person's computer, if there is a mock server |
| **Screens made by a collection** (API-155) | It is code of a repository that runs in the window, and could send with the person's credentials | Tables (API-101), and asking for values with a question and its choices (API-94) | Scripts are accepted: then it is looked at again, in their sandbox |
| **A version for the web** (API-156) | A browser cannot send most requests on its own, so they would go through a server of ours, credentials included. Nor can it use the keychain, the network profiles or the repository's files | A web page with the documentation of a collection (API-125) | Nothing was named |
| **A public catalogue of APIs,** and a plugin for a company's portal (API-157) | A catalogue has to be watched: a stranger's collection names servers, and people trust what they find in ours. The plugin is another product | A public repository of ours with a few collections to learn with | Nothing was named: "not now" |

**Two are not decided:** JavaScript scripts (API-145) and a mock server on the person's computer
(API-146). The README lists both as out of scope, as before, until each has its own ADR.

## Consequences
- What is in "instead" has its own work item, and is not promised by this ADR.
- A request for one of these is answered with a link to its row.
- Building one takes a new ADR that supersedes its row here.

## Revisit if
- What the last column of a row says happens.
