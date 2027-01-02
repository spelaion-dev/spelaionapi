# Architecture

Rust, Tauri 2, React and TypeScript, SQLite and TOML: the stack of SpelaionDB and SpelaionSSH.

## The shape
```text
apps/desktop    apps/cli    crates/spelaionapi-mcp      thin adapters
        \           |           /
           crates/spelaionapi-core                      everything they share
```

The core owns every lifecycle and every security decision. An adapter turns what a person or an
agent asks into a call to the core, and shows what it answers. The core never depends on Tauri.

## What exists today

| Where | What |
|---|---|
| `crates/spelaionapi-core` | The core: everything the adapters share, with requests and folders as files. See [below](#the-core). |
| `crates/spelaionapi-mcp` | The MCP server ([`mcp.md`](mcp.md)): two tools, `list_requests` and `send_request`, over what the core's `agents` says. It decides nothing: it reads the arguments, refuses the ones that it does not know, which go to the audit too, and marks each result as data. On Linux it is started again with what it lacks of the person's session (`session.rs`), which has nothing of this product. |
| `crates/spelaionapi-system-proxy` | Which proxy the system says for a server, for the core to go by. It only reads. On Linux GLib's reader of GNOME's settings is asked by its name, in GNOME and in the desktops that keep theirs there. KDE's are read by the system's GLib; an AppImage carries another, which does not know them, so there the desktop's own service is asked, and no answer is an error. Windows and GLib run the automatic file (PAC) in their own services; macOS does only through an interface that needs `unsafe`, so there it is told that there is one and it is not run. No script is ever run in this process. |
| `schema` | The JSON Schemas of those files, for editors. Generated from the core's types: a test fails when they are not up to date, and says how to write them. |
| `apps/cli` | The `spelaionapi` command: `--version`; `check`, which looks at a repository's `.spelaion/` for its CI or a pre-commit hook: it writes each problem as `file:line:column: error: …` and ends with 0 when the folder is well, 1 when it is not (with `--strict`, for a warning too) and 2 when it could not look; and `mcp`, which attends one agent's program on standard input and output, where nothing else is written. `list` and `send` ([`cli.md`](cli.md)) are for a person: the saved requests, and one of them sent by the same way as in the app (`Unsent::prepare`). What would be a question there is dropped here, so nothing is sent (ADR-011): no option says yes. |
| `apps/desktop` | The page of the app, in React. Its `README.md` says how to run it; [`ui-guidelines.md`](ui-guidelines.md), how it looks. |
| `apps/desktop/src-tauri` | The app itself, in Tauri 2. See [below](#the-app). |
| `apps/desktop/macros` | `#[command]`: a Tauri command that answers with an error when it panics, instead of never. |
| `testing/docker` | The servers tests run against: HTTP, HTTPS and a route of two bastions. Its README says what each is for. |
| `testing/system-proxy` | The script that sets the proxy of GitHub's own runners in each way that a person can, and checks what the app reads. It refuses to run anywhere else. Another does the same from inside the AppImage of a release, and another starts `spelaionapi mcp` as an agent's program does, with almost nothing, and looks at which way its requests go. |
| `spikes` | Throwaway code behind an ADR's evidence. Each is its own Cargo workspace: the product never depends on one, and CI does not build them. |

What would be sent can be seen before it is (`environments/preview.rs` in the core): the same code
as a send makes it, with a word in the place of each secret from the start, so none is read, no
program is run and nothing goes out. The files of its body are neither opened nor copied: it says
where each is and its size, and on Windows not even that of one in another machine, because asking
for it would offer that machine the person's session. A pull can bring a link in a team's folder:
what a team's request or environment names through one is neither seen nor sent when it is outside
that folder, and each link is looked at before it is followed, so one that names another machine is
refused with nothing asked of it. A person's own certificate can be in the repository too: no link
that is in it takes it out, and the ones of their own are followed. The repository goes up to the
nearest `.git`: when that one is a submodule's, or a working copy's that is inside of another
repository, a link of the outer one is taken for one of the person's. The folder itself is kept by
where it really is, so a link that is above it was put there later: nothing in it is read or written
then. Each secret, and what may be one, is told by the name of its variable. The one that it does
read is the key of the cookies of an environment that keeps them, and it shows only their names. A
test compares what is shown with what arrives, header by header.

Two crates come from [`spelaion-common`](https://github.com/spelaion-dev/spelaion-common), by tag
([ADR-001](adr/0001-shared-code.md)): `spelaion-transport`, the proxies and SSH hops, and
`spelaion-files`, the files a team shares with the other products. The core depends on both.

The tabs that were closed are kept in the core as the open ones are, without what may be secret, to
be opened again: in memory only (`open_tabs/closed.rs`). A request that is saved on its own, when the
person turned that on, never goes over a file that changed since the tab read it, nor takes what may
be secret to one (`auto_save.rs`).

A new crate is added by the item that needs it, with its row here.

### The core
<!-- One sentence on each line, so that two changes to this file collide only when they touch the same one. -->
Today, the person's settings, and requests and folders as files (`collections`, [ADR-002](adr/0002-requests-and-environments.md)): reading and checking them, what a request takes from its folders and from which file, creating, moving and deleting them, and saving them without losing what a person wrote; and sending one (`send`, [ADR-003](adr/0003-http-client.md)): its states, its connections, the body it sends, read from its files as it goes, and each part's time, limit and error.

An answer that points somewhere else is followed as `send/redirects.rs` says: to another scheme, host or port go no credential, no header that the person wrote, no body and no client certificate, that server is always verified, an address with a secret or a cookie that was sent is not followed there, and what the environment would ask about is not done.
Each environment has its own cookies (`send/cookies.rs`): they follow RFC 6265 with the prefixes and the public suffixes of browsers, but not `SameSite`, which is about pages; and one goes to any port of its host, as the RFC says. One that the person writes has the same limits, but for where it comes from, and never takes the place of another by its name alone.
They are only in memory, but for the environments whose cookies the person chose to keep ([ADR-018](adr/0018-kept-cookies.md)): those are also in a file for each one in `api/cookies/` of the personal folder, encrypted with a key that is only in the system's keychain (`send/kept_cookies.rs`), and only the app makes a client that reads it. They are of one window at a time (`api/cookies.lock`), as the open tabs: another one neither reads nor writes them, and says so; before the app starts again to update, it lets go of both, and writes none after. A send waits for the keychain within its own limits.

What a path finds in an answer is looked for in one place (`paths`), whoever asks: JSONPath as RFC 9535 has it, and XPath 1.0.
It works over the text as it came, so a number has every digit it had, and what it finds is another body, read in windows like the rest; it has limits, can be stopped, and reads nothing that an XML names outside itself.
The paths that each request was asked are kept in `api/response-paths.toml` of the personal folder, never one that may have a secret.
What a request says that it takes of its answer, in `[capture]` ([`capture.md`](capture.md)), is found by `captures`, with those same paths; it is read and checked with the rest of the file, and nothing asks for it yet.
A list of an answer is also a table (`table`): the objects of a JSON list, whatever fields each one has, the ones that a path finds, or the records of a CSV. It only keeps where each cell is in the text, sorts and filters the numbers of the rows, and is read in windows of rows and columns; what is copied or saved as CSV goes as it is, also what a spreadsheet would take for a formula.

What a server sends and is drawn is hostile.
A page of HTML is cleaned to what is known to be only how it looks (`body/drawing.rs`): a window that lets nothing run nor load still connects to the server that a `link` or an `iframe` names.
It is drawn in a window of its own (`page_window.rs`): one can be written to take minutes to be drawn, and a frame may be drawn by the app's own process, which then does not answer (measured on macOS, Linux and Windows).
That window runs no script and goes nowhere, no command of the app answers it, and it is closed if its page is not drawn in ten seconds.
An SVG and the pages of a PDF never get to a window: it has a picture of them.
All of it can be written to take for ever or all the memory, so another process does it (`drawer`): the same program, called with an argument of its own, which has nothing of the person's and is ended after ten seconds.
A sound or a video is known by how it starts, never by what the server says, and a list of addresses to play is neither.

It reads a cURL command as text, and writes a request as one (`curl`) or as code (`code`, a file for each language), with what may be secret hidden unless the person asks for it (`secrets.rs`, `copied.rs`).
In both, every value is written as the text of that language, so none can add an order to what is pasted; what a language cannot send as the app does is left out and said; and `tests/code_languages.rs` runs what is written and compares what arrives with what the app sends.
A whole collection is written as a script for k6 (`code/k6.rs`), as many times as the person says: each request goes through all that a send looks at first, so one that would not be sent is not in it, and is told, and what is made up in each send (`{{$guid}}`) is made up by the script each time, or, if it cannot be done in a line of it (`{{$randomFullName}}`), that request is not in it either, nor is one that each send signs or whose body is GraphQL; and what is secret, written in a request or of an environment, is read by k6 from its own environment (`code/secret_words.rs`): it is looked for by its name, by its shape and in all that is saved around the collection (`code/saved_secrets.rs`), however it is written, and the person is told to read the script before sharing it, since one that nothing says to be a secret stays.
It reads Postman's collections and environments (`postman`) and writes them as new ones, all or nothing: a script is never run, a file that a collection names is taken by its name alone, so that one from somebody else cannot have a private key sent, what looks to be secret goes to the keychain or is asked for (`postman/secret_places.rs`), and so does a variable that a secret is left to, with those that it is made of, two collections read together never get each other's variables, and all that has no place here is told before anything is written.
What Insomnia (`insomnia`), Bruno (`bruno`), Yaak (`yaak`) and Hoppscotch (`hoppscotch`) export, or have in a folder, is read into one shape (`importing`), said as Postman says it, and read there with the same rules: a variable that only a folder has is one of the environments with a name of its own, a YAML has a limit to what it grows to, what its program encrypted or keeps in another place is asked for, what is in the place of a credential is a secret whether it is sent or not, what one collection uses as a secret of the environments that others have too is one for all of them, and in a folder no link is followed, `.env` is not read and there is a limit to how many files are.
What is in a folder arrives in the order in which each program shows it (`importing/order.rs`), when somebody chose one there.
What an OpenAPI 3.0, 3.1 or 3.2 describes, in JSON or YAML, is made a collection and an environment for each server (`openapi`; `importing` tells one file from the other by what it has).
That document is somebody else's too: how much it may say has a limit, aliases and references that repeat themselves included; an address that it names is never asked for; another file is read only when the person says so, and only a JSON or a YAML inside the document's folder, never through a link; and no value of a secret that it gives is written, each one is asked for.

An environment (`environments`) says what each variable is worth, where its secrets are read (`secret_values.rs`) and to which hosts they may go (`hosts_guard.rs`), and its type says what is asked before a send (`send_guard.rs`): the request that is asked about is inside the question, so no adapter has it without a yes.
A GraphQL mutation is asked about by any method (`graphql_guard.rs`): it is looked for in what is about to be sent, with its variables and its file in it, wherever a server would read a document: a body of any type, a form or the address.
What does not read as a document counts as one if a mutation starts anywhere in it, so that what is asked of another kind of server is none; and so does a body whose letters are not known, because it is compressed or in another charset.
That is not said to be one: by a method that writes the question is there anyway, and says only what is known. What a file has is not read, but for a document: a body of another type that is in one, whole or in a part, is not looked at.
A copy of one is made in its own folder (`folder/duplicating.rs`), with its secrets only if the person says so, and is trusted only if that one is. Without them it has no comment nor description that may tell one, and it is not made while the keychain does not say that it keeps nothing for one of its name; several are seen beside each other (`folder/side_by_side.rs`) with whether each secret is there, and no program is started to know it.
It also says which authorities are trusted, which client certificate is shown and whether the servers are verified (`tls_files.rs`), and a send says for itself that its server is not.
The password of a client certificate is one more secret of it (`client_identity.rs`): it is asked for only once the certificate is known to go to that server and its file to have one. One that is typed to send is kept only once it opened the file; one that is typed in the environment itself is kept as it is, as the file may not be there yet.
A `.pfx` or a key with a password can be written to take for ever to be opened, so how much work it asks for is looked at before any is done (`client_files.rs`).

`{{$guid}}` and the rest (ADR-008) are made up once for each send (`made_up`), after what is trusted is looked at and before a guarded environment asks: what is asked about, what goes and what the history keeps are the same text. None is made up in the server of an address, in the name of a file or in what a variable is worth, and one that does not exist stops the send. All of a send has at most 2 MB of them. Seeing what would be sent makes them up only to find out what would stop it, and shows none: it says that it is known on sending.
Nothing of a team's folder is sent until the person has reviewed it, nor after it changed (`trust`): what a send uses, as it was read, and each file, by the name that is used and by the bytes that are sent, is compared with what they trusted, which is kept in `api/trusted-folders.toml` of the personal folder, without what looks to be secret by its name or its shape: one written in the repository where nothing says so, as in a variable called `db`, is kept there as it is; a send that is refused has the review inside, field by field, with each server whole even when it looks like a secret or its variables put it together, and a yes trusts what it shows and nothing else. Which variables say a server is known by every address that uses them, also in what the person has of their own and in the tabs that are kept; a send that is refused reads them all only when what changed could hide a server. What may be a key in the path of an address (`secrets/keys.rs`) is hidden when its variable is called as a secret.
An address whose server would be in what is written as its path, where a review does not look for it, is not sent.
A request of a team's that is saved among the person's own takes a copy of the files of its body with it, only as they are trusted (`folders.rs`).
What the person changes from the app in what they trust is trusted as they left it, and what they had not trusted stays to be reviewed (`trust/saving.rs`): the core does it as it writes, so no adapter can forget it.

Which teams' folders are open is kept in `api/open-folders.toml` (`folders.rs`), and opening one trusts nothing.
What is in one has its folder in its id, `/<key>/shop/orders`, where the key comes from where the folder is; that module is the only one that takes an id apart and says in which folder something is looked for.

An environment can name a network profile (`tunnel.rs`), a file of `tunnels/` shared with the other products: its proxy and its SSH servers are gone through whole or nothing is sent, never directly instead: so is one that needs a program to run first (`[before]`), which is not run yet.
The team's profile and its `known_hosts` are compared as the rest is, and a team's never chooses a program.
A profile is made, edited and deleted from the app too (`folder/profiles.rs`): only over the text that it was read from, never one that does not load, and with every line that did not change, what is only for the other products and what is written beside each server left as they were.
Its name is its file's and does not change, as in the other two: their connections name it, and so do the entries of its passwords in the keychain, which are shared with them.
A password goes to the keychain and never to the file, follows its server when that changes places, and goes to no other; what `keychain:<name>` names is never deleted with a profile.
So does one under the name that SpelaionDB and SpelaionSSH gave it before in a team's folder, which they still read (`folder/profiles/entries.rs`); with no keychain, a change that would move or forget one is not saved, and if the keychain cannot be put back when the file is not written, it is said.
One that an environment goes through is not deleted (`folders/profiles.rs`), as far as it is known: an environment that does not load, one whose `tunnel` is worth nothing here and those of a folder that is not there do not count.
The way (`send/route.rs`) is opened by `spelaion-transport`, which looks up the server's name at the far end and refuses a changed or revoked key, with no question that accepts it; what it has to ask, whether an unknown SSH server is the one that is meant or a password, is a state of the send, answered by its number, and the time that the person takes counts for no limit.
It is kept open five minutes, for the same environment and profile alone.

What goes by no network profile goes by the proxy that the person's settings say (`proxy`): the system's, which is the usual, one of their own with the hosts that skip it, or none.
No file of a team's has a word in it.
In the system's place go first the variables that every tool reads (`HTTPS_PROXY`, `NO_PROXY`), and nothing for this machine goes by one.
Which proxy it is is found for each server, also for the one of a redirect, and what is not known is an error: settings that do not load, a system that does not answer, an automatic file that nobody here can run or a kind of proxy that is not spoken never end in going directly.
Its password is asked for, and kept in the keychain by the type, the host, the port and the user of that proxy, so another one asks again; it goes in what is said to the proxy and nowhere else, and is hidden from what the proxy says back.
Every password that a proxy or an SSH server is told is noted before it is (`send/sent_secrets.rs`), so that it is hidden too from what they say when the way fails before it is open, and from what an SSH server asks in its own words.
It is looked for as it is seen too (`known_secrets.rs`): without what is not drawn, and `é` the same as one letter or as two. A question that may have one too short to be hidden is not shown, and says why.
The one of an SSH server is hidden from nothing else: it only carries the answer, and whoever wrote it was never told the password.
An HTTP proxy is told it only once it has asked for it as a user and a password (`send/by_proxy.rs`): it is asked first for a tunnel to the server, by nobody and with nothing of the request, which only a proxy answers.
One that wants another way, as NTLM, is told nothing and named in the error; and a 407 is taken for the proxy's only when it says the same of a tunnel, since the server can answer one too.
What goes in the clear is asked of an HTTP proxy itself, as browsers do.
Every answer and every failure says which way it went (`send/way.rs`).

What a team shares is looked at whole by `check`, which reads the repository and nothing of the person's.

It keeps the open tabs in `api/open-tabs.toml` of the personal folder (`open_tabs`), without what may be secret (`open_tabs/redacted.rs`) and for one running app at a time.
Tabs that the page cannot even draw are put aside, in `api/open-tabs.old.toml`, so the app always opens.
Who sends a request (`send/auth_secret.rs`) is written last, so what a folder gives goes only to its own server.
What signs a request (`send/signing`) does it over what is sent, once the way to its server is open: a file of a body is read once to know its hash and again to be sent, a piece at a time, and the send ends if it is not the same.
A signature is a secret as long as it lasts, so it is noted before it is sent and hidden from what is kept and told, and one that is copied has none; a redirect is signed again for the same server, and never for another.

What was sent is kept in `api/history.db` (`history`), in SQLite: `history/redacted.rs` hides what looks to be secret and every secret that was sent, in each way that `known_secrets.rs` knows to write it, before anything reaches the database; how much is kept has a limit, and the answers can be left out.

Requests, folders and environments are found by part of what they are called or of what they have written (`finder`), the last ones used first: what is written is read once, when it is first looked into, with what may be secret hidden before it is kept, and a body's file only when it is inside its collection.
Which were used last is kept in `api/last-used.toml`, by their ids alone.

An answer's body (`body`) stays there: in memory, or past 2 MB in a temporary file that the system deletes with it.
It is read and searched in windows of rows, so no page has it whole, and what lays out JSON or XML to be read makes another body like it.
The same lays out the body that a person writes, only in memory, with its variables as they are, and says where its JSON is wrong (`body/format/written.rs`).

### The app
The app itself, in Tauri 2: its window and the commands the page calls.
It keeps the sends of the open tabs (`sends.rs`), also the ones that wait for a secret or a yes, and tells the page each state of one, whole; what the page reads of an answer is in `answers.rs`, `drawings.rs`, `paths.rs` and `tables.rs`, and of the cookies, whose values are given one at a time, in `cookies.rs`.
It also keeps what each open request's file said (`requests.rs`): a tab saves only over what it was shown, and asks when the file says something else.
The documentation of a request or a folder is its `description`, in Markdown ([ADR-015](adr/0015-documentation.md)). The core reads it (`documentation.rs`) and gives the page its parts, with a limit to how many and how deep, and never HTML: the page draws them as text. What a link or a picture names is read there too (`documentation/addresses.rs`): what is shown is what opens in the browser (`browser.rs` of the app), only `http` and `https`. A picture of the repository is read by the rule of a body's file, as a team's whoever's it is, and one of a server is asked for once when the person presses its button, with no cookie or credential, and followed nowhere (`documentation/pictures.rs`).
When something moves, or a new request is saved in another folder, the tabs are told how they name the files of their bodies from then on.
A request is sent, and judged, as its tab was given it, also when its file has changed since.
A review of a team's folder is kept here under a number (`folders.rs`): the page shows it, with what is not drawn in a text written as `\u{202e}`, and says yes to the number, never to what is trusted.
The page draws the tree in the order that the core gives it (`collections/ordering.rs`, ADR-010): what is moved says what it goes before, never a number. When one of the files that need a number cannot be written, those before it are put back to the last byte, or the error names the ones that could not be. A pull that only changes the order is no change for a tab.
What is looked for in the palette is found over the requests as the tree last read them (`finder.rs`).
The page gives it the open tabs a second after they change at the most, and gets them back when the app starts (`open_tabs.rs`): that sends nothing.
A send that ends goes to the history, though its tab was closed; one that is opened again (`history.rs`) is read by the page as any other answer.

### What an agent can do
All of it is in the core (`agents`), and [`mcp.md`](mcp.md) says it for whoever uses it.
[`mcp-security.md`](mcp-security.md) says what could go wrong, and which test proves what stops it. What agents
may use is in `api/agents.toml` of the personal folder (`agents/access.rs`), a collection in an
environment each time, and is read at every call. The folder of a team that it names is looked for
without following a link that a pull can have put there. A request is looked for among the ones that there
are, never by a path that the agent wrote. It is prepared as a person's is, with the same trust and
the same guards, and then `environments/agent_guard.rs` allows less: what would be a question is a
no, only what reads is sent, and it goes only to the environment's `hosts`, whether it has a secret
or not. Those go with the send, so each redirect is looked at too (`send/redirects.rs`). Nobody
looks at the send (`agents/sending.rs`): what the way would ask stops it, and so does taking too
long or bringing too much, the agent's program cancelling it, or the person taking the access back;
what is told is what the history would keep, without what may be a key in an address
(`secrets/keys.rs`). An error is told without the paths of the person's files (`agents/places.rs`) nor
their proxy, which the audit has. Every call waits for its turn when there are too many, and one that
is cancelled meanwhile does nothing and leaves it. Then it is in
`api/audit.db` (`agents/audit.rs`) before it is looked at, and its end before its result is given:
with no audit nothing is sent, or nothing is told.
The app opens it only to read (`apps/desktop/src-tauri/src/agents.rs`), unless a server was cut while
it wrote: then what it left is put right first, as the server would do.

The programs that run agents have the command that starts the server in files of their own, which hold
their keys too. `mcp_clients` writes our entry in them, when the person asks for it, and looks again
at all the rest before it saves: it has to say the same. No error quotes one of those files. It does
not make the folder of a program that is not there, nor write a file that can only be read. A new file
beside theirs that no app has open was left by one that ended in the middle, and is deleted when that
program is looked at again: at once on Windows, and once it is a minute old on macOS and Linux.

### A response that is a stream
A stream of events, or of a JSON on each line, is read while it comes (`body/events`): the list of
its events, and what a language model says in them, joined, are bodies too. The limit of the whole
send is over once a stream starts; one that is cut, or that the person stops, is an answer with
what had come, and says so. It is never opened again on its own, with `Last-Event-ID` or without
it. In the history a stream has no times, and its text is not joined: it could put back together a
secret that was taken out of it in pieces.
