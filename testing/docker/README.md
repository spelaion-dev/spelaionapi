# Test servers

What the tests send requests to: an HTTP server that misbehaves on request, the same server as
another host, the same server again behind two SSH bastions, and a server that gives OAuth 2.0
tokens. Everything listens on
`127.0.0.1` only, on fixed ports that SpelaionDB's and SpelaionSSH's environments do not use.

## Starting and stopping them

With Docker (Docker Desktop on Windows and macOS), from this folder:

```sh
docker compose up -d --build --wait
```

The first time it builds two small images and makes the certificates and keys in `./keys`. To
try everything this page says:

```sh
docker compose run --rm --build check
```

The tests that send to them are ignored unless they are asked for, from the repository's folder:

```sh
cargo test -p spelaionapi-core --test send_docker --test route --test oauth_docker -- --ignored
```

To stop them:

```sh
docker compose down
```

## The servers

| Address | Inside | What it is for |
|---|---|---|
| `http://127.0.0.1:24401` | `web:80` | HTTP/1.1 without TLS |
| `https://127.0.0.1:24402` | `web:443` | TLS with our own CA; HTTP/2, or HTTP/1.1 for a client that asks for it |
| `https://127.0.0.1:24403` | `web:8443` | TLS with a server that has no HTTP/2 |
| `https://127.0.0.1:24404` | `web:9443` | Client certificates: without one of our CA the connection is refused |
| `127.0.0.1:24405` | `web:7` | Timeouts: it accepts a connection and never says anything, so neither a TLS handshake nor a response ever ends |
| `http://127.0.0.1:24411`, `https://127.0.0.1:24412` | `other:80`, `other:443` | Another host, for redirects: what must not receive a credential. It counts its own requests |
| `http://127.0.0.1:24431` | `oauth:4444` | OAuth 2.0: where a person is asked (`/oauth2/auth`) and where tokens are given (`/oauth2/token`). It is [Ory Hydra](https://github.com/ory/hydra), and takes no code without PKCE |
| `http://127.0.0.1:24432` | `oauth:4445` | Who administers it, with no password: it makes clients, says yes or no for the person, and says whether a token is good |
| `127.0.0.1:24421` (SSH) | `bastion1:22` | The first hop of the route |
| from bastion1 | `bastion2:22` | The second hop |
| from bastion2 | `inside:80`, `inside:443` | A server reachable only through both bastions |

- `web`, `other` and `inside` are the same program and answer the same paths.
- From this machine, `web` and `other` differ only in the port. For two different host names, use
  `127.0.0.1` for one and `localhost` for the other: the certificate is valid for both.
- `oauth` has no clients, and forgets the ones it is given when it stops: each test makes its own.
- The bastions take the user `spelaion` with the key `id_ed25519`, and only forward: no shell, no
  password.

## What the HTTP servers answer

| Path | Answer |
|---|---|
| `/echo` | What arrived, as JSON: `method`, `url`, `protocol`, `host`, `headers`, `body` (only if it has at most 64 KiB), `body_bytes`, `body_sha256`, `tls` and `client_certificate`. Header names come with their capitals normalized and without their order |
| `/seen/NAME` | How many requests with `?id=NAME` have reached this server, at any path. A request is counted when it arrives, before it is answered: this is how a test proves that it was sent once |
| `/redirect/STATUS?to=ADDRESS` | That status (300 to 399) with `Location: ADDRESS`, as it was given |
| `/compressed/gzip`, `/br`, `/zstd` | The same JSON document in that encoding, whatever the client accepts. `/compressed/identity` is the document itself |
| `/lines/BYTES` | That many bytes of text, in numbered lines of 16 bytes: what is at any offset is known without the rest |
| `/slow/headers?ms=1000` | Nothing for that long, then a response |
| `/slow/body?ms=1000` | Five lines, with that pause between them |
| `/cut/connection` | Nothing: the connection closes once the request has arrived |
| `/cut/stream` | The same for that request only: in HTTP/2 its stream is reset and the connection goes on. In HTTP/1.1 the connection closes |
| `/cut/body` | 1600 bytes of the 3200 it announced, then a cut |
| `/cut/chunked` | 1600 bytes without an announced length, then a cut |
| `/cut/afterwards` | A whole response, and 200 ms later the connection closes. The response does not announce it, but a client that watches its idle connections sees it and opens another |
| `/cut/reused` | A whole response to the first request of a connection. When another arrives by the same connection, nothing: it closes. It is what a client sees when its pool gives it a dead connection, every time. A client that sends again on its own is caught: two requests with `?id=NAME` count three in `/seen/NAME` |

## The keys

`./keys` is made on the first `up`, ignored by git and kept afterwards. They are test values: no
system trusts this CA, and nothing outside this folder accepts them.

| File | What it is |
|---|---|
| `ca.pem` | The CA a client must be told to trust |
| `client.pem`, `client-key.pem` | The client certificate for port 24404 |
| `id_ed25519` | The SSH key for both bastions. OpenSSH's own client wants a private copy (`chmod 600`) |
| `known_hosts` | The bastions' host keys, as `[127.0.0.1]:24421`, `bastion1` and `bastion2` |

To make them again, stop the servers, delete `./keys` and start them.
