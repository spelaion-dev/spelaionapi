# Architecture decision records (ADR)

Each ADR records a decision, why it was made and what would make us revisit it. The format and
the rules are SpelaionDB's.

- **Accepted**: decided by an owner; it overrides any other note or conversation.
- **Proposed**: written, waiting for an owner's yes. Work that depends on it does not start.

To change a decision the old ADR is not edited: a new one is written that supersedes it, and
the old one is marked **Superseded by ADR-XXX**. An agent may write an ADR; only an owner
accepts it.

| ADR | Decision | Status |
|---|---|---|
| [001](0001-shared-code.md) | What the three products share: `spelaion-common`, two crates taken by tag | Accepted |
| [002](0002-requests-and-environments.md) | The schema of requests and environments: one TOML file each, in `.spelaion/apis/` and `.spelaion/environments/` | Accepted |
| [003](0003-http-client.md) | The HTTP client: `hyper` by connection, with `rustls`; nothing is ever sent twice | Accepted |
| [004](0004-client-certificate-variables.md) | `${…}` in an environment's client certificate and its key too, which changes where ADR-002 lets it be | Accepted |
| [005](0005-out-of-scope.md) | What SpelaionAPI leaves out, why, and what there is instead | Accepted |
| [006](0006-other-kinds-of-request.md) | GraphQL as a type of `[body]`; WebSocket and gRPC as a `type` of the request, with `[[messages]]` | Accepted |
| [007](0007-variables-in-more-places.md) | `[variables]` in a folder and in the person's own file, below the environment; an environment that `extends` another | Accepted |
| [008](0008-made-up-values.md) | `{{$guid}}` and the rest: values made up when a request is sent | Accepted |
| [009](0009-tests-of-an-answer.md) | `tests`: rows that say what has to be true of an answer, without scripts | Accepted |
| [010](0010-order-and-runs.md) | `order`, a number in each file, for the tree; what running a folder is | Accepted |
| [011](0011-trust-with-nobody-in-front.md) | `spelaionapi run` in a CI: each permission is an option of the command, and never a file | Accepted |
| [012](0012-saved-answers.md) | Answers saved as examples, in `_examples/` | Accepted |
| [013](0013-more-kinds-of-auth.md) | More types of `[auth]`: Digest, NTLM, AWS, JWT, OAuth 1.0, WSSE, EdgeGrid, Hawk and ASAP | Accepted |
| [014](0014-answering-a-challenge.md) | Digest and NTLM can send a request again after a 401: the one exception to "never a second send" | Accepted |
| [015](0015-documentation.md) | Documentation is the `description`, in Markdown | Accepted |
| [016](0016-secret-stores.md) | `store:`, a reference to a company's secret store that a team's file can have | Proposed |
| [017](0017-openapi-of-a-collection.md) | `[openapi]`: a collection remembers the OpenAPI it came from, and each request its operation | Accepted |
| [018](0018-kept-cookies.md) | Cookies kept after closing the app, encrypted, when the person chooses it: the one exception to "never written to files" | Accepted |
| [019](0019-more-options-of-a-send.md) | More `[options]`: how many redirects, one HTTP version, and not sending or not taking cookies. And a parameter that goes as it is written | Accepted |
