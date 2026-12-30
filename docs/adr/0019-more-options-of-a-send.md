# ADR-019: More options of a send: redirects, HTTP version, the query as it is written, cookies

- **Status:** Proposed
- **Date:** 2026-12-30
- **Work item:** API-90
- **Changes:** ADR-002, with five more fields of `[options]`, and decides its "Sending a query
  value already encoded"; ADR-003, in when HTTP/2 or HTTP/1.1 is spoken. The rest of both holds

## Context
`[options]` says how long a send may take and whether redirects are followed. Some servers need
more:

- One that redirects more times than the 10 that are followed, or a test that wants to stop before.
- One that says that it speaks HTTP/2, and fails with it.
- One that wants its query in one exact way, because it is signed or because it reads it by hand.
- One that answers another thing when an earlier cookie goes with the request.

**The third loses something today.** Rows are written decoded (ADR-002), so an address typed with
`?q=a%2Cb` is sent so from its tab. Saved and opened again, it is sent as `?q=a,b`. It means the
same to most servers, and to one that checks a signature it does not.

## Decision

### The fields
All in `[options]`, of a request and of a `_folder.toml`:

| Field | | Without it |
|---|---|---|
| `max_redirects` | How many are followed, from 1 to 50 | 10 |
| `http_version` | `"1.1"` or `"2"`: only that one | Agreed in TLS, as today. In clear, HTTP/1.1 |
| `encode_query` | `false`: the query goes as it is written | `true` |
| `send_cookies` | `false`: the environment's cookies do not go | `true` |
| `accept_cookies` | `false`: what the answer sets is not taken | `true` |

- **Each is inherited as the ones there are:** field by field, the nearest wins, and the app shows
  in Options what it is worth and which file says it.
- **They hold for the whole send,** with each redirect that is followed.
- **They are part of what is trusted,** as the rest of `[options]`.
- Another value is an error with its line.
- **Not checking the server's certificate is not here.** It is an environment's, and a person's
  own.

### How many redirects
- `follow_redirects` still says whether any is followed, and each of the two is inherited on its
  own: where none is followed, how many says nothing. There is no `0`, so there is one way to say
  "none".
- When that many were followed, the next one is shown as the answer, and the app says that there
  were too many, as today.
- What decides whether one is followed does not change: where a credential goes, what the
  environment asks and its `hosts` are looked at in each one.

### One HTTP version
- **With TLS, only that one is offered.** If the server does not take it, the send stops before
  anything of the request goes, and says that the server does not speak it. It never goes on with
  the other one.
- **In clear, `"2"` speaks HTTP/2 from the first byte,** as ADR-006 does for gRPC. An HTTP proxy is
  asked for a tunnel, as it is for `https`, because what it forwards on its own is HTTP/1.1.
- A connection that was kept is used again only for the same `http_version`.
- Of the types of ADR-006, a gRPC call is HTTP/2 and a WebSocket is opened by HTTP/1.1, whatever
  they inherit. The other one in their own file is an error.

### The query as it is written
With `encode_query = false`:

- **Each row of `query` is written in the file as it goes:** `value = "a%2Cb"` is sent as `a%2Cb`.
  A `+` is a `+`, and a `%` that encodes nothing is a `%`.
- **What a variable is worth goes as it is too.** It has to be encoded already.
- **What cannot be a part of a query stops the send,** and the app says which parameter it is: a
  space, a line break or another control character, `"`, `<`, `>`, `#`, `&`, any letter outside
  ASCII, and an `=` in a name. It is looked at with the variables replaced. Nothing is encoded for
  the person, and nothing is left out.
- The path and what `[auth]` adds to the query are encoded as always.
- **Turning it on or off in a tab does not change the address:** it changes how the rows are shown
  and saved.

### Cookies
- **The two are apart.** To send none and take the new one is signing in again; to send them and
  take none is a request that does not touch the session.
- A `Cookie` header that the person writes goes always.
- With `accept_cookies = false`, a cookie that a redirect sets does not go with the next request
  either. So a sign-in that goes through several addresses may not work.
- It is about the environment's cookies while the app is open. Whether they are kept after closing
  is ADR-018's, and no file says it.

### A complete example
```toml
# .spelaion/apis/shop/_folder.toml
schema_version = 1
name = "Shop"
base_url = "{{shop_url}}"

[options]
http_version = "1.1"
max_redirects = 3
```
```toml
# .spelaion/apis/shop/download-invoice.toml
schema_version = 1
name = "Download an invoice"
method = "GET"
url = "/files/invoice.pdf"
query = [
  { name = "scope", value = "a%2Cb" },
  { name = "signature", value = "{{signature}}" },
]

[options]
encode_query = false
send_cookies = false
```
It is sent by HTTP/1.1, follows 3 redirects at most, and takes the cookies that it is given.

## An earlier version
Each is a field it does not know: that request does not load, and in a `_folder.toml` nothing below
is sent. `schema_version` stays in 1, because nothing already written changes meaning. No version
has been released yet.

## What someone would try
Whoever can change a file of a team's folder. A change is reviewed before anything is sent again,
and besides:

- **To add a parameter, or another request, through a value:** `x&admin=true`, or one with a line
  break. It stops the send.
- **To keep a computer asking for ever,** with a server that always redirects: 50 at most.
- **To take a credential to another server with more redirects:** each one goes through what the
  first one does.
- **To have a request go by a connection of another kind:** the version is part of what a kept
  connection is known by.
- **To have cookies written to a disk:** no field here can.

## Consequences
- **With `encode_query`, what a row means depends on its folder too.** Moving a request to a folder
  that says another thing, or changing the folder's, changes what is sent without changing the
  request's file. It is so with `base_url` and `[auth]` already, and Options says where it comes
  from.
- An importer keeps these settings, where the other format has them, instead of saying that they
  were left out.

## Alternatives
- **`encoded = true` in a row,** instead of `encode_query`. What a row means would be in the row,
  and the app could write it on its own when the address that was typed is not the one that would
  be written, so nobody would have to know that it exists. But it is said row by row, a folder
  cannot give it, and API-90 asks for an option that is inherited. **It is the one to choose if the
  consequence above weighs more than being inherited.**
- **Keeping in the file the whole address, as it was typed.** A changed parameter would not be one
  line of a diff, and the file would say its query twice.
- **`follow_redirects = 3`,** one field that is a yes, a no or a number. A file is read worse, and
  a folder could not say how many without saying that they are followed.
- **`http_version = "2"` that goes on with HTTP/1.1 when there is no other.** It is what happens
  without the field.
- **One field for cookies.** Not sending and not taking are for different things.
- **More than 50 redirects, or no limit.** Nobody has asked for it, and a server that always
  redirects would keep the send going until the person stops it.

## Tested
- The examples against today's JSON Schemas: what they do not know is the new fields, and nothing
  else.
- The app's own code for addresses (`address.ts`), with `?q=a%2Cb`, `?q=a+b` and `?sig=ab%2Fcd%3D`
  typed, saved and opened again: the three are sent in another way than the one that was typed.
- **Not tested:** HTTP/2 in clear with our client, and a server that takes only one of the two.
  Both need a test when this is written.

## Revisit if
- Somebody has a whole signed query in one variable: today's rule stops it, by its `&`.
- HTTP/3 is spoken: `"3"` is one more value.
