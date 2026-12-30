# ADR-013: More ways to say who sends a request

- **Status:** Accepted (2026-12-30, by @petilolz)
- **Date:** 2026-12-29
- **Work items:** API-77 (Digest), API-78 (AWS), API-79 (JWT), API-80 (NTLM), API-81 (OAuth 1.0),
  API-82 (WSSE, EdgeGrid, Hawk and ASAP)
- **Changes:** ADR-002, with more types of `[auth]` and one more form of a variable in an
  environment. The rest of ADR-002 holds, and `oauth2` stays reserved for API-23
- **Digest and NTLM also need** ADR-014: they cannot be done with one request

## Context
`[auth]` has a user and a password, a token and an API key. Company servers and clouds ask for
others, and most of them sign: they take a secret and make of it, and of the request, something that
is worth only for that request.

## Decision

### The types
†: it holds a variable, and a literal is an error, as in `token` and `password` today.

| `type` | Needs | Can have |
|---|---|---|
| `digest` | `username`, `password` † | – |
| `ntlm` | `username`, `password` † | `domain`, `workstation` |
| `aws` (Signature Version 4) | `access_key` †, `secret_key` †, `region`, `service` | `session_token` † |
| `jwt` | `algorithm`, `key` †, `claims` | `header`, `expires_in`, `in`, `name`, `prefix` |
| `oauth1` | `signature`, `consumer_key` | `consumer_secret` †, `token`, `token_secret` †, `key` †, `in`, `realm`, `callback`, `verifier`, `body_hash` |
| `wsse` | `username`, `password` † | – |
| `edgegrid` | `client_token` †, `client_secret` †, `access_token` † | `signed_headers` |
| `hawk` | `id`, `key` † | `algorithm`, `ext`, `payload_hash` |
| `asap` | `issuer`, `audience`, `key_id`, `key` † | `subject`, `expires_in` |

- **`jwt`:** `algorithm` is HS, RS, PS or ES, with 256, 384 or 512; `none` is refused. `claims` and
  `header` are JSON, as text, with variables. With `expires_in`, in seconds, the app writes `iat`
  and `exp` from the moment of the send. It goes in `Authorization` with `Bearer`, unless `in`,
  `name` or `prefix` say another thing.
- **`oauth1`:** `signature` is `hmac-sha1`, `hmac-sha256`, `hmac-sha512`, `rsa-sha1`, `rsa-sha256`,
  `rsa-sha512` or `plaintext`. With `plaintext` and no TLS, each send asks the person: no file says
  yes for them.
- **`ntlm`** is version 2 alone. It uses the user that the request says, never the one who is signed
  in to Windows.

### What is the same in all of them
- **The nearest wins, whole** (ADR-002). A request has one. A header of the person's that the type
  writes too, such as `Authorization` or `X-Amz-Date`, is an error that names both files.
- **It is worked out last,** over what is really sent, with everything replaced. A body in a file is
  read in pieces, and what was read to sign is what is sent.
- **It goes only to the server of its folder or of its request.** An answer that points to another
  server is followed, if it is, with no credential and with no signature. On the same server, it is
  signed again for the new address.
- Neither the secret nor what was made with it reaches the history, a log or an error.

### A private key in a file
A key for RS, PS, ES or RSA has several lines, and may not fit in the system's keychain. So **a
variable of an environment can also be `{ secret_file = "…" }`:** what that file has, read when it
is sent and secret as the others.

- In a person's own environment, any path. **In a team's, one `${user.name}` or one `${env:NAME}`
  and nothing else,** whose value is a whole path: the rule of ADR-004, for the same reason.
- **It goes only in a `key` of `[auth]`.** In an address, a header or a body it stops the send: a
  key signs and is never sent.

### A complete example
```toml
# .spelaion/apis/files/_folder.toml
schema_version = 1
name = "Files"
base_url = "https://{{bucket}}.s3.eu-west-1.amazonaws.com"

[auth]
type = "aws"
access_key = "{{aws_access_key}}"
secret_key = "{{aws_secret_key}}"
session_token = "{{aws_session_token}}"
region = "eu-west-1"
service = "s3"
```
```toml
# .spelaion/apis/shop/reports/daily.toml
schema_version = 1
name = "Daily report"
method = "GET"
url = "https://reports.shop.example/daily"

[auth]
type = "jwt"
algorithm = "RS256"
key = "{{reports_key}}"
claims = '''
{ "iss": "shop", "aud": "reports", "sub": "{{api_user}}" }
'''
expires_in = 300
```
```toml
# .spelaion/environments/production.toml
schema_version = 1
name = "Production"
env = "prod"
hosts = ["*.s3.eu-west-1.amazonaws.com", "reports.shop.example"]

[variables]
bucket = "shop-invoices"
api_user = "${user.shop_user}"
aws_access_key = { secret = "keychain" }
aws_secret_key = { secret = "keychain" }
aws_session_token = { secret = "prompt" }
reports_key = { secret_file = "${user.shop_reports_key}" }
```

## An earlier version
It refuses a `type` that it does not know, with its line. **It never sends the request without it:**
in a request, that one does not load; in a `_folder.toml`, nothing below is sent. An environment
with a `secret_file` does not load.

## In a review
Another `type` and each field are a line, and the secrets are read as the names of their variables.
What is trusted is that text.

## What someone would try
- **To take the signature to their server,** with another `url` in the request: an inherited
  credential stays with its folder's `base_url` (ADR-002). In the same file, it is a change to
  review, and `hosts` has the last word.
- **To have a private key of the person's sent,** with a `secret_file`: a team cannot write a path,
  and what a file has goes nowhere but to sign.
- **To write a weaker way,** such as `plaintext` or `none`: the first asks every time, and the
  second does not exist.
- **To use a signature again:** most have a time and a random part. A `jwt` with no `expires_in` nor
  `exp` is good for ever, and the window says so.

## Alternatives
- **One type `signature` with a recipe** of what is signed. It would cover them all, and nobody
  could write one without the server's manual open.
- **Plugins.** ADR-005 leaves them out.
- **`key = "@shop.pem"`, a file named in the request.** A team's file would name one of the person's
  computer.
- **Reading `~/.aws` on its own.** Which profile is used would be nowhere. A profile that the person
  chooses in an environment of their own is API-78's to propose.

## Tested
- The examples against today's JSON Schemas: refused in `auth`, and in the variable with
  `secret_file`, and in nothing else.
- **Not tested:** any signature. Each item has to pass the published examples of its own.

## Not decided
- A certificate or a key in the keychain of the system (ADR-004 has it as what would change it).

## Revisit if
- One of the last four turns out to be asked for by nobody: it can be left undone without touching
  the rest.
