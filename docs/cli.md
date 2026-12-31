# The command line

`spelaionapi` is in every installer, beside the app, and by itself in each release
([where](releasing.md)). It has no logic of its own: it asks the core for what the app asks it for,
with the same trust and the same guards.

| | |
|---|---|
| `spelaionapi list` | Your saved requests and your environments |
| `spelaionapi send <request>` | Sends one of them, once, and writes the body of what is answered |
| `spelaionapi check` | Looks at the `.spelaion/` of a repository, as its CI would |
| `spelaionapi mcp` | The server for AI agents ([how](mcp.md)) |

## Listing
```text
$ spelaionapi list
request      GET   shop/orders/list   List of orders
request      POST  shop/orders/new    New order
environment        staging            Staging
```

Each line has four fields with a tab between them: what it is, its method, its id and its name. The id
is what `send` takes. A file that does not load is said in the error output, and the rest is listed.

It ends with 0, with 1 when a file does not load, and with 2 when it could not look.

## Sending
```sh
spelaionapi send shop/orders/list --environment staging > orders.json
```

- **The body goes to the output,** as it came, and everything else to the error output: the status, how
  long it took, or what went wrong. In a terminal it is shown as text, without what would move or colour
  the terminal.
- **Without `--environment` it is sent in none,** whichever the app has chosen.
- **It goes as the app would send it:** by the network profile of its environment or by your proxy, with
  its secrets from the keychain. It is in the history, without its secrets. It has no cookies: the app's
  are only the app's.
- **The body is what the server sent.** If it repeats a secret, or gives one, it is there: think of it
  before you keep it in a file or run it where the output is recorded.
- **Ctrl+C stops it.** Of a stream, what had come is written.

It ends with:

| | |
|---|---|
| 0 | The server answered, whatever it said: a 404 too |
| 1 | It was tried, and there is no answer or not all of it |
| 2 | It was not tried: something is missing, or would have to be asked |

## It never asks
What the app would ask about is not sent, and it says what is missing
([ADR-011](adr/0011-trust-with-nobody-in-front.md)). Send it in the app when:

- **its environment asks first,** before a change or before every request. There is no option that says
  yes;
- **a secret is asked for,** or is not in the keychain yet;
- **an SSH server on its way is not known,** or asks for a password.

## A team's requests
```sh
spelaionapi send shop/orders/list --repository ../shop --environment staging
```

The repository has to be open in the app, and what is used of it reviewed there. If it changes, nothing
of it is sent until you review it again. `--environment` is one of the repository's; for one of yours,
`--own-environment`.

## If an AI agent can run programs
What runs as you can do what you can: an agent that you let run commands can run this one too, and what
it sends that way does not go by [what agents may use](mcp.md), nor to their audit. It is in the history.
It cannot send what has to be asked about, since nobody can say yes here. If you do not want that, do
not let your agent's program run `spelaionapi send`.
