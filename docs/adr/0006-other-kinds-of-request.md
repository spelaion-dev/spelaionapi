# ADR-006: GraphQL, WebSocket and gRPC in a request's file

- **Status:** Accepted (2026-12-30, by @petilolz)
- **Date:** 2026-12-29
- **Work items:** API-73 and API-85 (GraphQL), API-74 (WebSocket), API-76 (gRPC)
- **Changes:** ADR-002, in what a request and a folder can say; ADR-003, in that gRPC in clear is
  HTTP/2. The rest of both holds

## Context
A request's file (ADR-002) says one HTTP request. A GraphQL query is one with a special body. A
WebSocket and a gRPC call are not: the first stays open and sends several messages, and the second
needs to know the types of what it sends. The three have to be saved, reviewed and guarded as the
rest is, and an app that does not know them must never send one as if it were something else.

## Decision

### 1. What kind it is
- **GraphQL is a type of `[body]`,** `graphql`, of an ordinary HTTP request.
- **WebSocket and gRPC are a `type` of the request,** at the top of its file: `websocket` or `grpc`.
  With no `type` it is HTTP, and that is the only way to write it.
- All that ADR-002 says of `url`, `base_url`, `headers`, `[auth]`, `[options]`, variables and trust
  is the same in all of them, but for what is below.

### 2. A complete example
```toml
# .spelaion/apis/shop/_folder.toml
schema_version = 1
name = "Shop"
base_url = "{{base_url}}"

[auth]
type = "bearer"
token = "{{api_token}}"

[graphql]
schema = "schema.graphql"

[grpc]
protos = ["proto/shop/v1/orders.proto"]
imports = ["proto"]
```
```toml
# .spelaion/apis/shop/orders/find.toml
schema_version = 1
name = "Find an order"
method = "POST"
url = "/graphql"

[body]
type = "graphql"
query = '''
query FindOrder($id: ID!) {
  order(id: $id) { id total }
}
'''
query_variables = '''
{ "id": "{{order_id}}" }
'''
operation = "FindOrder"
```
```toml
# .spelaion/apis/shop/orders/live.toml
schema_version = 1
type = "websocket"
name = "Live orders"
url = "/orders/live"

[websocket]
protocols = ["orders.v2"]

[[messages]]
name = "Subscribe"
type = "json"
text = '''
{ "subscribe": "orders", "customer": "{{customer}}" }
'''

[[messages]]
name = "A photo"
type = "file"
file = "photo.png"
```
```toml
# .spelaion/apis/shop/orders/create-grpc.toml
schema_version = 1
type = "grpc"
name = "Create an order, by gRPC"
url = "/shop.v1.Orders/CreateOrder"
headers = [
  { name = "x-tenant", value = "7" },
]

[[messages]]
text = '''
{ "customer": 42 }
'''
```

### 3. GraphQL
- **`query`,** the document, or **`file`,** a `.graphql` of the collection. **`query_variables`** is
  a JSON object, as text. **`operation`** is needed when the document has more than one. In `query`
  and `query_variables`, `{{name}}` works as in a JSON body, and `variables = false` turns it off.
- By `POST` it is sent as the JSON that every server takes: `query`, `variables` and
  `operationName`. By `GET`, the three go in the query of the address.
- **`[graphql]`** in a request or a folder has `schema`: a file of the collection that the editor
  completes and checks with. It is never sent.
- **Asking the server for its schema** is a request that the person asks for, in the same
  environment, with the same review and the same question.
- **A subscription** by an event stream is this same request. By WebSocket, it is a request of
  `type = "websocket"` with a `graphql` body in place of `[[messages]]`: the app speaks the
  `graphql-transport-ws` protocol, and `[websocket]` can have `connection_init`, the JSON that some
  servers want first.

### 4. WebSocket
- It has no `method` and no other `[body]`. The `http` or `https` of a `base_url` is taken as `ws`
  or `wss`, and a whole `url` can start with either.
- **`[[messages]]`** are what the person can send, each with a `name` and what a body has: `json`,
  `xml` or `text`, sent as text, and `file`, sent as binary. **None is sent when it opens:** the
  person sends each one, as many times as they want.
- **`[websocket]`** has `protocols`: the subprotocols that it offers, in order.
- It is never opened again on its own, and an answer that points somewhere else is not followed.
- `timeout` counts until it is open, and not after.

### 5. gRPC
- **The service and the method are the path:** `url` is `/package.Service/Method` after the
  `base_url`, or a whole address. With `http://` it is HTTP/2 from the start, with no TLS.
- `headers` are its metadata. It has no `method`, `query`, `[path]` or `[body]`, so an API key
  cannot go in the query.
- **`[grpc]`**, in a request or a folder, the nearest one whole: `protos`, the files with the types,
  and `imports`, the folders where those look for others. They stay inside the collection, as a body
  file does. The app reads them itself: no `protoc` is run.
- With no `protos`, the types come from the server's reflection, which is asked only when the person
  says so.
- **`[[messages]]`** are JSON, in `text` or `file`. Whether the call takes one or several is what
  the method's type says.

### 6. In a guarded environment
| | It asks |
|---|---|
| A GraphQL mutation | Always, also by `GET` |
| A GraphQL query | By `POST`, as any `POST` does today. By `GET`, no |
| Opening a WebSocket | Always. The question says that what is sent on it can change data, and is not asked about again |
| Each message of a WebSocket | Only when the environment asks before every send |
| A gRPC call | Always: nothing sure says that a method only reads |

What a document does is read in what is about to be sent, with its variables replaced.

## An earlier version
It refuses each of these files, with its line, and shows the rest: `type`, `messages`,
`[websocket]`, `[grpc]` and `[graphql]` are fields it does not know, and `graphql` a body it does
not. **It never sends one as HTTP.** A `_folder.toml` with `[graphql]` or `[grpc]` stops all that is
below it, plain requests too, so a team updates before it writes one.

## In a review
They read as fields like any other: `url`, `body.query`, `messages.2.text`. One more message is a
block of its own in the diff. A `.proto` that changed reads as a body file that did, because it
decides the bytes that are sent. A `schema` file decides nothing, and is not reviewed.

## What someone would try
- **To pass a change for a read,** with a mutation in a request called "status": the document is
  read, and not its name.
- **To call `graphql` a `POST` to a server that is not,** so that it does not ask: a query by `POST`
  asks too. This is why it does.
- **To have a message sent when somebody opens a connection:** no field says so.
- **To name a `.proto` out of the collection,** or through a link: refused, as a body file is. The
  common types of Google come with the app, and are not looked for on the disk.
- **To fill the memory** with a huge schema or an endless stream: both have a limit, and the window
  says what it dropped.

## Alternatives
- **The scheme alone (`wss://`) says the kind.** With `url = "/orders/live"` an earlier version
  would send a `GET`.
- **GraphQL as a kind of request.** Its method, its headers and its redirects are HTTP's.
- **Calling its variables `variables`,** as GraphQL does. In `[body]` that name already turns `{{`
  off (ADR-002).
- **`service` and `method` apart, in gRPC.** Two fields more, and the rules of `base_url`, `hosts`
  and trust already look at the address.
- **Not asking for a query by `POST`.** More comfortable in production, but the file itself would
  say that it is a query, and the server is free to do something else.

## Tested
- The examples against today's JSON Schemas, which come from the Rust types: each file is refused in
  the new fields and in nothing else (WebSocket and gRPC, also for having no `method`).
- **Not tested:** any of the three protocols, HTTP/2 in clear with our client, and reading `.proto`
  files with no `protoc`.

## Revisit if
- People stop reading the question in production because every query asks.
- Messages have to be sent on their own when a connection opens.
