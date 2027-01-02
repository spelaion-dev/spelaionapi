# Requests

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/request-dark.png">
  <img alt="A request that sends JSON, with a variable in its body, and its response" src="images/request-light.png">
</picture>

## Its parts
| | |
|---|---|
| **Parameters** | The query of the address, and the value of each `{name}` in its path. They are the same in the address and here: change either |
| **Headers** | Yours, and under **Also sent** the ones that go anyway |
| **Authentication** | Who sends it. By default, **As its folder says** |
| **Body** | **JSON**, **XML**, **Text**, **GraphQL**, **Form**, **Form with files**, **File** or **None** |
| **Options** | Redirects, and how long it may take |
| **Variables** | What each `{{name}}` is worth in the environment that is chosen |
| **Preview** | All that would be sent |
| **Documentation** | What it is for, in your words |

In a list of rows, untick one to leave it out without losing it. **Text** shows the rows as text, to paste
or change many at once.

A body can be **Written here** or be **In a file**, which is read when the request is sent. **Format the
body** (`Shift+Alt+F`) lays it out. Where a JSON is wrong, the app says the line and why.

## Before you send it
**Preview** shows the address, the headers with where each one comes from, and the body. It sends nothing
and reads no secret: where one goes, it has its name.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/preview-dark.png">
  <img alt="What a request would send: its address and each header with where it comes from" src="images/preview-light.png">
</picture>

## Its documentation
**Documentation** is a text about the request, for who uses it after you. **Write** it in Markdown, with
titles, lists, tables and code, and **Read** shows it as a page. It is saved in the file of the request, as
its `description`, and is not sent. What an import brings as a description is here too.

A folder and a collection have theirs: **Documentation**, in their menu in the tree.

- A link shows its whole address, and opens it in your browser.
- A picture of the collection is shown: a PNG, JPEG, GIF or WebP, named from the folder, as
  `../pictures/order-states.png`.
- A picture of a server is not asked for, so nobody knows that you read it. **Show this time** asks for
  it once.
- HTML is shown as text.

## Saving
**Save the request** (`Ctrl+S`) writes a text file, in a collection and, if you want, in folders inside it.
`Ctrl+Alt+S` is **Save all**. With **Save requests on their own**, in **Settings → Editor**, a request that has a file is
saved a second after you stop writing.

- **A secret does not go in a request.** In **Authentication** write a variable, such as `{{token}}`, and
  give it its value in [an environment](environments.md).
- **If its file changed outside the app,** you are told before anything is written over it.
- Yours are in `apis/` of your personal folder: `%APPDATA%\spelaion` on Windows,
  `~/Library/Application Support/spelaion` on macOS and `~/.config/spelaion` on Linux.

## Collections and folders
The menu of each row in **Requests** has **New request here**, **New folder**, **Rename**, **Duplicate**,
**Move to…** and **Delete**. Select several to move or delete them together.

**What a folder says is for everything in it.** It is in a file of the folder, `_folder.toml`, which the app
reads and does not edit yet:

```toml
schema_version = 1
name = "Shop"
base_url = "{{base_url}}"
headers = [{ name = "Accept", value = "application/json" }]

[auth]
type = "bearer"
token = "{{api_token}}"
```

With it, a request of the folder has only `/orders` as its address. The authentication of a folder goes
only to the server of that folder. All its fields are in
[ADR-002](../adr/0002-requests-and-environments.md#what-a-folder-gives).

## Redirects and times
In **Options**, redirects are **Followed** or **Not followed**. To another server goes no credential, no
header of yours and no body. **Time to connect, in seconds** and **Total time, in seconds** say when to
give up. A folder can say all of it for its requests.
