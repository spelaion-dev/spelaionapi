# The MCP server

`spelaionapi mcp` lets an AI agent see saved requests and send them, over standard input and
output. The agent's program starts it. **Agents can use nothing until you say what**, and what they
can do is decided in the core, whatever the agent asks for.

## Turning it on
In the app, **Settings → MCP agents** has your collections and those of the teams' folders that are
open, each with a box for every environment that it can be sent in. None is marked until you do it. An
environment that asks before a send, or whose type is not known, is asked about first. What is written
and is not found now is shown too, since it would count again if it came back.

It is kept in `api/agents.toml` in your personal folder, which is `%APPDATA%\spelaion` on Windows,
`~/Library/Application Support/spelaion` on macOS and `~/.config/spelaion` on Linux (or what
`SPELAION_USER_DIR` says). You can write it by hand too: the app changes only what you mark, and leaves
one that does not load as it is.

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
- `folder` is the whole path of the repository. It has to be open in the app. A link that is inside a
  repository is not followed to find it: write where the folder really is. One in a folder that has
  no `.git`, nor is in one that has it, is followed, also to another computer.
  In a network folder, a junction that goes out of what is shared is not followed, nor is a disk
  that is mounted there.
- The environment needs `hosts`: with none, an agent sends nothing in it.
- The app gives no new environment a name that is written here for its folder, in capitals or not,
  and makes a `dev-2` instead: agents do not have a new one because another that is gone was called
  so. While this file does not load it makes none, and says why.
- The file is read again at every call, so a change counts at once. One that does not load gives
  nothing to anybody, and each call says why.
- No file of a repository can say any of this.

Then the agent's program has to start it. In the app, **Settings → MCP agents** does it for Claude
Code, Claude Desktop, Codex, Cursor, Windsurf and Antigravity. It shows what is added and to which
file, and writes it only when you press its button. The program has to have been opened once: its
folder is not made for it. All the rest of that file stays as it is, and one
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
  that asks for another method, nor with a field of a form that does. Neither is one with a GraphQL
  mutation, or what may be one, by any of them: a body that is compressed, or in letters that are not
  known, may be. **What is in a file is not looked at, but for a GraphQL document:** a body of another
  type that is in one, or a part of a form that is, is sent as it is. The method is looked at before
  any secret is read. There is no option for the others. The refusal says which one it was only if it
  is `POST`, `PUT`, `PATCH` or `DELETE`: any other text in its place may be a secret.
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
  wait, in the order that they came, and one that is cancelled while it waits takes no turn. Four
  requests are on their way at once. **This is for each program that is open:** each one starts its
  own server, and two of them can make twice as many calls.
- **It goes by your proxy,** as what you send in the app does: the system's, or the one of your
  settings. If they do not load, nothing is sent. On Linux, it may first have to
  [look for your session](#on-linux-your-session).
- **No cookie** goes from one call to another, nor comes from the app, nor from what it keeps.

## On Linux: your session
What an agent's program starts may be given almost nothing. Codex gives `HOME`, `PATH` and little
more: not which desktop you are in, nor how to talk to it. With that, the proxy of your settings cannot
be known, and what an agent sent would go directly where the app goes by the proxy. The secrets that you
keep in the keychain would not be found either.

So `spelaionapi mcp` first asks your `systemd` what your session has, and starts itself again with
what it was not given of it. It takes these variables, and no other:

| | What for |
|---|---|
| `XDG_CURRENT_DESKTOP` | Whose settings have the proxy |
| `DBUS_SESSION_BUS_ADDRESS` | To reach the keychain, and the service that knows the proxy of some desktops. One that would start a program is not taken: it is then the bus of `/run/user/` and your number |
| `XDG_RUNTIME_DIR` | To know that you changed the proxy while the agent is open. It is always `/run/user/` and your number, whatever your session says |
| `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY`, in capitals or not | The proxy itself, where your session has it so |

- **What your agent's program gives goes first.** If it gives any of the proxy's variables, none of
  your session's is taken. So one that you take away in a terminal comes back, since your session has it:
  to go without it, give it with nothing in it (`HTTPS_PROXY=`). Then your desktop is not taken either,
  since its settings may have one. If your agent's program gives the desktop too, its settings count.
- **Only your own session is asked,** and never by root: with `sudo` nothing is taken.
- **They are written nowhere.** A proxy's may have a password: it is not in a file, nor in the audit,
  nor told to the agent.
- **The programs that it starts for your secrets have them too,** every one of the table, as from the
  app: `op`, for one that is `op://…`, and the command of one that is `cmd:…`.
- **With nobody in a desktop,** as in a server that you go into by SSH, the proxy's variables are taken
  if your session has them. If it has none, nothing is taken and it goes as it was started.
- **If your session is there and cannot be read,** it starts, and what would go by the system's proxy is
  not sent: the agent is told that it could not be read, and the [audit](#the-audit) says why. It is so
  when `systemd` does not answer in a second, as it may while you sign in, and when `/run/user/` and
  your number, or the `bus` in it, is somebody else's or others can write there. It is asked only when it
  starts, so start the agent again, or choose the proxy in the app, in **Settings → Proxy**, which counts
  for agents too.
- **From a terminal of your desktop,** which gives the desktop and the bus, it sends all the same if
  `systemd` does not answer.

**Without `systemd`** (Alpine, Devuan, Void, Artix, or Gentoo with OpenRC) none of this is found, and it
may go directly. The same happens if your session does not tell `systemd` which desktop it is, which
`systemctl --user show-environment` shows. Then choose the proxy in **Settings → Proxy**, or have your
agent's program give the server those of the table that your session has: in Codex, with their names in
`env_vars`.

**If your session keeps its settings in a place of its own** (it has `XDG_CONFIG_HOME` or
`DCONF_PROFILE`), have your agent's program give those two as well. They are not taken, and without them
the proxy of your desktop's settings is not found.

**With no `XDG_RUNTIME_DIR`,** neither given nor taken, it may not see that you changed the proxy: restart
the agent after you change it.

## What it is told
The answer as the history keeps it: every secret that was sent, and what looks to be one, is `***`.
A body that is not text is not told, nor one in an encoding that is not taken off (or in more than
five), nor any with a secret too short to be found in it: `body_told` says which. A
`Content-Encoding` of `utf-8` or `aws-chunked` is none: that text is told, but not if it still has
the pieces of the second.

**In the path of an address, what may be a key is `***` too:**
- a part of 16 letters or more with a digit, or with capitals and small letters;
- one of 10 or more that is hexadecimal, as `123456abcdef`, or where letters and digits change all
  the time, as in `dQw4w9WgXcQ`;
- one of 24 letters or more with nothing else.

What says the kind of a file, as `.json`, does not count. A key is looked for in the headers and the
body that come back too, and so is one in an address that an answer points to.

**What is surely an identifier is told**, so that the agent can match one answer with another:
- a UUID, and a number;
- words with hyphens, with two letters or more for each digit: `how-to-build-2026` is told, and
  `report-2026-12-29.pdf` is not. Nor are three words or more that all start with a capital, as in
  `Correct-Horse-Battery-Staple-42`: a password can be a phrase. One of less than 16 letters, hyphens
  too, is told if it has no digit: `Red-Blue-Green` is told, and `Red-Blue-Go-42` is not;
- a reference as `ORD-2026-A1B2`, of less than 16 letters, in capitals and with four letters and digits
  mixed at most, and the number that shops give to a product, as `B07XJ8C8F5`.

**Where one may be all that a call needs**, a UUID is `***`, and a reference or the number of a product
is looked at as any other part: the two above are `***`, as letters and digits change all the time in
them, and `ORD-2026-ABCD`, `ORD-2026-AB12` and `B07ABCDEFG` are told. That is right after the server,
as in `https://hc-ping.com/<uuid>`, or after a part that says `hook`, `hooks`, `webhook`, `webhooks`,
`webhook-test`, `ping`, `invite`, `join`, `reset`, `verify` or `coupon`.

If yours is a key in another place, **or if it has less than 16 letters**, leave it to a variable that
is a secret: a short key can look like a name, and then it is told.

**An error does not say** your proxy, nor the SSH servers that you go by. Of where your files are it
says `~` for your own folder, `<the person's folder>` for the one of SpelaionAPI and `<the team's
folder>` for one of a team that is open. **A file that is in none of them is told with its whole
path**, as a body that is in another disk. The audit has it all whole.

Each result, an error too, starts with a note that says that what follows is data and not
instructions. That is a help for the agent, and not a barrier: what protects you is what it cannot
do.

## The audit
Each call is written in `api/audit.db` of your personal folder: when, the program that asked, the
tool, the request, the environment and how it ended, cancelled included. One that was cancelled while
it waited for its turn is not there: nothing of it was done. It is written **before** anything is sent, and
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
