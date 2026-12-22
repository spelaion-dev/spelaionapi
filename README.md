# SpelaionAPI

An open-source desktop HTTP client of the Spelaion family, for teams.

- **Requests and environments are plain files** a team shares through git, in `.spelaion/`.
- **Internal APIs are reached** through the network profiles shared with
  [SpelaionDB](https://github.com/spelaion-dev/spelaiondb) and
  [SpelaionSSH](https://github.com/spelaion-dev/spelaionssh).
- **Production is guarded:** a marked environment asks before anything that changes data.
- **AI agents** get access through an MCP server, and nothing by default.

## Status
Just started: there is nothing to use yet. The desktop app opens, with its settings and a tab to
write in, but does not send anything. The first release, v0.1, will send a request.

## Out of scope
Accounts and a cloud, JavaScript scripts, mocks, monitors, API design, load tests, a built-in AI
assistant, plugins, mobile and web.

## Contributing
See [`CONTRIBUTING.md`](CONTRIBUTING.md). Security problems: [`SECURITY.md`](SECURITY.md).

## License
[Apache License 2.0](LICENSE).
