# Useful commands

| Command | What |
|---|---|
| `jonggrang onboard` | guided setup, re-runnable (alias `setup`): checks, harnesses, team, candi integrations and preferences, then a diff before writing; `--check` reports the machine only ([Onboarding](onboarding.md)) |
| `jonggrang team …` | `show [--global]`, or change the team config without questions with the wizard's flags (`set`); `apply [--dry-run] [--now]`: make the running team match the team file (restart changed agents, add and stop the rest) |
| `jonggrang task …` | `import`, `add`, `list`, `get`, `next`, `current`, `done`, `block`, `wait`, `retry`, `cancel` |
| `jonggrang lease …` | `list`: who holds which glob. `release`: free stuck leases, lead or human only ([below](#free-a-stuck-lease)) |
| `jonggrang diff tN` | that task's changes, from its base to the file now. On a terminal it opens the [diff viewer](files-and-git.md#diffs); piped or with `--json` it prints plain text |
| `jonggrang up` / `attach` | set the project up and start the team, or attach to it when it already runs (a stopped team session is restored; first run on a terminal: a team/session wizard; `--setup`, `--default`, `--no-interactive`; `--no-start`: only set up `.jonggrang/`, `.gitignore` and the team flags in jonggrang.yaml; the team opens as a space in the shared `default` session unless `--session NAME` or `--new-session [NAME]` (a session of the project's own) says otherwise, see [Sessions](sessions.md)) / join the session (with more than one session on a terminal, a session picker first (`--session` skips it; `--remote` lists the host's sessions); `attach --remote <ssh-target>`: on another machine) |
| `jonggrang down` | stop this project's team: close its space in its session and mark its agents gone; other teams' spaces and the `default` session keep running ([Sessions](sessions.md#stop-one-team-down)). Asks first when the team is busy; `--yes` skips the question |
| `jonggrang branch …` | `[name]`, `list`, `close`: a second team on its own branch worktree (old name: `clone`) |
| `jonggrang machine …` | saved SSH machines: `add`, `list`, `rm`, `status`, … |
| `jonggrang agent …` | `add`, `stop`, `restart` (a gone agent, or `--idle` / `--all [--include-lead] [--dry-run]` for a fresh context), `forget`, `prune`, `hide`, `show`, `rename`, `list`, `register` |
| `jonggrang layout <tab> [preset]` | show or change a tab's layout (`layout apply`: agents to their placement tabs; `layout reset [--dry-run]`: the whole workspace back to jonggrang.yaml) |
| `jonggrang compact on\|off\|status` | small-screen mode: hide workers and reviewers, board on its own tab; `off` undoes it |
| `jonggrang board` / `watch` / `status` | orchestrator, interactive or plain |
| `jonggrang files` / `git` | viewer and git UI |
| `jonggrang link …` | `send`, `inbox`, `list` |
| `jonggrang memory …` | `list`, `show`, `search`, `doctor`, `add` |
| `jonggrang events` | event log |
| `jonggrang report` | session report: tasks, times, gate failures, commits, tokens and cost (`--json`, `--html FILE`) |
| `jonggrang doctor` | versions, candi, agent CLIs, hooks, database, stuck leases, gone agents, disk space; `--report` for a bug report ([below](#doctor)) |
| `jonggrang skill` | the playbook agents read first (`skill --list`) |
| `jonggrang e2e …` | `run [SCENARIO…] [--real claude\|pi] [--keep]`, `list`: end-to-end scenarios in throwaway sandboxes; `review tN [--plan] [--here]`: the e2e review lane |
| `jonggrang runtime …` | the embedded candi CLI |

Every command takes `--root DIR`. Without it the project root is `$JG_ROOT`,
else the nearest ancestor with `.jonggrang/`, else the git toplevel, else
the current directory. Most commands take `--json` for machine-readable
output.

`jonggrang <command> --help` is the contract. If this file and `--help`
disagree, trust `--help`.

## Doctor

`jonggrang doctor` checks the machine, the candi session and the project.
Each line has a level. A line that needs action shows the command to type
after `→`.

| Mark | Level | Exit code |
|---|---|---|
| `✔` | ok | 0 |
| `·` | info | 0 |
| `!` | warn | 0 |
| `✗` | fail | 1 |

What it checks:

| Check | Fails or warns when |
|---|---|
| `jonggrang` | never: the version, embedded candi version, OS and binary path |
| `candi server` | the session does not answer (fail), runs a different candi (warn), or no session runs (warn) |
| each harness | a harness the team file starts is not on PATH (fail). Installed ones show their `--version`. Others are listed under `not installed`. |
| `<harness> hooks` | old project files from an earlier `init` are still there (warn) |
| `database` | `.jonggrang/state.db` is missing or does not open (fail) |
| `stuck lease` | a task that is not claimed, running or waiting still holds a lease, or the holder is gone (warn). The fix depends on the task's status, see below. |
| `gone agents` | info only. `jonggrang agent prune` forgets them. |
| `stale agent` | an agent marked working was not seen for 30 minutes (warn) |
| `.gitignore` | `.jonggrang/` is not ignored (warn) |
| `disk` | less than 1 GB free where `.jonggrang/` lives (warn), less than 100 MB (fail) |
| `git`, `node`, `security skill` | missing (warn): only the security review lane needs them |

```bash
jonggrang doctor                     # the checks, with fixes
jonggrang --json doctor              # {ok, checks: [{name, level, detail, fix}]}
jonggrang doctor --report            # plain text to paste into a bug report
jonggrang doctor --remote my-server  # also the jonggrang version on that SSH host
```

What frees a stuck lease:

| Task status | Fix |
|---|---|
| review, blocked | `jonggrang task retry <task>` |
| queued | `jonggrang task cancel <task> --reason "stuck lease"` |
| claimed, running, waiting, holder gone | `jonggrang agent restart <holder>`, or cancel the task as above |
| done, approval, cancelled, or the task is gone | `jonggrang lease release --task <task>` |

`--report` prints a fenced plain-text block. It holds no environment values
and no tokens. Your home directory shows as `~`.

### Free a stuck lease

`jonggrang lease release` frees leases that no agent will give up. Only the
lead or a human may run it. MCP `lease_release` only gives up the caller's
own globs.

```bash
jonggrang lease release --task t7             # every lease of task t7
jonggrang lease release 'docs/**'             # every lease glob that docs/** covers
jonggrang lease release 'src/**' --task t7    # only t7's leases under src/**
jonggrang lease release --task t7 --dry-run   # show what would be freed
jonggrang lease release --task t7 --force     # t7 is still running
```

| Rule | What happens |
|---|---|
| The task is done, approval, cancelled, review, blocked, queued, or missing from the ledger | freed |
| The task is claimed, running or waiting | refused. With `--force`: freed, and its agent gets a link message |
| The glob is inside a lease glob, such as `src/a.rs` for `src/**` | refused. The error names the whole glob to give |
| Nothing matches | refused, nothing freed |

Each freed task gets a `lease.freed` event. Open lease requests for the
freed paths are closed.

## Session report

`jonggrang report` summarises a session from the event log. Per task it shows
the title, assignees, wall time from claim to done, gate runs and failures
(with the failing check's tail while the task still holds it), waits,
handoffs, review rejections and the commit. Per agent it shows the tasks done
and the busy time (time holding a task, minus waits). Totals cover the whole
window.

```bash
jonggrang report                        # since the last `jonggrang up`
jonggrang report --since 2h             # or an event seq, or an RFC 3339 time
jonggrang report --all                  # the whole event log
jonggrang --json report                 # machine-readable
jonggrang report --html report.html     # also write one self-contained page (light and dark, no scripts)
```

## Session summary

When every task is done, the board writes a short summary. It is the same
moment `all_done` automations fire. `jonggrang watch` writes it too before
it exits. It is written once per drained board.

| Where | What you get |
|---|---|
| `.jonggrang/reports/<time>.md` | the summary file, time in UTC, e.g. `20261225-070000.md` |
| the lead | a board update: one headline line, the file path, tasks still open |
| the board | a green banner with the headline and the path. Press `s` to dismiss it. |
| `jonggrang status` | the same line under the header. `--json` has a `summary` field. |

The summary lists:

- tasks done and cancelled
- tasks done after a failed gate
- commits and wall time since the last `jonggrang up`
- tokens and cost, from [Tokens and cost](#tokens-and-cost)
- open follow-ups: tasks in review or blocked, gotchas added to project memory

Turn it off in `jonggrang.yaml`:

```yaml
session_summary: false
```

## Tokens and cost

`jonggrang report` also shows tokens and cost per agent and per task.
The board shows the same per agent in its `usage` column:
`1.2M $3.10`, or `1.2M` when there is no cost, or `—` when there is no data.

The hook reads each agent's own session file on every tool call. It adds
what is new to the task the agent holds at that moment. Use while holding
no task is listed as `(no task)`.

| Harness | What jonggrang reads |
|---|---|
| Claude Code | tokens from the transcript. A cost only when the transcript has `cost-state` lines, which recent Claude Code versions do not write. |
| Pi | tokens and cost from the session file. The jonggrang Pi extension sends its path. |
| other harnesses | nothing: `—` |

- Tokens are input, output, cache read and cache write, summed.
- Cost is in US dollars, as the harness reports it. jonggrang does not
  price tokens itself.
- Usage covers the whole ledger. `--since` and `--all` do not change it.
- `--json`: a `usage` object with `agents`, `tasks`, `no_task` and `total`.
  `jonggrang --json status` has a `usage` field on each agent.
- A Pi agent started on an older jonggrang runs an extension that does not
  send the session file. It shows `—` until it restarts. Each start writes
  the current extension.
