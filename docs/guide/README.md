# User guide

One page for each area of the app. **What is in bold is what the app says**, and the keys are the ones
that it starts with: you can change them in [the settings](settings.md#shortcuts). On macOS, `Ctrl` is `Cmd`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/window-dark.png">
  <img alt="The window: the saved requests on the left, a request with its parameters, and its response below" src="images/window-light.png">
</picture>

| Page | |
|---|---|
| [Requests](requests.md) | Write one, send it, save it, and see what it would send |
| [Responses](responses.md) | Read one, search it, take a part of it, or see it as a table |
| [Environments](environments.md) | Variables, secrets, what is asked in production, certificates and cookies |
| [Networks](networks.md) | Your proxy, and the servers on the way to an internal API |
| [Teams](teams.md) | Requests in a repository, and what to look at before you trust them |
| [Import and copy](import.md) | From Postman and others, from cURL, and to code |
| [History](history.md) | What you sent, and what is kept of it |
| [AI agents](agents.md) | Let one use some of your requests |
| [Settings](settings.md) | The look, the editor, the shortcuts and the updates |

## Your first request
1. **New request**, or `Ctrl+T`.
2. Write its address in **Address**, and choose the method on its left.
3. **Send**, or `Ctrl+Enter`. Its response comes below.
4. **Save**, or `Ctrl+S`, asks for a name and a collection.

A request is sent when you ask for it, and once. If the connection is cut, the app does not try again: it
says how far it got, and you decide.

## Finding things
`Ctrl+Shift+P` opens **Commands**, where everything that the app does has a name. A command that cannot be
used now says why.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/palette-dark.png">
  <img alt="The list of commands, with the ones that have the word environment" src="images/palette-light.png">
</picture>

| Keys | |
|---|---|
| `Ctrl+Shift+P` | **Show every command** |
| `Ctrl+Shift+D` | **Go to a request, a folder or an environment** |
| `Ctrl+Shift+F` | **Search inside the requests** |
| `Ctrl+Shift+E` | **Filter the saved requests** |
| `Ctrl+Shift+T` | **Open again the last closed tab** |

What you had open is there when the app starts again, saved or not. What may be secret is not kept: the
app says which parts you have to write again.
