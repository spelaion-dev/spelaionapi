# Settings

`Ctrl+,` opens them. A change counts at once.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/settings-dark.png">
  <img alt="The appearance: the language, the theme, the size and where each part goes" src="images/settings-light.png">
</picture>

| | |
|---|---|
| **Appearance** | **Language**, **Theme**, **Interface size**, and where the **Side panel** and the **Response** go |
| **Editor** | The **Font** that code is written with, by its name, the size of its letters, its line numbers, whether long lines wrap, and **Save requests on their own** |
| **History** | [What is kept](history.md#what-is-kept) of what you send |
| **Proxy** | [How your requests go out](networks.md#your-proxy) |
| **MCP agents** | [Agents](agents.md) |
| **Shortcuts** | The keys of each command |
| **Updates** | Whether there is a newer version |

## Shortcuts
**Change** waits for the new keys, **Remove** leaves the command with none, and **Reset** puts back the ones
that it started with. Keys that another command has, or that the editor needs, are not taken, and the app says whose they are.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/shortcuts-dark.png">
  <img alt="The keys of each command, with the buttons that change them" src="images/shortcuts-light.png">
</picture>

`Ctrl+F6` and `Ctrl+Shift+F6` move the focus between the parts of the window, so everything can be reached
without a mouse.

## Updates
**Look for updates when the app starts** asks GitHub for the project's releases. An update is checked against
the project's key, and is installed only when you choose to.

## Where they are kept
In `api/settings.toml` of your personal folder, as text. Comments that you write in it are kept.
