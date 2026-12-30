# ADR-012: Answers saved as examples of a request

- **Status:** Accepted (2026-12-30, by @petilolz)
- **Date:** 2026-12-29
- **Work item:** API-103
- **Builds on:** ADR-002, in where files are and what is read

## Context
A team wants to see how an API answers without sending anything: "found", "not found", "with no
permission". An answer that was kept is also what a new one is compared with. It is a file of the
repository, so it has to be readable in a review, and an answer is where tokens, cookies and the
data of real customers come.

## Decision

### Where
**`_examples/<request>/<example>.toml`, in the folder of the request:** those of
`shop/orders/search.toml` are in `shop/orders/_examples/search/`. When the app moves, renames,
copies or deletes a request, its examples go with it.

### What one says
| Field | |
|---|---|
| `schema_version`, `name`, `description` | As in a request |
| `status` | A number |
| `headers` | Rows, as in a request |
| `[body]` | `json`, `xml` or `text`, with `text` or `file`; or `file`, any bytes. As in a request, but with no variables: `{{` is what the server said |

```toml
# .spelaion/apis/shop/orders/_examples/search/two-orders.toml
schema_version = 1
name = "Two orders"
status = 200
headers = [
  { name = "Content-Type", value = "application/json" },
]

[body]
type = "json"
text = '''
{
  "orders": [
    { "id": 1001, "status": "open" },
    { "id": 1002, "status": "paid" }
  ],
  "next_token": "•••"
}
'''
```

- **A JSON or an XML is laid out when it is saved,** so that a value that changes is one line of a
  diff. Only its spaces change: neither the order of its keys nor its numbers.
- **At most 256 KiB each,** with the file of its body: what a person can read. The app says so
  before it saves one, and `spelaionapi check` refuses a larger one.

### Before it is saved
The app shows what is going to be written, and the person says yes to that.

- **Of the headers, only `Content-Type` goes in,** unless the person ticks another. `Set-Cookie`,
  and any that may be secret, cannot be ticked.
- **What may be secret in the body is replaced by `•••`,** with the rules of the history, and so is
  every secret of that send. The person can hide more. They can also show one again that is no
  secret, one by one.
- **From a guarded environment, it warns first:** the answer may have the data of real people, and
  git does not forget.

### Comparing
The last answer is compared with an example, or with another of the history. In two JSON, the order
of the keys is not a difference, and the order of a list is. What an example has as `•••` is equal
to anything.

## An earlier version
**It does not see them, and nothing breaks:** a name that starts with `_` is not read (ADR-002). If
it moves a request, it leaves its examples behind, and the `spelaionapi check` that comes with this
says that they have no request.

## In a review
An example is a small file with its status and its body, and git shows it as any text. **It is not
part of what is trusted:** nothing of it is sent.

## What someone would try
- **To have somebody save a token and push it:** it is taken out before it is written, cookies never
  go in, and `check` looks at these files as at the rest for what has the shape of a secret. A
  secret with no known shape, in a field with a common name, is not found: this is why the person
  sees the file first.
- **To pass an example for an answer,** with a text that asks for a password: it is shown under its
  name and marked as an example, and a link in it says where it goes before it opens.
- **To run something with a body that is a page:** it is shown as any answer is, and nothing of it
  runs.
- **To fill the repository:** each one has a limit.

## Alternatives
- **Inside the request's file,** as `[[examples]]`. A request with five answers would be a file of a
  thousand lines, and an earlier version would refuse it.
- **`search.examples/`, beside the request.** Any other folder is read as a folder of requests,
  today and in ADR-002, and each example would be shown as a broken one.
- **The answer as it came, byte by byte.** A JSON in one line is a review of one line.
- **With the request that it was an answer to.** It would be a second copy of the request, that
  nobody keeps up to date. If a mock server is made (API-146, not decided), it may need part of it,
  and then this gets a field more.
- **In the history alone.** It is of one computer, and gets deleted.

## Tested
- That a name with `_` is passed over was read in the code (`collections/tree.rs`), and so was that
  `check` looks for secrets in every file of the folder (`check/mod.rs`).
- The `[body]` and `headers` of the example, put in a request, are accepted by today's JSON Schema.
- **Not tested:** an earlier version opened with this folder.

## Not decided
- Examples of a WebSocket or of a stream of events.

## Revisit if
- Teams take the `•••` away one by one, because too much is hidden.
