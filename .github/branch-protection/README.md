# Branch protection

`main` and `dev` change only through pull requests whose CI is green, `dev` has a merge queue,
and a pull request that touches a file of `.github/CODEOWNERS` waits for the approval of an
owner who is not its author. These files are that protection, as GitHub's API takes it.

| File | What it sets |
|---|---|
| `dev.json` | `dev`: pull requests only, "CI passed" green, a code owner's approval where `CODEOWNERS` asks for it, linear history, no force push, no deletion. Administrators are held to the same rules. |
| `main.json` | `main`: the same, without linear history (a release is a merge commit from `dev`). |
| `dev-merge-queue.json` | A ruleset with `dev`'s merge queue: each pull request is tested again on top of the current `dev` and of the ones queued before it, and rebased in only if that run is green. Nobody bypasses it. |

The only required check is "CI passed", the last job of `.github/workflows/ci.yml`. Adding a
job to CI never needs a change here. `app_id` 15368 is GitHub Actions: a status posted by
anything else does not count.

## Applying it

From the repository's root, with `gh` logged in as an administrator:

```bash
gh api -X PUT repos/spelaion-dev/spelaionapi/branches/dev/protection --input .github/branch-protection/dev.json
```

```bash
gh api -X PUT repos/spelaion-dev/spelaionapi/branches/main/protection --input .github/branch-protection/main.json
```

```bash
gh api -X POST repos/spelaion-dev/spelaionapi/rulesets --input .github/branch-protection/dev-merge-queue.json
```

The first two can be run again to apply a change. The ruleset is created once: to change it,
find its id with `gh api repos/spelaion-dev/spelaionapi/rulesets` and use
`gh api -X PUT repos/spelaion-dev/spelaionapi/rulesets/<id> --input …`.
