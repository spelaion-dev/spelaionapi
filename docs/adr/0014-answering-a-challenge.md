# ADR-014: Digest and NTLM: a request that goes again when the server asks who sends it

- **Status:** Accepted (2026-12-30, by @petilolz)
- **Date:** 2026-12-29
- **Work items:** API-77 (Digest) and API-80 (NTLM)
- **Changes:** ADR-003, "Connections kept, and never a second send", and the rule of `AGENTS.md`
  that says the same. It is the first exception to it. The rest of ADR-003 holds
- **Builds on:** ADR-013, the types `digest` and `ntlm`

## Context
"A request is sent only because someone asked for it, and once." It is one of our rules, because a
payment that goes twice is paid twice. ADR-003 measured it: when a connection is cut, nine requests
in ten had arrived.

Digest and NTLM do not work with one request. The server has to say something first, that nobody can
know before: it answers 401 with a challenge, and only a second request, made with it, is served.
Either the rule has an exception, or these two do not exist here.

**It is another case than a cut connection.** There, nobody knows whether the server did what it was
asked. Here, it has answered, whole, that it did not: 401 says that the request was not served for
lack of credentials (RFC 9110).

## Decision
**A request goes again on its own in this case, and in no other:**

1. its `[auth]` is `digest` or `ntlm`, written by a person in the request or its folder;
2. the server answered 401, whole, with a challenge of that same type;
3. it is to the same scheme, host and port, with the same method and address;
4. it is the first time in that send.

**Whatever comes then is the answer.** A second 401 is a wrong password and is shown as such: there
is no third.

### Digest
- **The first goes whole, as it was asked for,** and with no credential. If the server does not ask
  who it is, that is the answer, and it went once.
- The second is the same, body included, with its `Authorization`. Of several challenges, the
  strongest that we know is answered: SHA-256 before MD5.
- For the next requests in the same environment to the same server, the challenge that is known is
  used from the start, and they go once. If the server says that it is too old, it is point 2 again.

### NTLM
It signs the connection, so all goes by one, of HTTP/1.1:

| | What goes | With what |
|---|---|---|
| 1 | The request, whole | No credential. If it is not refused, that is the answer |
| 2 | A step of NTLM, **with no body** | Only after the server has said that it wants NTLM |
| 3 | The request, whole | The answer to its challenge |

**What was asked for goes twice at most.** That connection serves nothing else afterwards, and is
closed.

### Around it
- **The window and the history show each one,** with its status and its times. Nothing is done and
  not told.
- **A guarded environment asks once,** before the first: it is the same method on the same server.
- **After any other failure nothing goes again:** a cut connection, a limit of time, a cancel or a
  401 cut in the middle.
- An answer of the second that points to another server is followed as always: with no credential. A
  challenge from there is not answered.

### A complete example
```toml
# .spelaion/apis/cameras/_folder.toml
schema_version = 1
name = "Cameras"
base_url = "https://camera.shop.example"

[auth]
type = "digest"
username = "viewer"
password = "{{camera_password}}"
```

What the window shows of one send:

```text
POST /snapshots    401   12 ms   The server asks who it is (Digest, SHA-256)
POST /snapshots    201   31 ms
```

## An earlier version
It does not know `digest` nor `ntlm`, and refuses the file (ADR-013). It never sends one without its
credential.

## In a review
`auth.type` that changes to `digest` or `ntlm`. That it means a second request is said there by the
app, with a sentence.

## What someone would try
- **To have a request repeated for ever,** with a server that always answers 401: it goes twice.
- **To have a payment made twice,** with a server that does it and then answers 401: that server is
  broken or bad, and could charge twice with one request too. The person sees both.
- **To get the password with a challenge from another server:** it is not answered. From the right
  one, what goes is a digest, which whoever has it can try passwords against: so it goes only where
  the password would.
- **To ask for `Basic` in the place of Digest,** which would give the password as it is: a challenge
  of another type is not answered.
- **To use the NTLM answer on another server at the same time,** a known attack: with TLS, it is
  tied to that server's certificate, and the user of Windows is never offered on its own.

## Alternatives
- **Leaving both out.** The rule stays whole, and whoever has a camera, a printer or an old Windows
  server cannot use the app with it.
- **Asking the person before the second one.** They would say yes every time to something that they
  already asked for: the question teaches nothing.
- **The first with an empty body,** to save sending it twice. If the server does not ask who it is,
  it would do the request with no body: an empty order. It is only done in the step of NTLM that the
  server has already said it will refuse.
- **`Expect: 100-continue`,** so that the body waits for the server's yes. Good for a large file,
  but many servers do not answer it. It can be added inside this rule.

## Consequences
- With the yes, `AGENTS.md` says the exception and names this ADR, in the pull request of API-77.
- A large body goes twice. The window says how much was sent.
- `follow_redirects`, a run and the MCP server have nothing of their own to do: for them it is one
  send.

## Tested
- **Nothing:** it is a rule, and there is no code yet. API-77 has to count what arrives at a server
  for each case above, as ADR-003 did, and also the ones that must not repeat.

## Revisit if
- Another type needs a second request. It is not covered by this: it takes its own ADR.
