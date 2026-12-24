# Branches: a second team on its own branch

```bash
jonggrang branch                       # generated branch name, e.g. brisk-otter
jonggrang branch feat/login-page       # branch feat/login-page, folder feat-login-page
jonggrang branch list                  # slug, branch, path, workspace (open?)
jonggrang branch close feat/login-page # or by slug: branch close feat-login-page
```

`branch [name]` takes a git branch name as you would write it, usually
`<type>/<feature>` (`feat/login-page`, `fix/x`, `login`), and uses it
verbatim: no prefix, no rewriting. It must pass `git check-ref-format
--branch` and must not be checked out in another worktree (the parent's or
another branch team's); otherwise nothing is made. `branch` fetches, then adds a git
worktree beside the repository on that branch: an existing local branch is
checked out, one that exists only on origin is checked out tracking it, and a
new one starts from the latest main branch (origin's default branch after the
fetch; without a remote, local `main` or `master`).

Only the derived names use the branch's slug (`/` becomes `-`, lowercase,
only `a-z`, `0-9` and `-` kept: `feat/login-page` → `feat-login-page`; a
taken slug gets `-2`, `-3`, …): the folder
`<repo-parent>/<repo>.clones/<slug>` and the workspace (space) label `<slug>`.
Each branch worktree is recorded (branch, slug, path, workspace) in
`.git/jonggrang-clones.json` of the parent repository; a worktree directly in
`<repo>.clones/`, or an older one on a `clone/<name>` branch, is recognised
too. (`clone` is the old name of the command and still works: `jonggrang
clone …` runs `jonggrang branch …`; the folder keeps its `.clones` name.)

The branch worktree is a separate
project: a fresh `.jonggrang/` ledger (the committed memory comes with the
checkout). Its team is a new workspace (space) `<slug>` in the session
you are in, so it shows up in the sidebar beside the parent's team at once,
also under `attach --remote`: `$CANDI_SESSION` from a pane, else the parent
project's running session, else the parent's default session. No new session
is made; `--session <name>` puts it in another one. The worktree's
`.jonggrang/runtime.json` records that session and workspace, and `up` inside
it reuses the workspace while it is open. Its team starts with `up`,
so `branch` takes `up`'s flags (`--lead`, `--workers`, `--config`, `--ask`,
`--dry-run`, …). From the terminal, `branch` prints the workspace and leaves
the focus alone; "New branch…" in the candi space menu asks for a branch name
(e.g. `feat/login`), runs the same command on the server and switches to the
new workspace. `--no-team` only creates the worktree.

`branch close [branch-or-slug]` (no name: the branch worktree you are in) asks whether
to push the branch (`git push -u origin <branch>`, the real branch name). If
not, it warns that the worktree folder will be deleted, lists uncommitted
changes, and asks you to confirm. It then closes its workspace (the
team's panes go with it; no other workspace is touched), removes the
worktree and its record. The branch always stays in the repository. Without
a terminal, pass `--push`, or `--no-push --yes`.
