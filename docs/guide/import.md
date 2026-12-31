# Import and copy

## From another program
**Import from Postman, Insomnia, Bruno, Yaak, Hoppscotch or OpenAPI** reads collections and environments.

| From | Choose |
|---|---|
| Postman | The collection (v2.1) and its environments, all together |
| Insomnia | The exported file (v4 or v5) |
| Bruno | The `bruno.json` or the `opencollection.yml` of its folder, which is read whole |
| Yaak | The exported file |
| Hoppscotch | The collections and each environment, all together |
| OpenAPI | Its JSON or its YAML (3.0, 3.1 or 3.2) |

First you see what would arrive. Nothing is written until **Import**, and nothing of yours changes.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/import-dark.png">
  <img alt="What an import from Postman brings, and a script that does not arrive" src="images/import-light.png">
</picture>

- **What does not arrive as it was** is a list, with where each thing is. Scripts never arrive, and are never run.
- **Secrets go to no file.** Choose **To the keychain** or **Ask each time**.
- Of an OpenAPI you choose the folders, **By tag** or **By path**, and the name of each request. There is an
  environment for each of its servers.

## From cURL
Paste a `curl` command in the address of a request, or use **Paste a cURL command**. It is read as text: it
is not run, and nothing is sent. Commands for Bash, PowerShell and cmd are read. What could not be read is told.

## As cURL or as code
**Copy as a cURL command** and **Copy as code** write the request that is in front. The code is for Python,
JavaScript, Go, Java, C#, PHP, Ruby, Kotlin, PowerShell, Swift, C, Rust, Dart and R, and there is also wget,
HTTPie, the HTTP itself and a text for an agent.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/code-dark.png">
  <img alt="A request as code in Python, with what may be secret hidden" src="images/code-light.png">
</picture>

What may be secret is hidden, unless you turn on **Include what may be secret**. It is found by its name and
by how it looks, so read what you copied before you share it.

## For a load test
**Copy as a k6 script…**, in the menu of a request, a folder or a collection, writes a script for
[k6](https://k6.io). The app itself does not do load tests. Read who the script sends to, and how many times,
before you run it.
