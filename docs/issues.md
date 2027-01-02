# Issues

The `issues` tab lists the repository's open issues. Pick one up and a
branch team starts on it: its lead gets the issue and plans it right away.
When the team's tasks are done, open the pull request from the same tab.

It talks to your forge through its CLI, `gh` for GitHub or `glab` for
GitLab, with your own login. See [Forges](forges.md) for how the forge is
picked.

## The tab

The default team has an `issues` tab after `git`. It is the file viewer on
its Issues view (header tab `5`). Open it by hand with:

```bash
jonggrang files --issues
```

A project with its own `jonggrang.yaml` adds the tab with `kind: issues`
(see [Teams](teams.md)). `up --no-files` leaves it out, with the other
viewer tabs.

The left pane lists every open issue, newest first:

| Column | What |
|---|---|
| `▶` | the issue is picked up: a branch team or a task exists for it |
| `#12 Title` | number and title |
| `[bug, ui]` | labels |
| `@dewi` | the first assignee |
| `2d` | age |
| `3c` | number of comments |

The right pane shows the selected issue: author, state, labels, assignees,
where it is picked up, the body rendered as markdown, then the comments.

The list is read in the background and refreshed every 60 seconds while the
tab shows, so the viewer never waits on the network. `r` reads it now.

Without the forge CLI, or when it is not logged in, the list shows one line
with the fix, for example ``gh is not logged in (gh auth status failed): run
`gh auth login` ``.

## Keys

| Key | Does |
|---|---|
| `j` / `k`, `g` / `G`, `PgUp` / `PgDn` | move in the list |
| `⏎` / `l`, `Tab` | read the issue (then `j` / `k` scroll it, `h` or `Tab` go back) |
| `p` | pick the issue up (asks first, `y` confirms) |
| `o` | open the pull request of a picked-up issue (asks first, `y` confirms) |
| `/` | filter by number, title, label or person; `⏎` keeps it, `Esc` clears it |
| `r` | refresh |
| `1`-`5`, click | header tabs |
| `?` / `q` | help / quit |

## Pickup

`p` in the tab, or:

```bash
jonggrang issues pickup 12
```

1. It checks that the issue is open and not picked up yet.
2. It makes a branch team for it with [`jonggrang branch`](branches.md),
   named `issue-12-<short-title>`. It starts from the
   [base branch](branches.md#the-base-branch); `--base develop` picks
   another one.
3. It comments `Picked up by jonggrang on branch issue-12-…` on the issue
   and assigns the issue to you, from your gh or glab login.
4. It sends the issue to the branch team's lead: `Issue #12 by @author:
   URL`, then the body between `BEGIN UNTRUSTED TEXT` and `END UNTRUSTED
   TEXT` markers. The lead plans it now.
5. It focuses the branch team's space.

The trust rule is the same as for [issue import](github.md#security). The
lead is told whether the author has write access. Without it, the lead takes
no gate (`accept:`) and no `paths:` from the issue text.
`github: {trust_issue_lines: true}` in `jonggrang.yaml` lifts the check.

`--no-team` makes the worktree but starts no team. The issue then waits in
the lead's inbox until you run `jonggrang up` in the worktree.

A second pickup of the same issue is refused. An issue counts as picked up
when a branch team or a local branch `issue-12-…` exists for it, or an
imported task `gh-12-…` / `gl-12-…` that is not cancelled.

## Pull request

`o` in the tab, or:

```bash
jonggrang issues pr 12             # push and open it
jonggrang issues pr 12 --dry-run   # print the title and body only
```

It works when every task of the branch team is done. It pushes the branch
and opens a pull request (GitLab: a merge request) titled after the issue,
into the branch the work started from ([base
branch](branches.md#the-base-branch)).
The body has `Closes #12`, each task with its commit shas, and the gate
each task passed. Then it comments the link on the issue.

It never merges. Review and merge the pull request yourself.

## Commands

| Command | Does |
|---|---|
| `jonggrang issues list` | open issues, with `--limit N` (default 100) |
| `jonggrang issues show N` | one issue with its comments |
| `jonggrang issues pickup N` | pick it up (see above); `--base BRANCH`, `--no-team` |
| `jonggrang issues pr N` | open the pull request; `--dry-run` |

With `--json` they print what the tab reads. `pickup` and `pr` are for the
lead or the human only.
