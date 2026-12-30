# ADR-017: A collection remembers its OpenAPI

- **Status:** Accepted (2026-12-30, by @petilolz)
- **Date:** 2026-12-29
- **Work item:** API-120
- **Changes:** ADR-002, with an `[openapi]` table in a collection and in a request. The rest of
  ADR-002 holds

## Context
A collection is made from an OpenAPI (API-32), and then the API changes. The app should say what is
new, what changed and what is gone, and the person accepts each change without losing what they
wrote: values, tests, documentation. For that, the collection has to remember which OpenAPI it came
from, and each request which operation it is.

## Decision
- **`[openapi]` in the `_folder.toml` of a collection** says where it is: `file`, or `url`.
  - **`file`** is relative to that `_folder.toml`, and can be anywhere in the repository, since an
    OpenAPI is usually beside the code. It cannot leave the repository, nor go through a link.
  - **`url`** is asked for when the person says so, as a request of that collection: with the same
    environment, review, `hosts` and question.
- **`[openapi]` in a request** has two fields that the app writes:
  - **`operation`**: its `operationId`, or its method and path when it has none.
  - **`seen`**: the first 16 characters of a SHA-256 of that operation, when somebody last accepted
    it.
- **Nothing is looked at on its own.** The person asks, or a CI does with `spelaionapi check`, which
  says that they differ when it is a `file`.

### What is compared
| | It is |
|---|---|
| An operation that no request has | New: the person can add it |
| One whose digest is not the `seen` | Changed: the app says in what the request differs from it now, and offers each thing apart |
| A request whose operation is not there | Gone: it is said, and deleted only if the person does |

- **What is offered is what the API says:** the method, the path, the parameters, the type of the
  body. A value, a test, an authentication or a text that the person wrote is never changed. A new
  parameter arrives with its example, or turned off when it is not required.
- With a yes, or with "leave it as it is", `seen` is the new one: what was already looked at is not
  said again.

### A complete example
```toml
# .spelaion/apis/shop/_folder.toml
schema_version = 1
name = "Shop"
base_url = "{{base_url}}"

[openapi]
file = "../../../docs/openapi.yaml"
```
```toml
# .spelaion/apis/shop/orders/create.toml
schema_version = 1
name = "Create an order"
method = "POST"
url = "/orders"

[openapi]
operation = "createOrder"
seen = "9f2c4be0a71d3358"

[body]
type = "json"
text = '''
{ "customer": 42 }
'''
```

## An earlier version
`[openapi]` is a field it does not know. In the `_folder.toml` of a collection, nothing of it is
sent until the app is updated. It is only written when somebody links a collection.

## In a review
Accepting a change is seen as what it is: the lines of the request that changed, and its `seen`. All
is part of what is trusted, as any field.

## What someone would try
- **To change requests through the OpenAPI,** with another server in it: its `servers` are not
  looked at when a collection is brought up to date, and each change has its yes and leaves a line
  in the diff.
- **To read a file of the person's** with `file`: only of the repository, and what it has is shown
  to whoever is reading it on their own computer.
- **To have a token sent to their server** with `url`: it is a request as any other, and goes where
  `hosts` lets it.
- **To hang the app,** with a document that repeats itself or refers to others: it has a limit of
  size and depth, and a `$ref` to another file or address is not followed without asking (API-32).

## Alternatives
- **Keeping nothing, and comparing with the requests.** An optional parameter that the team took out
  on purpose would be offered every time.
- **Keeping a copy of the last OpenAPI** beside the collection. It could say exactly what changed in
  the API, but it is a second document of thousands of lines in every review. When it is a `file`,
  git already has the one before.
- **Making the collection again from zero.** What people wrote is lost.
- **Looking every day on its own.** A request is sent only because someone asked for it.

## Tested
- The examples against today's JSON Schemas: refused in `openapi`, and in nothing else.
- **Not tested:** that a digest of an operation does not change when only the order of the document
  does. The item has to sort it first.

## Revisit if
- People need to know what changed in the API, and not only how the request differs from it.
