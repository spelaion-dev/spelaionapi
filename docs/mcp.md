# The MCP server

`spelaionapi mcp` lets an AI agent see saved requests and send them, over standard input and
output. The agent's program starts it. **Agents can use nothing until you say what**, and what they
can do is decided in the core, whatever the agent asks for.

## Turning it on
There is no page for it in the app yet: write `api/agents.toml` in your personal folder, which is
`%APPDATA%\spelaion` on Windows, `~/Library/Application Support/spelaion` on macOS and
`~/.config/spelaion` on Linux (or what `SPELAION_USER_DIR` says).

```toml
schema_version = 1

# A collection of your own, in one environment.
[[access]]
collection = "shop"
environment = "dev"

# One of a team, in an environment of that team.
[[access]]
folder = 'D:\git\shop'
collection = "orders"
environment = "staging"

# One of a team, in an environment of your own.
[[access]]
folder = 'D:\git\shop'
collection = "orders"
environment = "mine"
own_environment = true
```

- Each `[[access]]` is **one collection in one environment**. `collection` is the name of its folder
  in `apis/`, and `environment` that of its file in `environments/`, with no extension.
- `folder` is the whole path of the repository. It has to be open in the app.
- The environment needs `hosts`: with none, an agent sends nothing in it.
- The file is read again at every call, so a change counts at once. One that does not load gives
  nothing to anybody, and each call says why.
- No file of a repository can say any of this.

Then tell the agent's program to start it. In the format that most of them read:

```json
{ "mcpServers": { "spelaionapi": { "command": "spelaionapi", "args": ["mcp"] } } }
```

## What an agent has
| Tool | What it does |
|---|---|
| `list_requests` | The requests that it can use: id, name, method, address with its variables, and in which environments. Up to 100 at a time. `folder` and `after` are optional |
| `send_request` | Sends `request` in `environment`, once and as it is saved, and tells the answer |

## What stops it
- **Only what reads is sent:** `GET`, `HEAD` and `OPTIONS`, and not one with a header or a parameter
  that asks for another method. It is looked at before any secret is read. There is no option for
  the others.
- **Only to the environment's `hosts`,** also with no secret, also what its `Host` header says, and
  at each redirect. An answer that points to another server is told as it is, and not followed.
- **It never asks you.** A secret that is typed, an environment that asks before every send, an SSH
  server that nobody has accepted or a password of the way there: each one is refused, and says
  what you would have to do in the app.
- **A team's folder has to be trusted and as you trusted it.** If it changed, it is refused until
  you review it in the app.
- **What is not there and what is not allowed are told with the same words,** so an agent does not
  learn what else you have.
- **It ends:** preparing a request has a minute, and sending it another, streams included. An answer
  of more than 32 MB, as it comes or once it is decompressed, is stopped. Up to 64 KB of its body and 16 KB of its headers are told.
- **It goes by your proxy,** as what you send in the app does: the system's, or the one of your
  settings. If they do not load, nothing is sent.
- **No cookie** goes from one call to another, nor comes from the app.

## What it is told
The answer as the history keeps it: every secret that was sent, and what looks to be one, is `***`.
A body that is not text is not told, nor any with a secret too short to be found in it. In the path
of an address, what may be a key is `***` too: a part of 16 letters or more with a digit, or with
capitals and small letters. It is looked for in the headers and the body that come back too. A
shorter one is told: leave it to a variable that is a secret. Each result, an error too, starts with
a note that says that what follows is data and not instructions. That is a help for the agent, and
not a barrier: what protects you is what it cannot do.

## The audit
Each call is written in `api/audit.db` of your personal folder: when, the program that asked, the
tool, the request, the environment and how it ended. It is written **before** anything is sent, and
its end before the agent is told. If it cannot be written, nothing is sent, or nothing is told. One
with no end was cut. SpelaionAPI never changes nor deletes what is there, and it has no secret and
no body. The name of the program is what it says of itself: nothing proves it.

## What it does not protect from
- **An agent that can write your files or run programs.** It can write `api/agents.toml`, or send
  requests with another program. The limits are for an agent that has only this server.
- **A server that does something with a `GET`.** For SpelaionAPI, it reads.
- **What an answer says.** The agent reads the data that you let it reach, and its provider too.
- **A secret that a server gives in a form that nobody knows,** as in pieces or encrypted.
