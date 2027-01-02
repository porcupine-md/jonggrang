# Branches: a second team on its own branch

```bash
jonggrang branch                       # generated branch name, e.g. brisk-otter
jonggrang branch feat/login-page       # branch feat/login-page, folder feat-login-page
jonggrang branch list                  # slug, branch, path, workspace (open?)
jonggrang branch close feat/login-page # or by slug: branch close feat-login-page
```

`jonggrang clone …` is the old name of the command and still works. It runs
`jonggrang branch …`.

## Start a branch team

![In candi: right-click the jonggrang:demo-app space, choose New branch…, type feat/login-page; the feat-login-page space opens with its own lead and board, then a click on each space switches between the two teams](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/branches/branch-new-candi.gif)

Right-click the space, choose **New branch…**, type the name. The new space opens with its own lead. Click a space in the sidebar to switch.

`branch [name]` takes a git branch name as you would write it, usually
`<type>/<feature>`: `feat/login-page`, `fix/x`, `login`. The name is used
verbatim, with no prefix and no rewriting. Nothing is made when the name:

- fails `git check-ref-format --branch`, or
- is checked out in another worktree, the parent's or another branch team's.

`branch` fetches, then adds a git worktree beside the repository on that
branch:

| The branch | What `branch` does |
|---|---|
| exists locally | checks it out |
| exists only on origin | checks it out, tracking origin |
| is new | starts it from the [base branch](#the-base-branch) |

## The base branch

A new branch starts from, in this order:

1. `--base <branch>`: `jonggrang branch fix/x --base develop`
2. `branch.base` in `jonggrang.yaml`
3. origin's default branch, or local `main` or `master` without a remote

It does not start from the branch you are on. When you are on another
branch and neither 1 nor 2 chose the base, `branch` says so:

```text
✔ branch fix/x from origin/main in /work/app.clones/fix-x
! fix/x starts from origin/main, not from your current branch develop (to start from it: --base develop)
```

Set it once when your team merges into another branch than the default one:

```yaml
branch:
  base: develop
```

The base is origin's branch after the fetch, else a local branch of that
name. Commits on your local `develop` that are not pushed are not in it. A
base that exists in neither place is an error. So is `--base` for a branch
that already exists. Without `--base`, an existing branch is checked out as
it is.

jonggrang 0.54.1 and older refuse a `jonggrang.yaml` with `branch:`. Update
every machine that uses the file first (`jonggrang update`).

[Issue pickup](issues.md#pickup) and the [bot](bot.md#pickup) use the same
base. Their pull request goes into the branch the work started from, so that
branch must be on origin by then. jonggrang keeps its name in the
repository's git config (`branch.<name>.jonggrang-base`). Closing the branch
team does not change it; deleting the branch removes it. For a branch you
made yourself the pull request goes into `branch.base`, else the default
branch.

## Names and folders

Only the derived names use the branch's slug. The slug is the branch name
in lowercase, with `/` turned into `-`, keeping only `a-z`, `0-9` and `-`.
`feat/login-page` becomes `feat-login-page`. A slug that is taken gets
`-2`, `-3` and so on. The slug names:

- the folder `<repo-parent>/<repo>.clones/<slug>`
- the workspace (space) label `<slug>`

Each branch worktree is recorded in `.git/jonggrang-clones.json` of the
parent repository: branch, slug, path and workspace. jonggrang also
recognises a worktree placed directly in `<repo>.clones/`, and an older one
on a `clone/<name>` branch. The folder keeps its `.clones` name.

## The branch's team

The branch worktree is a separate project with a fresh `.jonggrang/`
ledger. The committed memory comes with the checkout.

Its team runs in a new workspace (space) `<slug>` in the session you are
in. It shows up in the sidebar beside the parent's team at once, also
under `attach --remote`. No new session is made. The session is, in order:

1. `$CANDI_SESSION`, when you run `branch` from a candi pane
2. the parent project's running session
3. the parent's default session

`--session <name>` puts it in another session. The worktree's
`.jonggrang/runtime.json` records the session and workspace. `up` inside
the worktree reuses that workspace while it is open.

The branch team uses the same team config as the parent, so `up` does not
ask "project or global?":

| The parent uses | The branch team uses |
|---|---|
| the config its running team recorded | that config |
| its own `jonggrang.yaml` | the worktree's copy, or the parent's file when the branch has none |
| the global team file | the global team file |
| no config | the lead alone |

`branch` writes no example `jonggrang.yaml` into the worktree.
`--config` overrides the choice.

The team starts with `up`, so `branch` takes `up`'s flags: `--lead`,
`--workers`, `--config`, `--ask`, `--dry-run` and the rest (`jonggrang
branch --help`). `--no-team` only creates the worktree.

| Started from | What happens |
|---|---|
| a terminal | `branch` prints the workspace and leaves the focus alone |
| "New branch…" in the candi space menu | it asks for a branch name (e.g. `feat/login`), runs the same command on the server and switches to the new workspace |

## Close a branch team

![In candi: right-click the feat-login-page space, choose Close branch…; the dialog says it stops the team and deletes the folder, uncommitted changes are lost and the branch stays; Enter confirms; a notice says the worktree was removed and branch feat/login-page kept, and the space leaves the sidebar](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/branches/branch-close-dialog.gif)

Right-click the branch space, choose **Close branch…**, press `↵`. The space leaves the sidebar. The branch stays.

The space menu of a branch space has **Close branch…**. Right-click the
space in the sidebar. It asks to confirm, then runs `jonggrang branch close
<branch> --no-push --yes` on the server: no push, the folder is deleted and
the branch stays. It is there for every space `jonggrang branch` or **New
branch…** created, also after a session restore, because candi records the
space as a linked Git worktree.

`branch close [branch-or-slug]` closes a branch team. With no name it
closes the branch worktree you are in. The steps:

1. It asks whether to push the branch: `git push -u origin <branch>`, with
   the real branch name.
2. If you say no, it warns that the worktree folder will be deleted, lists
   uncommitted changes and asks you to confirm.
3. It closes the branch's workspace. The team's panes go with it. No other
   workspace is touched.
4. It removes the worktree and its record.

The branch always stays in the repository. Without a terminal, pass
`--push`, or `--no-push --yes`.
