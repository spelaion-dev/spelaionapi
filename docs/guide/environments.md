# Environments

An environment says what each variable is worth in one place: your computer, a test server, production. A
request says `{{base_url}}/orders`, and goes to one or another as you choose. `Ctrl+E` is **Choose the
environment**, and its menu has **New environment…**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/environment-dark.png">
  <img alt="An environment of production: its variables, the servers of its secrets and its network profile" src="images/environment-light.png">
</picture>

## Variables
Write `{{name}}` in the address, the parameters, the headers, the authentication or the body. The app completes
the names, and marks the ones that have no value. `Ctrl+.` over one is **Show the variable under the
cursor**: what it is worth, where it comes from, and a place to change it.

A request with a variable that has no value is not sent, and says which one it is.

`{{$guid}}`, `{{$timestamp}}` and others like them are made up by the app in each send. They need no environment.

## Secrets
| Its value is | |
|---|---|
| **In the file** | Written in clear. Not for a secret |
| **A secret, in the keychain** | In the keychain of your system. The file says only that it is there |
| **A secret, asked each time** | You write it before each send, and it is not kept |
| **A secret, somewhere else** | `env:NAME`, a variable of your system; `op://…`, in 1Password; `cmd:…`, what a program prints |

**Its secrets go only to some servers** is the list of where they may go. A request that would take one to
another server is not sent. Turn it on wherever there is a secret: a wrong address is then an error, and
not a leak.

## What is asked before sending
The **Type** says what the environment is. In **Production**, a request that may change something asks
first, with the method and the server in sight.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/guarded-dark.png">
  <img alt="The question before a DELETE goes to production" src="images/guarded-light.png">
</picture>

What only reads, such as a `GET`, goes without a question.

## Several at once
**Compare environments…** puts them side by side, to find the variable that one lacks. A secret is never shown.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/environments-compare-dark.png">
  <img alt="Three environments side by side, and a variable that one of them does not have" src="images/environments-compare-light.png">
</picture>

**Duplicate** makes a copy without its secrets, unless you turn on **Copy its secrets too**.

## Certificates
In **Secure connection** of an environment:

- **Authorities that it trusts besides the system’s**, for a server with a certificate of your company.
- **Client certificate** and **Its private key**, for a server that asks who you are.
- **Do not verify its servers**. Anybody on the way could then be the server: use it only for one on your
  own computer. It is marked **Not verified** wherever it is used.

## Cookies
Each environment has its own cookies, and they go only with what is sent in it. **Cookies…**, in the menu
of the environments, shows, adds and deletes them. They last until the app closes, unless you turn on
**Keep them after SpelaionAPI closes**: then they are kept encrypted on this computer.
