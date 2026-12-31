# Networks

## Your proxy
**Settings → Proxy** says how your requests go out:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/proxy-dark.png">
  <img alt="The settings of the proxy" src="images/proxy-light.png">
</picture>

| | |
|---|---|
| **The system's** | The one that your browsers use, with its exceptions. It is what the app starts with |
| **My own** | One that you write, and the hosts that go without it |
| **None** | Directly |

If the proxy asks for a password, you are asked for it when you send, and you can keep it in the keychain of
your system.

## Network profiles
An internal API is often behind a jump server. A network profile is the way to it: a proxy, if there is
one, and then each SSH server in order. **Network profiles…**, in the menu of the environments, makes them.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/network-profile-dark.png">
  <img alt="A network profile with one SSH server" src="images/network-profile-light.png">
</picture>

1. **New profile…**, and in **Hops** the host and the user of each server, with how you log in to it.
2. In the environment, choose it in **Network profile**.
3. Send as always. The request goes by it, and **Timings** says so in **Went by**.

- **The first time that a server is seen,** the app shows its key and asks whether it is right. Compare it
  with what its administrator says.
- **If that key changes later, nothing is sent.** It is an error, and not a warning to accept: somebody could
  be in the middle.
- An environment with a network profile does not go by the proxy of the settings.
- **SpelaionDB and SpelaionSSH use the same profiles.** One that you change here changes there.
