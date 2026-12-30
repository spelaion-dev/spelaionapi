# ADR-009: Tests of an answer, without scripts

- **Status:** Accepted (2026-12-30, by @petilolz)
- **Date:** 2026-12-29
- **Work item:** API-107
- **Changes:** ADR-002, with one field more in a request and in a folder. The rest of ADR-002 holds

## Context
A team wants to know that an API still answers as it should: the status, a header, a value of the
body, how long it took. That could be a program written beside the request, but a program of a
repository is somebody else's code, and the README leaves scripts out. Most of those tests say one
thing about one value, which can be written as data.

## Decision

### One row for each test
`tests` is a list of rows, as `headers` is: one per line, so that a test that changes is one line of
a diff. A row says **what it looks at** and **one thing that has to be true** of it.

| `on` | Looks at | `at` |
|---|---|---|
| `status` | The status, a number | – |
| `time_ms` | The whole send, in milliseconds | – |
| `header`, `cookie` | Its value, a text | Its name |
| `json` | A value of a JSON body | A path: JSONPath, as RFC 9535 has it |
| `xml` | A value of an XML body | An XPath |
| `body` | The body, as text | – |

| What has to be true | |
|---|---|
| `equals`, `not_equals`, `one_of` | The same value; `one_of` takes a list |
| `contains`, `not_contains` | A part of a text, or an element of a list |
| `matches` | A regular expression finds something |
| `less_than`, `greater_than` | Of numbers |
| `count` | How many elements a list has, or how many values the path finds |
| `exists` | `true` or `false` |
| `is` | `null`, `boolean`, `number`, `text`, `list` or `object` |
| `schema` | It follows the JSON Schema of that file of the collection |

- `name`, `enabled` and `description` are optional, as in any row.
- **A number is a number and a text is a text:** `42` is not `"42"`. A value with a variable is
  always text, so there the two are written the same way and compared.
- A path that finds nothing fails, but for `exists = false` and `count = 0`. One that finds several
  is a list of them for `count`, `contains` and `not_contains`, and fails with anything else.
- Variables go in what is compared, in `at` and in no other field.

### From folders
`tests` of a `_folder.toml` are of every request below, from the outside in. A nearer row with the
same `name` replaces the one above, also when it is turned off, as headers do. One with no `name`
cannot be replaced.

### What they do
- They look at the last answer, once the send has ended. They send nothing, change nothing and never
  repeat a request.
- The window says which passed, and what was found where one did not. **What may be secret is hidden
  there** as in the rest of the app, also when it is why the test failed.
- With no answer, they are "not looked at", and not failed.

### A complete example
```toml
# .spelaion/apis/shop/_folder.toml
schema_version = 1
name = "Shop"
base_url = "{{base_url}}"
tests = [
  { name = "Fast", on = "time_ms", less_than = 800 },
  { name = "JSON", on = "header", at = "Content-Type", contains = "application/json" },
]
```
```toml
# .spelaion/apis/shop/orders/search.toml
schema_version = 1
name = "Search orders"
method = "GET"
url = "/orders"
query = [
  { name = "customer", value = "{{customer}}" },
]
tests = [
  { on = "status", equals = 200 },
  { on = "json", at = "$.orders", count = 2 },
  { on = "json", at = "$.orders[0].customer", equals = "{{customer}}" },
  { on = "json", at = "$.orders[*].status", contains = "paid" },
  { on = "body", schema = "orders.schema.json" },
  # This one reads a year of orders.
  { name = "Fast", on = "time_ms", less_than = 5000 },
]
```

**`[capture]` stays reserved for API-24.** It would be good that it says where a value is with these
same `on` and `at`, so that people learn one way, but this ADR does not write it.

## An earlier version
`tests` is a field it does not know: the request does not load, with its line, and the rest does. In
a `_folder.toml`, nothing below is sent. A team updates before it writes the first one.

## In a review
One line per test. They are part of what is trusted, as the rest of the file, and so is the content
of a `schema`: they do not change what one request sends, but in a run they decide whether the next
one goes.

## What someone would try
- **To run something:** nothing here can. A list of names and values is all there is.
- **To hang the app** with a regular expression: the ones that are taken never go back on what they
  read (no look-around and no back references), so their time grows only with the body, which has a
  limit.
- **To have a schema bring another file,** or an address, with `$ref`: only what is inside the same
  file is followed.
- **To read a secret in a result:** what is found is hidden by the same rules as the history.
- **To take out a test so that a run goes on:** it is a line less in the diff, and a change to
  review.

## Alternatives
- **JavaScript.** It can say anything, and send a token anywhere. Whether it comes one day is
  API-145's, and these tests will still be what most need.
- **A language of our own: `status == 200 && body.total > 5`.** Shorter, but it is one more to
  learn, to write errors for and to never break. A table in the window writes rows, and not
  sentences.
- **`[[tests]]`, a table for each one.** Four lines each: a request with ten does not fit on a
  screen.
- **A file of tests beside the request.** A change of both would be in two places, and one of them
  would be forgotten when it moves.

## Tested
- The example against today's JSON Schemas: refused in `tests`, and in nothing else.
- **Not tested:** which library reads JSONPath, XPath and JSON Schema, and with which licenses.

## Revisit if
- Measured over real collections (API-122), many tests cannot be written so.
