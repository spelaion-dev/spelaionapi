# Teams

A team keeps its requests in its repository, in a folder called `.spelaion`, and shares them with git as the
rest of its code. There is no account and no server of ours.

```
.spelaion/
  apis/            collections, with a file for each request
  environments/    a file for each environment, with no secret in it
  tunnels/         network profiles
```

To begin, make the folder `.spelaion` in the repository. Then **Open a team's folder**, and choose the
repository.

## Review it before you trust it
What is in a repository was written by others. **Nothing of it is sent until you trust it.** The app shows
all that it says: which servers the requests go to, and what they take from your computer.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/team-review-dark.png">
  <img alt="The review of a team's folder that is new, file by file" src="images/team-review-light.png">
</picture>

**Trust what is shown** trusts exactly that. What you save yourself in the app is trusted as you saved it.

## When it changes
After a `git pull`, what changed is not sent until you review it again. Only the changes are shown, as they
were and as they are now:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/team-changed-dark.png">
  <img alt="A review that shows that the address of a request now goes to another server" src="images/team-changed-light.png">
</picture>

Here a request of the team now takes its token to another server. That is what the review is for: ask who
changed it before you trust it.

**Stop trusting** and **Close the folder** are in the menu of its row. Neither changes its files.

## Secrets
The files of the team say that a secret exists, and not what it is. In an environment choose **A secret, in the
keychain** or **A secret, asked each time**, and each person has their own. A file of a team cannot use `op://…`
nor `cmd:…`, because they start a program.

You can also use a request of the team in an environment of your own.

## In the team's CI
`spelaionapi check` looks at the folder as a review would, and fails if it has a secret, a server that is
not verified, a file that does not load or access for agents:

```sh
spelaionapi check --strict path/to/the/repository
```

It reads nothing of yours and sends nothing. With `--strict`, a warning fails it too.
