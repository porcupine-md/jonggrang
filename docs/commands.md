# Useful commands

| Command | What |
|---|---|
| `jonggrang onboard` | guided setup, re-runnable (alias `setup`): checks, harnesses, team, candi integrations and preferences, then a diff before writing; `--check` reports the machine only ([Onboarding](onboarding.md)) |
| `jonggrang team …` | `show [--global]`, or change the team config without questions with the wizard's flags (`set`); `apply [--dry-run] [--now]`: make the running team match the team file (restart changed agents, add and stop the rest) |
| `jonggrang task …` | `import`, `add`, `list`, `get`, `next`, `current`, `done`, `block`, `wait`, `retry`, `cancel` |
| `jonggrang lease list` | who holds which glob |
| `jonggrang diff tN` | that task's changes, from its base to the file now |
| `jonggrang up` / `attach` | set the project up and start the team, or attach to it when it already runs (a stopped team session is restored; first run on a terminal: a team/session wizard; `--setup`, `--default`, `--no-interactive`; `--no-start`: only set up `.jonggrang/`, `.gitignore` and the team flags in jonggrang.yaml) / join the session (with more than one session on a terminal, a session picker first (`--session` skips it; `--remote` lists the host's sessions); `attach --remote <ssh-target>`: on another machine) |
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
| `jonggrang report` | session report: tasks, times, gate failures, commits (`--json`, `--html FILE`) |
| `jonggrang doctor` | candi, CLIs, hooks (project files or passed at launch), database |
| `jonggrang skill` | the playbook agents read first (`skill --list`) |
| `jonggrang e2e …` | `run [SCENARIO…] [--real claude\|pi] [--keep]`, `list`: end-to-end scenarios in throwaway sandboxes; `review tN [--plan] [--here]`: the e2e review lane |
| `jonggrang runtime …` | the embedded candi CLI |

Every command takes `--root DIR`. Without it the project root is `$JG_ROOT`,
else the nearest ancestor with `.jonggrang/`, else the git toplevel, else
the current directory. Most commands take `--json` for machine-readable
output.

`jonggrang <command> --help` is the contract. If this file and `--help`
disagree, trust `--help`.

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
