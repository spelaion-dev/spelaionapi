# AI agents

An AI agent, such as Claude Code or Cursor, can see your saved requests and send the ones that you let it
use. **It can use nothing until you say what.**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/agents-dark.png">
  <img alt="The settings that add SpelaionAPI to the program of an agent" src="images/agents-light.png">
</picture>

1. In **Settings → MCP agents**, choose the **Program that runs your agent**. The app shows what it adds to
   its file, and writes it only when you press the button.
2. Say which collection it can use, and in which environment, in the file `agents.toml` that the same page names:

   ```toml
   schema_version = 1

   [[access]]
   collection = "shop"
   environment = "local"
   ```

3. That environment needs a list in **Its secrets go only to some servers**: an agent sends nothing out of it.

## What it cannot do
- **Change anything:** it sends only `GET`, `HEAD` and `OPTIONS`.
- **Ask you:** what the app would ask about is refused.
- **Go around your trust:** a team's folder that changed is refused until you review it.

`Ctrl+Shift+Y` is **Show what agents asked for**: every call, also the ones that were refused, and why.

The rest, with each limit, is in [the MCP server](../mcp.md). What could go wrong, and the
test that proves what stops it, is in [its security](../mcp-security.md).
