# `[capture]`: what a request takes of its answer

A request can take values of its answer for the ones that are sent after it: the token of a login,
the id of what was just created. It is said with a few fields, and never with a script.
[ADR-002](adr/0002-requests-and-environments.md) keeps the table `[capture]` for this; here is what
it has. Its JSON Schema is in [`schema/request.schema.json`](../schema/request.schema.json).

**Today it is only read and checked**, with the rest of the file: no request takes anything yet.

```toml
# .spelaion/apis/shop/login.toml
schema_version = 1
name = "Log in"
method = "POST"
url = "/login"

[body]
type = "json"
text = '{"user": "{{api_user}}", "password": "{{api_password}}"}'

[capture]
api_token = { on = "json", at = "$.token", secret = true }
session = { on = "cookie", at = "sid", secret = true }
order_id = { on = "json", at = "$.last_order.id" }
order_ref = { on = "header", at = "Location", matches = "/orders/([0-9]+)$" }
total = { on = "xml", at = "/order/total" }
ticket = { on = "body", matches = "ticket: (.+)" }
status = { on = "status" }
```

Each key is **the variable** that gets the value, one line each: letters, digits, `_`, `-` and `.`,
as any other. The requests after it write it as they write any variable: `{{api_token}}`.

## Fields

| `on` | Takes | `at` |
|---|---|---|
| `json` | A value of a JSON body | A JSONPath, as RFC 9535 has it |
| `xml` | A value of an XML body | An XPath 1.0 |
| `header` | The value of a header | Its name, in any case |
| `cookie` | The value of a cookie that the answer sets | Its name |
| `body` | The body, as text | – |
| `status` | The status, a number of three digits | – |

| Field | |
|---|---|
| `matches` | A regular expression, looked for in that value. It leaves what its first group finds or, with no group, all that it finds |
| `secret` | `true`: the value is a secret, and is treated as those of an environment. By default, `false` |
| `description` | For people |

`on`, `at` and `matches` mean what they do in the tests of an answer that
[ADR-009](adr/0009-tests-of-an-answer.md) proposes, so that people learn one way to say where a
value is.

- **None of them has variables.** A `{{name}}` in `at` or in `matches` is an error of the file.
- **Only a request has `[capture]`.** In a `_folder.toml` it would be of every request below, and it
  is an unknown field.
- **What is wrong is said when the file is read,** with its line, before anything is sent: a path
  that is not well written, a header that no name can have, an expression that is not one.

## What is taken
- **From the last answer,** once its body has arrived, whatever its status is. Of the ones that were
  followed to it, nothing.
- **A text goes without its quotes,** and anything else as the server wrote it: a number keeps every
  digit, and a list or an object is its JSON.
- **Of several, the first,** and the app says how many there were. Of a cookie that is set twice,
  the last, which is the one that a client is left with.
- **`null` is not a value,** and an empty text is one.
- **A value has 64 KiB at the most,** and a longer one is not taken: it is never cut. `matches` is
  looked for in a body of up to 1 MiB.
- **What is not there is said,** and why. The variable has no value then, not even the one that it
  took before: the next request would go with the id of something else.

## An earlier version
`[capture]` is a field that it does not know: that request does not load, with its line, and the
rest do.
