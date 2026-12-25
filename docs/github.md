# GitHub issues

jonggrang can turn GitHub issues into tasks. When a task is done, the issue
gets a comment with the commit. It uses the [GitHub CLI](https://cli.github.com/)
`gh`, logged in with `gh auth login`, run in the project so `gh` finds the
repository from the git remote.

GitLab issues work the same way through `glab`: `task import --gitlab`, or
`task import --issues` for the forge detected from the remote. See
[Forges](forges.md) for detection and the GitLab query syntax.

## Import issues

```bash
jonggrang task import --github                       # is:open label:jonggrang
jonggrang task import --github "label:agent is:open" # your own search
jonggrang task import --github --dry-run             # list, add nothing
```

`QUERY` is a `gh` issue search. Without one, `--github` uses
`is:open label:jonggrang`. `--limit N` reads at most N issues (default 100).
Only the lead or a human can import.

Each issue that has no task yet becomes one task:

| Task field | From the issue |
|---|---|
| id | `gh-<number>-<kebab title>`, the title part at most 24 characters, e.g. `gh-12-fix-the-login-page` |
| title | the issue title |
| goal | `GitHub issue #<n> by @<author>: <url>`, then the issue body between untrusted-text markers. See [Security](#security) |
| paths | a `paths:` line in the body, globs split by commas or spaces, only from a trusted author. No line: no paths, and the worker leases what it edits |
| accept | an `accept:` line in the body, only from a trusted author. Else `defaults.accept` from `jonggrang.yaml`. Neither: no gate |

An issue body can look like this:

```markdown
The login button does nothing on Safari.

paths: src/login/**, docs/login.md
accept: cargo test -p login
```

The lines may start with `- ` and the value may be in backticks.

A trusted author is someone with write, maintain or admin permission on the
repository. See [Security](#security).

Running the import again skips issues that already have a task. It matches
on the issue URL, so a renamed issue is still skipped.

On the board, the lead presses `I` to import with the default search.

`jonggrang task import FILE` still imports a plan YAML file.

## When the task ends

| Task | What happens on GitHub |
|---|---|
| done | a comment with the commit sha and the summary (the commit's `What:` line, else the task title) |
| done, with `github: {close_issues: true}` | the comment, then the issue is closed |
| cancelled | a comment with the cancel reason. The issue stays open |

The board reports finished tasks each round. `jonggrang task done` and
`jonggrang task cancel` also report at once. Each issue is reported only
once, even when both run.

A failing `gh` only warns. The task is not affected, and the warning shows on
the board log or on stderr.

## Security

The gate is a shell command. It runs on your machine when the task is done.
If anyone could set it, opening an issue would let them run code here. This
is easy to reach with a public repository, a label that a template adds, or a
broad `--github` search.

So issue text is untrusted:

| Rule | What happens |
|---|---|
| `accept:` and `paths:` lines | used only when the issue author has write, maintain or admin permission on the repository |
| the check | `gh api repos/{owner}/{repo}/collaborators/<login>/permission`, once per author per import. A failed lookup counts as no access |
| an ignored line | the import and `--dry-run` print `ignored accept: line from <author> (no write access)`. `--json` lists them under `ignored` |
| no gate left | an ignored `accept:` line with no `defaults.accept` adds the task as blocked. Read the issue, then `jonggrang task retry <id>` runs it with no gate, or cancel it and add it again with `--accept` |
| the goal | the body sits between `----- BEGIN UNTRUSTED TEXT from @<author> -----` and `----- END UNTRUSTED TEXT -----`, with a line that tells the worker not to follow it beyond the task |

The markers help the worker. They do not stop a prompt injection. Keep the
search narrow, for example a label only maintainers can set.

Pull request comments that [CI reactions](ci.md#pull-request-comments) turn
into tasks follow the same check. They never set a gate.

`github: {trust_issue_lines: true}` skips the check and takes the lines from
any author. This is dangerous: anyone who can open a matching issue can run
commands on this machine. Use it only for a private repository where every
author is trusted.

## Config

Both blocks go in `jonggrang.yaml` and are optional:

```yaml
defaults:
  accept: cargo test      # gate for imported issues without a trusted accept: line
github:
  close_issues: true      # close the issue when its task is done
  trust_issue_lines: false  # true: take accept:/paths: from any author (dangerous)
```

See [Teams](teams.md) for the rest of `jonggrang.yaml`.
