# CI reactions

After you push, jonggrang can watch the CI runs for the pushed commit:
GitHub Actions runs or GitLab pipelines. When a run fails, the board adds a
fix task for each failed job. A worker then picks the task up like any other.

It uses the [gh CLI](https://cli.github.com) on GitHub and
[glab](https://gitlab.com/gitlab-org/cli) on GitLab. See
[Forges](forges.md) for how jonggrang picks one and what each runs. The
examples below use gh. It is off by default.

## Turn it on

Add a `ci:` block to `jonggrang.yaml`:

```yaml
ci:
  react: true        # watch pushed commits and add fix tasks (default false)
  max_attempts: 2    # fix tasks per job before the lead is asked instead
  pr_comments: false # new pull request comments become tasks too
```

Then install the forge CLI and log in:

```bash
gh auth login        # or: glab auth login
jonggrang doctor     # the `ci` line says on, or why it is off
```

When the CLI is missing or not logged in, the feature stays off. `jonggrang
doctor` shows a warning with the reason, and the board logs it once.

## What the board does

The board checks every 30 seconds while `react` is on.

1. It reads the upstream of the current branch, for example `origin/main`.
   When that commit changes, for example after `git push`, the commit is
   watched.
2. For each watched commit it runs `gh run list --commit <sha>`. Each
   finished run is recorded. A commit stops being checked once all its
   runs have finished, or after 24 hours.
3. For each failed job of a failed run it adds a task.

The board header shows the newest watched commit:

| Header | Meaning |
|---|---|
| `CI … 1a2b3c4` | runs are still going |
| `CI ✗ 1a2b3c4` | a run failed |
| `CI ✓ 1a2b3c4` | every run passed |

## The fix task

| Field | Value |
|---|---|
| id | `ci-fix-<shortsha>-<job>`, for example `ci-fix-1a2b3c4-test` |
| goal | the job name, the run link, the failed step names and the last 150 lines of the failed step log from `gh run view --log-failed` |
| paths | the files named in the log that exist in the repo, at most 20 |
| gate | the failed steps' `run:` command from the workflow file, else a default |

Secrets in the log are redacted before they reach the goal. This uses the
same redaction as the hook output.

When no file in the log exists in the repo, the task leases nothing. Its
goal asks the worker to call `lease_extend` first.

The gate is the workflow step's command when every failed step is a single
`run:` line without `${{ }}`. Otherwise it is the project default:

| Project has | Gate |
|---|---|
| `Cargo.toml` | `cargo test --workspace` |
| `package.json` | `npm test` |
| `go.mod` | `go test ./...` |
| none | no gate |

## The limit

A job gets at most `max_attempts` fix tasks on a branch. The count starts
over when the workflow passes on that branch again. After the limit, the
next failure adds no task. The lead gets a message with the run link instead.

## Pull request comments

With `pr_comments: true` the board also reads the pull request of the
current branch (`gh pr view`). The first time it sees a pull request, it
skips the comments already there. Each new comment after that becomes a task
`ci-pr-<number>-<n>`, when its author has write, maintain or admin permission
on the repository. Other comments add no task. The task holds the comment
text, redacted, between untrusted-text markers, and leases nothing. Its gate
is the project default, never text from the comment. See
[GitHub issues, Security](github.md#security). A pull request gets at most `max_attempts` such tasks per head
commit. Further comments go to the lead as messages.

## Commands

| Command | What |
|---|---|
| `jonggrang ci status` | whether CI reactions are on, each watched commit, its runs (✓ or ✗) and its fix tasks. `--json` too |
| `jonggrang ci watch` | watch the upstream commit of the current branch, else HEAD, and check its runs now |
| `jonggrang ci watch --sha SHA` | watch that commit instead |

`ci watch` needs the forge CLI (gh or glab). With `react: false` it records the runs but adds no
task.

## Events

Everything is kept in the event log (`jonggrang events`). A restarted
board, or a second one, does not add the same task twice.

| Event | When |
|---|---|
| `ci.watch` | a commit is watched |
| `ci.run` | a run finished |
| `ci.failed` | a run failed (for notifications) |
| `ci.settled` | all runs of a commit finished |
| `ci.fix` | a fix task was added |
| `ci.limit` | the limit was hit and the lead was told |
| `ci.pr` | pull request comments were seen or turned into a task |
