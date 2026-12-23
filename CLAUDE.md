@AGENTS.md

# Working with Claude Code

These notes are for Claude Code sessions only; AGENTS.md still rules everything it covers.

## Models and subagents
- The main session does its own work: code, fixes, builds, tests, git, pull requests, Plane and
  cleanup. It already has the context; a subagent starts cold and loads it all again before
  doing anything.
- Choose the session's model when it starts: Opus for design or new code, Sonnet for
  documentation and mechanical fixes. Changing it midway reads the whole context again.
- Use a subagent only for work that reads a lot and hands back a little (a wide search, a long
  log), on Sonnet, or for a second look at a delicate change. Its prompt points to the
  repository for any procedure instead of repeating it.
- Run long builds and the smoke test in the background (`run_in_background`), where waiting
  costs nothing.
- Nothing only waits for a merge: `gh pr merge --auto` queues a pull request once its checks
  pass.

## Sessions
- Keep one session for several pull requests and compact it between them, not in the middle of
  one. Only a person can type `/compact`: when the work is finished, say that it is a good
  moment.
- Start a new session for an unrelated subject, or when the context has become confused.
- Compacting loses detail, so keep nothing only in the chat: progress goes in the Plane item and
  the pull request, decisions in an ADR or the file they rule.

## Worktrees
- A worktree is for work that runs beside other work and does not touch the same files. Its first
  build starts from nothing, so work that runs alone is quicker in the main checkout.
- Create it from the main checkout and an up-to-date `dev`: `git fetch`, then
  `git worktree add --no-track -b <branch> .claude/worktrees/<name> origin/dev`. Then run
  `npm ci` in its `apps/desktop` and copy the main checkout's `testing/docker/keys` into its
  `testing/docker`: they are not in git, and new keys would not match the running servers.
- Every checkout shares one `testing/docker` (the same Compose project and ports), so only one
  uses it at a time. Before stopping its containers, check that no other session is using them.
- Remove it only when `gh pr view <N> --json state,headRefOid` says that its pull request is
  `MERGED` and gives the branch's last commit. If the commit is another, some were never pushed:
  keep it and say so. From the main checkout, `git worktree remove .claude/worktrees/<name>`,
  which deletes its `target` too, and `git branch -D <branch>` (`-d` refuses, because the merge
  queue rebased its commits).
- Never pass `--force` to `git worktree remove`: it refuses when there is uncommitted work, and
  that work would be lost.
