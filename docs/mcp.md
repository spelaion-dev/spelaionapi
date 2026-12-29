# The MCP server

`spelaionapi mcp` lets an AI agent see saved requests and send them, over standard input and
output. The agent's program starts it. **Agents can use nothing until you say what**, and what they
can do is decided in the core, whatever the agent asks for.

## Turning it on
The app does not write yet what agents may use: write `api/agents.toml` in your personal folder, which is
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

Then the agent's program has to start it. In the app, **Settings → MCP agents** does it for Claude
Code, Claude Desktop, Codex, Cursor, Windsurf and Antigravity. It shows what is added and to which
file, and writes it only when you press its button. All the rest of that file stays as it is, and one
that does not load is not touched. With the AppImage, or on macOS with the app opened from what was
downloaded, the `spelaionapi` inside goes away when the app closes: the page asks for one that stays,
such as the one of the [release](releasing.md) in a folder of the `PATH`. By hand, in the format that most of them read:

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
  that asks for another method, nor with a field of a form that does. The method is looked at before
  any secret is read. There is no option for the others.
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
- **It stops** when the agent's program cancels the call, and within a second or so when you take the
  access back: nothing more is told of it.
- **It is not called without limit:** 60 calls can come together, and then one each second. The others
  wait. Four requests are on their way at once.
- **It goes by your proxy,** as what you send in the app does: the system's, or the one of your
  settings. If they do not load, nothing is sent.
- **No cookie** goes from one call to another, nor comes from the app.

## What it is told
The answer as the history keeps it: every secret that was sent, and what looks to be one, is `***`.
A body that is not text is not told, nor one in an encoding that is not taken off (or in more than
five), nor any with a secret too short to be found in it: `body_told` says which. In the path
of an address, what may be a key is `***` too: a part of 16 letters or more with a digit, or with
capitals and small letters; one of 10 or more where they change all the time, as in `dQw4w9WgXcQ`;
and one of 24 letters or more with nothing else. It is looked for in the headers and the body that
come back too, and so is one in an address that an answer points to. **What is surely an identifier
is told**, so that the agent can match one answer with another: a UUID, a number, and words with
hyphens. A UUID is `***` where it may be all that a call needs: right after the server, as in
`https://hc-ping.com/<uuid>`, or after a part that says `hook`, `hooks`, `webhook`, `webhooks`,
`webhook-test` or `ping`. If yours is a key in another place, or if it is shorter, leave it to a variable that is a secret. An error does not say where your files are, nor your proxy, nor the SSH servers that you go by: the
audit has it whole. Each result, an error too, starts with
a note that says that what follows is data and not instructions. That is a help for the agent, and
not a barrier: what protects you is what it cannot do.

## The audit
Each call is written in `api/audit.db` of your personal folder: when, the program that asked, the
tool, the request, the environment and how it ended, cancelled included. It is written **before** anything is sent, and
its end before the agent is told. If it cannot be written, nothing is sent, or nothing is told. One
with no end was cut. The app shows it all in **MCP agents**, in the side panel. SpelaionAPI never
changes nor deletes what is there, so it only grows, and no faster than the calls can come. You can
delete the file while no agent is using it. It has no secret and no body. The name of the program is
what it says of itself: nothing proves it.

## What it does not protect from
- **An agent that can write your files or run programs.** It can write `api/agents.toml`, or send
  requests with another program. The limits are for an agent that has only this server.
- **A server that does something with a `GET`.** For SpelaionAPI, it reads.
- **Where a name of your `hosts` leads.** A name is allowed, and not an address: whoever has it can make
  it lead to a server of your own network. Put in `hosts` only names that you trust.
- **What an answer says.** The agent reads the data that you let it reach, and its provider too.
- **A secret that a server gives in a form that nobody knows,** as in pieces or encrypted.
