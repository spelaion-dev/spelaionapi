# ADR-010: The order of the tree, and running a folder in it

- **Status:** Accepted (2026-12-30, by @frglez)
- **Date:** 2026-12-29
- **Work items:** API-129 (the order) and API-108 (the run)
- **Changes:** ADR-002, with a field more in a request and in a folder, and decides its "An order
  for the tree chosen by the team". The rest of ADR-002 holds

## Context
The tree is alphabetical, so "Log in, create, pay" reads as "Create, log in, pay". A team wants its
own order, for reading and for running a folder from top to bottom. The order has to be the same for
everybody after a pull, and two people who add a request each, on their own branches, must not get a
conflict.

## Decision

### The order
- **`order`, a whole number,** in a request and in a `_folder.toml`. The lowest goes first. Folders
  and requests are in one sequence.
- **What has none goes after,** as today: the folders and then the requests, by name. Two with the
  same number are ordered by name too. So a folder where nobody chose an order is still
  alphabetical.
- The app writes them 100 apart, and puts what is moved between two in the middle: moving one
  changes one file. Only when there is no room left does it number that folder again.
- A new request gets the last number and 100 more when its folder has an order, and none when it
  does not. "Back to alphabetical" takes the field out of the files of that folder.
- **It is not part of what is trusted,** as `name` is not: it changes nothing of what is sent. What
  a run does with it is below.

### A run
Running a folder sends what is in it, and below, in that order, one after another.

- **One screen before it starts** lists each request with its method and its server, in order, and
  there the person leaves some out, moves others and chooses the environment, a wait, how many times
  and whether it stops at the first failure. What is not trusted is reviewed there, the secrets are
  asked for there, and the question of a guarded environment is answered there, with what may change
  data marked.
- **If the order is not the one of the last run on that computer, the screen says so,** and which
  ones moved.
- **That yes is for that list,** also in an environment that asks before every send: those requests,
  as they were read, with those methods, to those servers and so many times. If one would go to
  another server than the one that was shown, because of a value that another one captured, the run
  stops before it is sent. So does one that a redirect would take to where the environment asks.
- **Nothing is sent again on its own,** also not what failed. Three times is because the person said
  three.
- **What fails:** one with no answer, one with a test (ADR-009) that does not pass, and one with no
  test of its `status` that is answered 400 or more. The rest passed. What did not go is "not sent",
  which is neither.
- Cancelling stops the one that is going, sends no more and says how far it got.
- A WebSocket, and a gRPC call with a stream of messages, are listed as not run (ADR-006).
- **What was chosen is not saved in the team's folder.** The app remembers it in the person's, and a
  terminal says it in its command (ADR-011).

### A complete example
```toml
# .spelaion/apis/shop/orders/_folder.toml
schema_version = 1
name = "Orders"
order = 200
```
```toml
# .spelaion/apis/shop/orders/log-in.toml
schema_version = 1
name = "Log in"
order = 100
method = "POST"
url = "/login"
```
```toml
# .spelaion/apis/shop/orders/create.toml
schema_version = 1
name = "Create an order"
order = 200
method = "POST"
url = "/orders"
```
```toml
# .spelaion/apis/shop/orders/cancel.toml
schema_version = 1
name = "Cancel an order"
order = 300
method = "DELETE"
url = "/orders/{id}"

[path]
id = "{{order_id}}"
```

## An earlier version
`order` is a field it does not know: that request does not load, and in a `_folder.toml` nothing
below is sent. It is the most expensive of all to add later, because the first drag writes it in
every file of a folder: it has to be read by the first version that is released.

## In a review
Moving a request is one line of its own file. The app's review does not show it: who pulls it is not
asked again for a request that sends the same.

## What someone would try
- **To change what a run does by moving a request:** "delete" before "choose the test customer"
  would delete another one. Each request is still trusted, so this is why the screen shows the
  order, and says when it is not the last one.
- **To add a request to a folder that somebody runs:** a new one was never trusted, and is reviewed
  before the run starts.
- **To have a server answer with a value that takes the next request elsewhere,** with its token:
  the run stops there, and the environment's `hosts` are looked at for each one.

## Alternatives
- **A list in the `_folder.toml`,** `order = ["log-in", "create"]`. It reads better, but two
  branches that add a request each touch the same line. Tried with git: a conflict. With a number in
  each file: none.
- **A number in the file's name,** `01-log-in.toml`. Moving one would rename it, and a request's
  file is its id (ADR-002): its history and its trust would start again.
- **The order only on each computer.** Then a run is not the same for everybody.
- **A file for each run,** with its requests and its options. It may come, when somebody needs two
  different runs of the same folder. Nothing here is in its way.
- **A yes before each request of a guarded environment.** Fifty questions are answered without being
  read.

## Tested
- Git 2.50, two branches that add a request each, with the same number and with a list: the first
  merges, the second does not.
- The examples against today's JSON Schemas: refused in `order`, and in nothing else.
- **Not tested:** 1,000 requests in the window, which API-108 asks for.

## Not decided
- Conditions in a run: "skip this one if", "stop if".

## Revisit if
- Two people who add a request each time get the same number, and by name is not where they wanted
  it.
