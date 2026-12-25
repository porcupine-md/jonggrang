# Forges: GitHub and GitLab

[CI reactions](ci.md) and [issue import](github.md) talk to your forge
through its command line tool:

| Forge | CLI | Log in |
|---|---|---|
| GitHub, GitHub Enterprise | [gh](https://cli.github.com) | `gh auth login` |
| GitLab, gitlab.com or self-hosted | [glab](https://gitlab.com/gitlab-org/cli) | `glab auth login` |

jonggrang runs the CLI in the project directory, so the CLI finds the
repository from the git remote. jonggrang stores no token. When the CLI is
missing or not logged in, these features are off and nothing else changes.

## Which forge

jonggrang picks the forge in this order:

1. `forge: github` or `forge: gitlab` in `jonggrang.yaml`.
2. The host of the `origin` remote:
   - `github.com` means GitHub.
   - `gitlab.com`, or a host in glab's `config.yml`, means GitLab.
   - A host in gh's `hosts.yml` (GitHub Enterprise) means GitHub.
   - Any other host with `gitlab` in its name means GitLab.
3. Otherwise GitHub.

```yaml
forge: gitlab   # in jonggrang.yaml: use glab whatever the remote says
```

`jonggrang doctor` shows a `forge` line: the forge, how it was picked, and
whether its CLI is installed and logged in.

## What each forge does

| Feature | GitHub (gh) | GitLab (glab) |
|---|---|---|
| runs of a commit | `gh run list --commit <sha>` | `glab api projects/:id/pipelines?sha=<sha>` |
| failed jobs | `gh run view <id> --json jobs` | `glab api projects/:id/pipelines/<id>/jobs` |
| failed job log | `gh run view <id> --log-failed` | `glab api projects/:id/jobs/<id>/trace` |
| fix task gate | the job's `run:` step in `.github/workflows/` | the job's `before_script` and `script` in `.gitlab-ci.yml` |
| review comments | `gh pr view --json comments` | merge request notes through `glab api` |
| issue search | `gh issue list --search QUERY` | `glab api projects/:id/issues` |
| comment on an issue | `gh issue comment <url>` | `glab issue note <iid>` |
| close an issue | `gh issue close <url>` | `glab issue close <iid>` |
| write access | `gh api …/collaborators/<login>/permission`: write, maintain or admin | `glab api projects/:id/members/all/<user id>`: access level 30 (Developer) or more |

On GitLab a pipeline is a run named `pipeline`, and a job's stage is its one
step. A fix task for a parallel job such as `test 2/3` takes its gate from
the `test` job. A gate is only taken from a script with one plain command
per line and no `$` variables.

The trust rules are the same on both forges. Issue and comment text is
untrusted. `accept:` and `paths:` lines count only from authors with write
access. See [GitHub issues](github.md#security). Job logs pass through the
same secret redaction on both forges, including GitLab tokens (`glpat-…`).

## Import issues

```bash
jonggrang task import --issues            # the detected forge, its default search
jonggrang task import --github [QUERY]    # always GitHub
jonggrang task import --gitlab [QUERY]    # always GitLab
```

Task ids start with `gh-` for GitHub issues and `gl-` for GitLab issues, for
example `gl-4-fix-the-store`.

### Query syntax

| Forge | QUERY | Default |
|---|---|---|
| GitHub | a [gh issue search](https://docs.github.com/en/search-github/searching-on-github/searching-issues-and-pull-requests) | `is:open label:jonggrang` |
| GitLab | space-separated terms, below | `label:jonggrang` |

GitLab terms:

| Term | Meaning |
|---|---|
| `label:X` | has label X. Repeat for several labels, all required |
| `is:open`, `is:closed`, `is:all` | state (default open) |
| `assignee:U`, `author:U` | by username |
| other words | text search in title and description |

Example: `jonggrang task import --gitlab "label:agent label:bug login"`.

The board's import (the `I` key, see [GitHub issues](github.md)) uses the
detected forge and its default search. The `github:` block in
`jonggrang.yaml` (`close_issues`, `trust_issue_lines`) applies to both
forges.
