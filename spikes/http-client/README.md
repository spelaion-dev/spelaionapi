# Spike: the HTTP client

API-2, the evidence of [ADR-003](../../docs/adr/0003-http-client.md). **Throwaway code**: nothing in
the product depends on it, and CI does not build it. It is its own Cargo workspace, and depends on
`spelaion-transport` by the same tag as the product.

## What is here
- `src/client.rs`: what the ADR proposes. A connection opened step by step, each step timed, and
  `hyper`'s connection-level API over it.
- `src/compared.rs`: `hyper-util`'s pooled client and `reqwest`, doing the same.
- `src/servers.rs`: where `testing/docker`'s servers are, and two more that none of its paths can
  play: one that closes an idle connection at a chosen moment, and one that refuses every HTTP/2
  stream.

## Running it
```sh
docker compose -f ../../testing/docker/compose.yaml up -d --build --wait
cargo run --release                  # everything, in about a minute
cargo run --release -- phases once   # only some parts
```

`cargo run --release --no-default-features --features ring` does TLS with `ring` instead of
`aws-lc-rs`. `trust` also asks `https://example.com` for its page, to see that the system's own CAs
still count; nothing else leaves this machine.

## Results
Windows 11, Docker Desktop, 2026-12-22. `hyper` 1.13.1, `hyper-util` 0.1.22, `reqwest` 0.13.5,
`rustls` 0.23.49, `aws-lc-rs` 1.19.0, `rustls-platform-verifier` 0.7.1.

### phases

Medians of 20 sends of `GET /echo`, each by a new connection and route, in ms:

| | Route | DNS | TCP | TLS | Upload | Wait | Download |
|---|---|---|---|---|---|---|---|
| direct, HTTP/1.1 in clear | – | 0.0 | 0.3 | – | 0.0 | 0.9 | 0.0 |
| direct, HTTPS, HTTP/1.1 | – | 0.0 | 0.3 | 2.4 | 0.0 | 0.5 | 0.0 |
| direct, HTTPS, HTTP/2 | – | 0.0 | 0.3 | 2.3 | 0.0 | 0.7 | 0.0 |
| two hops, HTTP/1.1 in clear | 104.5 | – | 1.6 | – | 0.0 | 42.9 | 0.0 |
| two hops, HTTPS, HTTP/1.1 | 111.4 | – | 1.2 | 2.6 | 0.0 | 0.8 | 0.0 |
| two hops, HTTPS, HTTP/2 | 103.3 | – | 1.2 | 48.6 | 0.0 | 1.4 | 0.0 |

### slow

A slow part is counted where it belongs:

| | Wait | Download |
|---|---|---|
| direct, HTTPS, HTTP/1.1, `/slow/headers?ms=500` | 501.3 | 0.0 |
| direct, HTTPS, HTTP/1.1, `/slow/body?ms=100` | 0.5 | 401.7 |
| direct, HTTPS, HTTP/2, `/slow/headers?ms=500` | 501.9 | 0.0 |
| direct, HTTPS, HTTP/2, `/slow/body?ms=100` | 0.7 | 402.7 |
| two hops, HTTPS, HTTP/2, `/slow/headers?ms=500` | 501.8 | 0.0 |
| two hops, HTTPS, HTTP/2, `/slow/body?ms=100` | 1.3 | 402.3 |

### upload

`POST /echo` with 32 MiB, median of 3, in ms:

| | Upload | Wait |
|---|---|---|
| direct, HTTPS, HTTP/1.1 | 142.9 | 5.1 |
| direct, HTTPS, HTTP/2 | 153.6 | 4.9 |
| two hops, HTTP/1.1 in clear | 264.1 | 56.4 |
| two hops, HTTPS, HTTP/1.1 | 231.8 | 55.2 |
| two hops, HTTPS, HTTP/2 | 215.1 | 49.0 |

### speed

100 MiB (`/lines/104857600`), median of 3:

| | MiB/s |
|---|---|
| direct, HTTP/1.1 in clear | 111 |
| direct, HTTPS, HTTP/1.1 | 98 |
| direct, HTTPS, HTTP/2 | 87 |
| two hops, HTTP/1.1 in clear | 103 |
| two hops, HTTPS, HTTP/1.1 | 102 |
| two hops, HTTPS, HTTP/2 | 83 |

### names

A name with an address where nobody listens (`localhost`, IPv4 only), 5 connections:

| | TCP, ms |
|---|---|
| Both families, 25 ms apart (250 ms when it is not this machine) | 30.7 |
| One address after another | 2043.2 |

### once

Two sends to `/cut/reused`: the first is answered, the second arrives and its connection dies.

| Client | Second send | Arrived in all |
|---|---|---|
| hyper, one connection | failed: connection closed before message completed | 2 |
| hyper-util's pool, as it comes | failed: client error (SendRequest): connection closed before message completed | 2 |
| hyper-util's pool, its retry off | failed: client error (SendRequest): connection closed before message completed | 2 |
| reqwest, as it comes | failed: error sending request: client error (SendRequest): connection closed before message completed | 2 |
| reqwest, `retry::never()` | failed: error sending request: client error (SendRequest): connection closed before message completed | 2 |

Every HTTP/2 stream is reset with REFUSED_STREAM; one send:

| Client | Arrived |
|---|---|
| hyper, one connection | 1 |
| hyper-util's pool, as it comes | 1 |
| hyper-util's pool, its retry off | 1 |
| reqwest, as it comes | 3 |
| reqwest, `retry::never()` | 1 |

4000 sends by a connection the server closes at about the same moment:

| What our side knew | Times | Of them, the request had arrived |
|---|---|---|
| Closed, seen before sending | 2882 | 0 |
| hyper gave the request back unsent | 11 | 0 |
| It failed after being written | 1107 | 1011 |

### headers

Asked for, in this order: [("X-Zeta", "1"), ("accept", "a/b"), ("X-Alpha", "2"), ("x-zeta", "3")]. By the wire:

```text
PURGE /a%2Fb?x=1&x&y= HTTP/1.1
Host: example.test
X-Zeta: 1
X-Zeta: 3
Accept: a/b
X-Alpha: 2
```

### trust

| | |
|---|---|
| Our CA, not told to trust it | TLS: invalid peer certificate: UnknownIssuer |
| Our CA, trusted | 200 OK HTTP/2.0 |
| Another name than the certificate's | TLS: invalid peer certificate: NotValidForName |
| Client certificate asked for, none given | no answer: connection error: received fatal alert: CertificateRequired |
| Client certificate given | 200 OK HTTP/2.0 |
| A public site, with our CA trusted too | 200 OK HTTP/2.0 |
| What TLS agreed on with port 24402 | TLSv1_3, X25519MLKEM768, TLS13_AES_128_GCM_SHA256 |
| What TLS agreed on with port 24404 | TLSv1_3, X25519MLKEM768, TLS13_AES_128_GCM_SHA256 |
| A server that never says anything, given up after 500 ms | stopped in TLS |

### cancel

A send of `/slow/headers?ms=3000` dropped after 100 ms:

| | The connection | A send after it |
|---|---|---|
| direct, HTTPS, HTTP/1.1 | closed | not sent: operation was canceled: connection was not ready |
| direct, HTTPS, HTTP/2 | open | 200 OK in 1.1 ms |

### reqwest

`inside`: 200 OK HTTP/2.0; TCP and TLS together 3.7 ms, of 5.2 ms until the answer
`nowhere`, by reqwest: error sending request for url (https://nowhere/echo): client error (Connect): (the system's words for "the other side closed the connection") (os error 10054)
`nowhere`, by the route itself: could not reach nowhere:443: Failed to open channel (ConnectFailed)
