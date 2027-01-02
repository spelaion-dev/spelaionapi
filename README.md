# SpelaionAPI

An open-source desktop HTTP client of the Spelaion family, for teams.

- **Requests and environments are plain files** a team shares through git, in `.spelaion/`.
- **Internal APIs are reached** through the network profiles shared with
  [SpelaionDB](https://github.com/spelaion-dev/spelaiondb) and
  [SpelaionSSH](https://github.com/spelaion-dev/spelaionssh).
- **Production is guarded:** a marked environment asks before anything that changes data.
- **AI agents** get access through an MCP server, and nothing by default.

## Status
Just started: there is nothing to install yet. The desktop app sends a request written in a tab,
with its parameters, its headers and a body: JSON, XML, text, a GraphQL query, a form, a form with files or a file. It
shows what it gets: the body, the headers and how long each part took. A response that comes as a
stream is shown while it comes, with a language model's text joined. It makes a request of a cURL
command, and copies one as a command or as code in fourteen languages. It imports collections and environments of Postman (v2.1), Insomnia (v4 and v5), Bruno (`.bru` and YAML), Yaak and
Hoppscotch, and makes a collection of an OpenAPI (3.0, 3.1 or 3.2), with an environment for each server. It
lists what does not arrive, scripts included. It saves requests as text files, in collections and folders of
your own, and what is not saved comes back when it starts again. It sends them in an environment of
your own: what each variable is worth there, with its secrets in the system's keychain or asked for,
where those may go, which certificates it trusts or shows, and a question before anything that may
change data in production. An environment is copied without its secrets unless you ask for them, and
several are seen side by side to find the variable that one lacks. Variables and headers are completed while they are written, and a body can be laid out and says where its JSON is wrong. An environment can go through a network profile of yours, its proxy and its
SSH servers, made in the app or in SpelaionDB or SpelaionSSH. Any other request goes by the proxy of the system, by one of your own or by none, and each
response says which way it went. A request says who sends it, or its folder does: a user and a password, a
token, an API key or the signature that AWS asks for. How long it may take is said in the same way. Its documentation, and that of its folders, is written beside it in Markdown, with tables and pictures. Redirects are followed, unless they are turned off, and take no credential to
another server; each environment has its own cookies, until the app closes or, if you choose it, kept
encrypted on your computer. What was sent stays in a history on that computer, without its secrets, and opens
again in a tab. `spelaionapi check` looks at the `.spelaion/` that a team shares, in its CI: it
refuses secrets, servers that are not verified and agent access. The app opens a repository's
`.spelaion/` beside what is yours, and sends nothing of it until you have seen what it says and
trusted it, nor after it changes. `spelaionapi mcp` is an MCP server: an AI agent sees and sends the
saved requests that you let it use, only the ones that read, and every call is recorded
([how](docs/mcp.md)). `spelaionapi list` and `spelaionapi send` list and send what is saved from a
terminal, and send nothing that the app would ask about ([how](docs/cli.md)).

All that a request would send can be seen before it is sent, without reading its secrets.

The first release will be v0.1. **How to use each part is in the [user guide](docs/guide/README.md).**

## Out of scope
Accounts and a cloud, JavaScript scripts, mocks, monitors, API design, load tests, a built-in AI
assistant, plugins, flows drawn with boxes, capturing traffic, screens made by a collection, a
public catalogue of APIs, an extension for editors, mobile and web. Why, and what there is instead:
[ADR-005](docs/adr/0005-out-of-scope.md).

## Contributing
See [`CONTRIBUTING.md`](CONTRIBUTING.md). Security problems: [`SECURITY.md`](SECURITY.md).

## License
[Apache License 2.0](LICENSE).
