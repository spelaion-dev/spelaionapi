# `type = "oauth2"`: a token that is asked for when a request is sent

A request can go with a token of OAuth 2.0. Its file says how the token is asked for, and never what
it is: the app asks for it in the send that needs it, and keeps it in memory.
[ADR-002](adr/0002-requests-and-environments.md) keeps the type `oauth2` of `[auth]` for this; here
is what it has. Its JSON Schema is in [`schema/request.schema.json`](../schema/request.schema.json)
and [`schema/folder.schema.json`](../schema/folder.schema.json).

```toml
# .spelaion/apis/shop/_folder.toml: the request is of a program
[auth]
type = "oauth2"
grant = "client_credentials"
token_url = "https://login.shop.example/oauth/token"
client_id = "{{shop_client}}"
client_secret = "{{shop_secret}}"
scope = "orders:read orders:write"
```

```toml
# .spelaion/apis/shop/_folder.toml: a person says yes in their browser
[auth]
type = "oauth2"
grant = "authorization_code"
authorization_url = "https://login.shop.example/oauth/authorize"
token_url = "https://login.shop.example/oauth/token"
client_id = "shop-desktop"
scope = "openid orders:read"
redirect_url = "http://127.0.0.1:8765/callback"
```

As any other `[auth]`, it is of a request or of a folder, the nearest wins whole, and what a folder
gives goes only to the server of its `base_url`.

## Fields

| `grant` | |
|---|---|
| `client_credentials` | The client asks for itself, and no person is asked anything (RFC 6749, 4.4) |
| `authorization_code` | The person says yes in their browser (RFC 6749, 4.1), always with PKCE and `S256` (RFC 7636) |

| Field | `client_credentials` | `authorization_code` | |
|---|---|---|---|
| `token_url` | Yes | Yes | The whole address that gives tokens |
| `authorization_url` | – | Yes | The whole address that the browser opens |
| `client_id` | Yes | Yes | What the server knows the client by |
| `client_secret` | Yes | Optional | Holds a variable, as `password` and `token` do: a literal is an error. Without it the client is a public one |
| `scope` | Optional | Optional | Separated by spaces. By default, what the server gives to one that says none |
| `redirect_url` | – | Optional | Where the browser comes back to, on this computer. By default, `http://127.0.0.1/callback` |

- **All of them can have variables** but `redirect_url`. **Nothing that can be seen has a secret:** an
  address is seen on its way, and all that the browser opens stays in its history. So a secret in an
  address stops the send, and with `authorization_code`, one in `client_id` or in `scope` too.
- **An address may have a query**, for what a server asks for besides, such as `?audience=orders`. It
  has no `#`, no user and no password. In `authorization_url`, what only a send can say is an error:
  `response_type`, `response_mode`, `client_id`, `redirect_uri`, `scope`, `state`, `code_challenge` and
  `code_challenge_method`.
- **`redirect_url` is `http://127.0.0.1`,** with a port or without one, and a path. With no port it is
  any that is free, which a server has to take (RFC 8252, 7.3); for one that does not, write the same
  one that it knows. `localhost` is not taken: it can be another address.

## When a token is asked for
- **Only in a send that the person made,** before the request goes, if there is no token for it. Each
  time, the answer says so, and what it was asked for with.
- **There is one** for each environment and for each thing that it is asked for with: two requests that
  say the same share it, and two environments never do. Two sends at once ask for one.
- **It is asked for again** when it is about to end, by its `expires_in`, or when the API has said 401 to
  it. That 401 is the answer that is shown: **the request is not sent again.** The next one that the
  person sends goes with another token.
- **What is said to one send is for the ones that wait with it:** if the person says no, or nobody comes
  back, no other page opens for them.
- **If the server gave one that renews it** (`refresh_token`), that is what is asked with. When it is not
  good any more, the person is asked in the browser, in the same send. While the server is only busy, the
  send fails and it is kept.
- **It is forgotten when the app closes.** Nothing of it is written: not in a file, in the history, in a
  log or in an error.

## How it is asked for
- **As the standard says it by default:** a `POST` with a form, with the client's `client_id` and secret
  in `Authorization: Basic`. A public client goes with its `client_id` in the form. The token goes to the
  API in `Authorization: Bearer`, and one of another type is not sent.
- **By the way of its environment:** its network profile, if it has one. The browser goes by its own.
- **The server of tokens is verified, whatever the environment says,** and is shown no client
  certificate. Only when it is the very server of the request does what `[tls]` says hold for both.
- **A redirect of it is not followed,** and is told as what it is: not a token.
- **It is asked by `https`.** With `http`, what goes there can be read on its way, so an address of
  either field that begins with it is only for a server of this computer: `localhost`, `127.0.0.1` or
  `[::1]`. Any other one stops the send.
- **The servers of both addresses have to be in the environment's `hosts`,** if it says them, as the
  server of the request. Who has the page and who gives the token are sometimes two.
- **An environment that asks before it sends** says whose page the browser would open, and who would be
  asked for the token.

## The browser
- **It is opened by the send,** and never by a file, a test or something that comes back.
- **It comes back to this computer.** Nothing listens but while it is waited for, only on `127.0.0.1`, and
  for ten minutes at the most. Cancelling the send closes it.
- **What comes back is taken once, and only with the `state` of this send.** Anything else, from a page
  or a program of this computer, is answered with an error and changes nothing.
- **An answer that says that it is of another server is not used** (`iss`, RFC 9207), and the send fails: a
  server could send the browser on to another one, to be given the code of that one. It has to be of the
  server of `authorization_url` or of `token_url`; the rest of `iss` is not looked at, as no field says
  what it should be. Not every server says it, and an answer without it is taken.
- **A code that somebody else reads is worth nothing to them:** it is changed for a token only with the
  verifier of PKCE, which does not leave the app but to `token_url`.

## In a team's folder
`token_url` and `authorization_url` say who gets the credential, and who asks the person for theirs. A
change of either is reviewed as any other of the folder, with both addresses whole, and until then
nothing is sent, no token is asked for and no browser is opened.

## What is left for later
What it does not have yet goes in new fields and new values of `grant`, and a file of today will mean
the same: other ways to ask, who the client is said in the form or with a signed assertion, more
parameters for each address, and another place or name for the token in the request.

## An earlier version
`oauth2` is a type that it does not know: that request or folder does not load, with its line, and
the rest do.
