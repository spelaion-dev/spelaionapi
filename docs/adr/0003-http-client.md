# ADR-003: The HTTP client: `hyper` by connection, with `rustls`

- **Status:** Accepted (2026-12-22, by @frglez)
- **Date:** 2026-12-22
- **Work item:** API-2
- **Builds on:** ADR-001 (`spelaion-transport` gives a byte stream to a target); ADR-002 (what a
  request says)

## Context
The client has to do four things that a usual HTTP library hides or does its own way:

1. **Send over a stream it did not open:** the one `spelaion-transport` gives after a proxy or
   several SSH hops.
2. **Time each part,** and say in which one a send failed.
3. **Never send twice.** "Nothing is ever sent again on its own: not after a cut connection, not
   by the HTTP library."
4. **Leave redirects, cookies and credentials to the core,** which decides where each may go.

A spike tried `hyper` and `reqwest` against `testing/docker`, directly and through both bastions.
Its code, how to run it and one whole run are in [`spikes/http-client`](../../spikes/http-client).

## Decision

### 1. `hyper`, one connection at a time
- The core uses `hyper::client::conn::{http1, http2}`: it gives them a stream and sends by it.
  `hyper-util` is used only to join `hyper` with tokio, not for its `Client`.
- HTTP/2 or HTTP/1.1 is agreed in TLS (ALPN). In clear, HTTP/1.1.
- No `reqwest`, and no other library that sends for us.

### 2. The parts of a send
Each is a step of our own code, so each has its time, its limit and its error:

| Part | Direct | Through a network profile |
|---|---|---|
| Route | – | The proxy and every hop |
| DNS | The system's resolver | – (the name is resolved at the far end) |
| TCP | The first address that answers | The channel from the last hop |
| TLS | Handshake and verification | The same |
| Upload | Until the body's last piece is handed over | The same |
| Wait | Until the answer's status and headers | The same |
| Download | Until the body ends | The same |

- A part that did not happen has no time, rather than zero: a connection used again has only the
  last three.
- A body is given to `hyper` in pieces of 64 KiB. In one piece it counts as sent at once, and its
  time is taken for the server's.
- **Addresses are tried by turns,** IPv6 first, each 250 ms after the one before (RFC 8305), and
  25 ms when all are this machine's. `localhost` is IPv6 first, and many servers under
  development listen on IPv4 only: one address after another took 2 seconds on Windows.

### 3. Connections kept, and never a second send
- The core keeps its own idle connections. One is used again only for the same environment,
  route, scheme, host, port and TLS settings.
- **Once any of a request may have been written, a failure is the person's to see.** The error
  says that the server may have received it.
- `hyper` tells the other case apart: `try_send_request` gives the request back when nothing of
  it was written. Only then, and only on a connection that was being used again, the core opens
  another and sends by it. That is the first send, not a second.

### 4. TLS: `rustls`, with `aws-lc-rs` and the system's trust
- **`rustls-platform-verifier`** decides whether a certificate is trusted, as the system would: a
  company's own CA, installed by its administrators, works with nothing to configure. A CA of
  an environment (API-27) is added to the system's, for that environment.
- **`aws-lc-rs` does the cryptography,** not `ring`, which `spelaion-transport` uses. `rustls`
  0.23.48 deprecates its `ring` provider because it has no post-quantum key exchange, and the
  family already uses one for SSH.

### 5. What the core does itself
Redirects (API-28), cookies (API-25), credentials (API-22), decompression (API-8) and time
limits. `hyper` does none of them, so none can happen without us.

## Evidence
Windows 11 and Docker Desktop on one machine, on 2026-12-22, in release mode. There is no real
network in any figure.

**It sends over the route, and each part is timed.** Medians of 20 sends, each by a new
connection and a new route, in ms. The server itself confirmed the protocol of each one:

| | Route | DNS | TCP | TLS | Wait |
|---|---|---|---|---|---|
| Direct, HTTPS, HTTP/1.1 | – | 0.0 | 0.3 | 2.4 | 0.5 |
| Direct, HTTPS, HTTP/2 | – | 0.0 | 0.3 | 2.3 | 0.7 |
| Two hops, HTTPS, HTTP/1.1 | 111.4 | – | 1.2 | 2.6 | 0.8 |
| Two hops, HTTPS, HTTP/2 | 103.3 | – | 1.2 | 48.6 | 1.4 |

A server that waits 500 ms before answering adds them to the wait, and one that stops for 400 ms
in the middle of its body adds them to the download.

About 45 ms appear once per new route, in TLS or in the wait: TLS through two hops took 2.6 ms in
some runs and 47 in others. It looks like the stall SpelaionSSH's ADR-003 traced to the servers'
TCP. A route that stays open would pay it once.

**What is sent again.** A server that refuses every HTTP/2 stream (`REFUSED_STREAM`) counted what
arrived from one send:

| | Arrived |
|---|---|
| `hyper`, by connection | 1 |
| `hyper-util`'s `Client`, with or without its retry | 1 |
| `reqwest`, as it comes | **3** |
| `reqwest`, with `retry::never()` | 1 |

**What can be known when a kept connection dies.** 4,000 sends by a connection that the server
closed at about the same moment:

| What our side knew | Times | The request had arrived |
|---|---|---|
| It was closed, before sending | 2,882 | 0 |
| `hyper` gave the request back | 11 | 0 |
| It failed after being written | 1,107 | 1,011 |

The last row is why it is never sent again: nine in ten had arrived. How often each happens says
nothing: the test looks for that moment.

**Cancelling** is dropping the send. In HTTP/1.1 it closes the connection. In HTTP/2 it ends only
that stream: the next send by the same connection was answered in 1 ms.

**`aws-lc-rs`** builds on Windows with neither CMake nor NASM installed, passes our `deny.toml`
as it is, and makes the spike's program 1.3 MB larger (12.4 to 13.7 MB) with both libraries in
it. TLS agreed on `X25519MLKEM768`.

## Alternatives
- **`reqwest`.** Its connector cannot be given a stream: its types are sealed, and what it accepts
  is a TCP address, a Unix socket or a Windows named pipe. Through a route it needs a port of
  this machine, which any other program here can connect to. That was tried, and it works, but:
  - TCP and TLS come as one time;
  - when the route cannot reach the server, it says that the connection was closed. The route's
    own error said which host could not be reached;
  - it sends again unless told not to, and its redirects and cookies are what we would turn off.
- **`hyper-util`'s `Client`.** It takes a connector of ours, so a route fits, and its retry can be
  turned off. But its pool decides when to connect and which connection a send takes. We would
  have to get each part's time out of the connector, and trust its idea of "the same server"
  instead of ours, which includes the environment.
- **`libcurl`.** It has the times of each part. It is C, it wants a socket, and SSH streams are
  not one. Not tried.
- **`ring` for TLS too.** One library instead of two and 1.3 MB less, but on a provider that is
  already deprecated.
- **Mozilla's list of CAs inside the program.** The same everywhere, but it does not know a
  company's own CA, which is what internal APIs use.

## Consequences
- The pool is ours to write and test. It is small: a person sends a few requests at a time.
- **Header names lose the capitals they were typed with.** `hyper` keeps them in lower case. In
  HTTP/1.1 we send `Content-Type`, not `content-type`, for old servers that expect it; HTTP/2 has
  only lower case. The interface must not promise more.
- **Rows with the same header name go together,** where the first one was. Their own order is
  kept, which is what has a meaning; the order between different names has none.
- On Windows the system checks whether a certificate was revoked, over the machine's own network
  and not the environment's route. It can take up to 10 seconds, and it blocks the thread. So a
  connection is opened in a task of its own, and a time limit or a cancel does not wait for it.
- A server that asks for a client certificate and gets none fails after TLS, when it is sent the
  request (TLS 1.3). The error has to say so in words of ours.

## Not verified
- Linux and macOS. The spike ran only on Windows; API-7's tests run on both in CI, without Docker
  on macOS.
- Upload of a body larger than memory, and an answer that arrives before the upload ends.
- The 10 seconds of a revocation check: read in the verifier's code, not seen.

## Revisit if
- `hyper` stops telling a request that was not written from one that may have been.
- HTTP/3 is asked for: it does not go over a byte stream, so it could not use a route.
- `spelaion-transport` moves to `aws-lc-rs`: then `ring` leaves the program.
