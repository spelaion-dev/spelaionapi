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
