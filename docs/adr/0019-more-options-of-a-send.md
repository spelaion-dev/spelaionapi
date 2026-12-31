# ADR-019: More options of a send: redirects, HTTP version, the query as it is written, cookies

- **Status:** Accepted (2026-12-30, by @petilolz)
- **Date:** 2026-12-30
- **Work item:** API-90
- **Changes:** ADR-002, with four more fields of `[options]` and one of a row of `query`, and
  decides its "Sending a query value already encoded"; ADR-003, in when HTTP/2 or HTTP/1.1 is
  spoken. The rest of both holds

## Context
`[options]` says how long a send may take and whether redirects are followed. Some servers need
more:

- One that redirects more times than the 10 that are followed, or a test that wants to stop before.
- One that says that it speaks HTTP/2, and fails with it.
- One that wants its query in one exact way, because it is signed or because it reads it by hand.
- One that answers another thing when an earlier cookie goes with the request.

**The third loses something today.** Rows are written decoded (ADR-002), so an address typed with
`?q=a%2Cb` is sent so from its tab. Saved and opened again, it is sent as `?q=a,b`. It means the
same to most servers, and to one that checks a signature it does not. Whoever it happens to does not
know why, so an option to look for would not help them.

## Decision

### The fields
Four in `[options]`, of a request and of a `_folder.toml`:

| Field | | Without it |
|---|---|---|
| `max_redirects` | How many are followed, from 1 to 50 | 10 |
| `http_version` | `"1.1"` or `"2"`: only that one | Agreed in TLS, as today. In clear, HTTP/1.1 |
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
**What was typed in an address is what is sent, also once it is saved.** For that a row of `query`
can have `encoded = true`: its `name` and its `value` are written in the file as they go, so
`value = "a%2Cb"` is sent as `a%2Cb`. It is of that row alone, and no folder gives it. A row of
headers or of a form does not have it.

- **The app writes it on its own,** when it saves a row that would be sent in another way without
  it, and only then. `a%2Cb`, `a+b` and `filter%5Bstatus%5D` need it; `a,b`, `a%20b` and
  `C%C3%A1diz` do not. What it writes is what was being sent.
- **What a variable is worth is encoded, as in any other row:** all but letters, digits and `-._~`.
  So is what is made up (ADR-008). `name%3D{{name}}` with `José` goes as `name%3DJos%C3%A9`, saved
  or not, and no value can say more than one parameter. In a row that is only `{{signature}}` the
  mark changes nothing, and `spelaionapi check` warns of it: the variable has to have the signature
  decoded.
- **What an address would not leave as it is cannot be in one:** a space, a line break or another
  control character, `"`, `'`, `<`, `>`, `#`, `&`, any letter outside ASCII, a `%` that encodes
  nothing, and an `=` in a name. It is an error of the file, with its line and its parameter, so
  nothing is sent. Nothing is encoded for the person, and nothing is left out.
- The path and what `[auth]` adds to the query are encoded as always.
- **Whatever looks for a parameter by its name,** to hide a secret or to let an agent see it, reads
  the name decoded.

**What the person sees** is what there is today, with no option and no mark on the screen: the
address says `a%2Cb`, and the table, `a,b`.

- **Editing it in the address,** it is what is typed.
- **Editing it in the table,** the half that was edited is encoded whole, as a variable's value is:
  `a,b` changed to `a,c` is `a%2Cc`. The other half stays as it was. The address shows it at once.
- **Editing its file,** `value` is what goes. Without the mark, `a%2Cb` is a text with a `%`, as in
  any row, and is sent as `a%252Cb`.
- When it is saved again, the mark is written or taken off by the same rule. A row that nobody
  changed stays as its file has it.

**An import** writes the mark by the same rule, for what somebody wrote encoded:

- **cURL:** its address is one that was typed.
- **Postman, Bruno, Insomnia, Yaak and Hoppscotch:** a parameter that is written encoded, and that
  the program sends so, has the mark. Where the program is told to encode what is written, the row
  is a text as any other, with no mark, though a `,` went as `%2C` there.
- Where it is told to encode nothing (`disableUrlEncoding`, `encodeUrl = false`), what a variable
  is worth is not encoded there, and here it is. The import says it of each request that has a
  variable in its query.
- **OpenAPI:** what it writes as it is sent, the query of a path and, since 3.2, a `serializedValue`,
  is like an address that was typed. All else that it says is a text.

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
  { name = "scope", value = "a%2Cb", encoded = true },
  { name = "signature", value = "{{signature}}" },
]

[options]
send_cookies = false
```
With a signature that is `x/y=`, it asks for `/files/invoice.pdf?scope=a%2Cb&signature=x%2Fy%3D`. It
is sent by HTTP/1.1, follows 3 redirects at most, and takes the cookies that it is given.

## An earlier version
Each is a field it does not know: that request does not load, and in a `_folder.toml` nothing below
is sent. `schema_version` stays in 1, because nothing already written changes meaning. No version
has been released yet.

## What someone would try
Whoever can change a file of a team's folder. A change is reviewed before anything is sent again,
and besides:

- **To add a parameter, or another request, through a value:** `x&admin=true`, or one with a line
  break. In a row with the mark it is an error of its file, and in what a variable is worth it is
  encoded.
- **To hide a secret's name from whoever looks for it,** as `api%5Fkey`: names are read decoded.
- **To keep a computer asking for ever,** with a server that always redirects: 50 at most.
- **To take a credential to another server with more redirects:** each one goes through what the
  first one does.
- **To have a request go by a connection of another kind:** the version is part of what a kept
  connection is known by.
- **To have cookies written to a disk:** no field here can.

## Consequences
- **What a row means is in the row.** Moving a request to another folder, or changing the folder,
  does not change how its query goes.
- A review of a change shows `value = "a%2Cb", encoded = true`, which is read worse than `a,b`. Only
  the rows that need it are so.
- **A value that is encoded already cannot be in a variable.** It has to be decoded there, and what
  is sent has all its signs encoded, which is how most signatures are made.
- **A variable no longer ends a `%` that is before it.** What is typed as `%{{x}}` or `%4{{x}}` goes
  as `%25` or `%254` and then what `x` is worth; before this, with an `x` that was `41`, `%{{x}}`
  was an `A`. Whoever used it so has to write the letter in the variable.
- An importer keeps the settings of redirects, of the version and of cookies, where the other format
  has them, instead of saying that they were left out.

## Alternatives
- **`encode_query = false` in `[options]`,** inherited as the rest. Whoever loses a `%2C` does not
  know which option to look for, and what a row means would depend on the folder it is in: moving a
  request would change what it sends without changing its file.
- **A variable's value as it is in a row with the mark,** as if it were encoded already. The app
  writes the mark on its own, so typing a `%3D` beside `{{name}}` would change how `{{name}}` goes:
  one with a space would stop the send, and one with a `&` would be two parameters.
- **A mark that is seen and changed in the table.** It would be one more thing to understand, and
  the address says already how each parameter goes.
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
- The app's own code for addresses (`address.ts`), with 20 queries typed, saved and opened again.
  Nine are sent in another way than the one that was typed, as `a%2Cb`, `a+b`, `ab%2Fcd%3D`,
  `filter%5Bstatus%5D`, `%FF` and `name%3D{{v}}`. The other eleven are sent the same.
- **Not tested:** HTTP/2 in clear with our client, and a server that takes only one of the two.
  Both need a test when this is written.

## Revisit if
- Somebody has a value that is encoded already in a variable, or a whole signed query in one: here
  they are encoded again.
- HTTP/3 is spoken: `"3"` is one more value.
