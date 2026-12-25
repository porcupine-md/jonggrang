# GitHub issues

jonggrang can turn GitHub issues into tasks. When a task is done, the issue
gets a comment with the commit. It uses the [GitHub CLI](https://cli.github.com/)
`gh`, logged in with `gh auth login`, run in the project so `gh` finds the
repository from the git remote.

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
| goal | the issue body, then a line `GitHub issue: <url>` |
| paths | a `paths:` line in the body, globs split by commas or spaces. No line: no paths, and the worker leases what it edits |
| accept | an `accept:` line in the body. No line: `defaults.accept` from `jonggrang.yaml`. Neither: no gate |

An issue body can look like this:

```markdown
The login button does nothing on Safari.

paths: src/login/**, docs/login.md
accept: cargo test -p login
```

The lines may start with `- ` and the value may be in backticks.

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

## Config

Both blocks go in `jonggrang.yaml` and are optional:

```yaml
defaults:
  accept: cargo test      # gate for imported issues without an accept: line
github:
  close_issues: true      # close the issue when its task is done
```

See [Teams](teams.md) for the rest of `jonggrang.yaml`.
