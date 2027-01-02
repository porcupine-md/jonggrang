# jonggrang CLI for agents

The CLI finds the project from `$JG_ROOT` (set in every team pane), so it
works from any cwd. Acting commands use `$JG_AGENT` as "me" (or `--agent NAME`).
Add the global `--json` flag for machine output.

## Read state (always safe)

| Command | Shows |
|---|---|
| `jonggrang status --json` | The board: tasks (status, assignee, waits), agents, leases, deadlocks, recent events |
| `jonggrang task list` / `jonggrang task list --status queued` | Tasks; statuses: queued, claimed, running, waiting, approval (gate passed, awaiting a reviewer), review, blocked, done |
| `jonggrang task get tN` | One task: goal, paths, deps, gate, note (gate output after a failure, the commit once the gate passed) |
| `jonggrang task current` | My current task |
| `jonggrang diff tN` | Everything task tN changed (base → current file) |
| `jonggrang security install [--ref SHA] [--force]` | Fetch the security-audit skill (cloudflare/security-audit-skill) at a pinned commit into `~/.config/jonggrang/skills/security-audit`; `doctor` checks it, node 18+ and git |
| `jonggrang security packet tN` | Security reviewer: build the diff-review packet of tN's commits into `.jonggrang/reviews/tN/` (exit 10: nothing to review, the security lane is approved) |
| `jonggrang security gate tN [--verdicts FILE \| --no-check]` | Security reviewer: check the JSON reply (`review-output.txt`) and approve (0) or reject (1) the security lane; 2/4 (incomplete) tell the lead; 3 asks for the second check |
| `jonggrang security audit [--dry-run]` | Lead: the skill's plan and cost estimate for a full audit (`advise.cjs`, reads only) |
| `jonggrang e2e review tN [--plan] [--here]` | E2e reviewer: build tN's commit, run the e2e scenarios whose `covers:` match its touched paths and approve (0) or reject (1) the e2e lane; `--plan` only lists them |
| `jonggrang lease list` | Which task/agent holds which glob |
| `jonggrang link list` | Agents: role, kind, live status, current task, context use |
| `jonggrang memory search <words> --path <glob>` | Project memory matches (current nodes and their links) |
| `jonggrang memory list --path <glob>` / `jonggrang memory show <id>` | Memory nodes |
| `jonggrang memory doctor` | Forks, dangling links, broken node files |
| `jonggrang events --since N` | Event log as NDJSON (`task.done`, `hook.blocked`, `lease.violation`, …) |
| `jonggrang report` / `jonggrang report --since 2h` / `--all` / `--html report.html` | Session report: per task wall time, gate runs and failures, waits, commit; per agent tasks done and busy time (global `--json` for machine output) |
| `jonggrang doctor` | Hooks, MCP, database, candi health |
| `jonggrang skill [topic]` | This playbook (`jonggrang skill --list`) |

## Act (prefer your tools; these are the same operations)

| Command | Tool equivalent |
|---|---|
| `jonggrang task next` | `task_next` / `jg_task_next` |
| `jonggrang task done [tN] --learnings '[{"kind":"gotcha","title":"…","body":"…","about":["src/x/**"]}]'` (or `--learnings @file.json`); commit lines with `--context … --what … --why … --tradeoff … --caveats …`; `--allow-stray <reason>` finishes despite files changed outside every lease | `task_done` |
| `jonggrang task block "reason"` | `task_block` |
| `jonggrang task wait --on tN --reason "…"` / `--path src/x.rs` | `task_wait` |
| `jonggrang link send worker-2 "message"` | `link_send` |
| `jonggrang link inbox` | `link_inbox` |
| `jonggrang memory add --kind convention --title "…" --body "…" --about "src/**"` | `mem_add` (belongs to your current task) |

## Lead or human only

| Command | Use |
|---|---|
| `jonggrang task add [--id short-name] --title "…" --goal "…" --paths "a/**,b.rs" --deps t1 --accept "cmd" [--agent claude\|pi\|codex\|opencode] [--role worker] [--reviews code,security]` | Add one task (`--reviews`: the review lanes it needs instead of the team's `review:` block) |
| `jonggrang task import .jonggrang/plan.yaml` | Add a whole plan in one validated transaction |
| `jonggrang task retry tN` | Put a review/blocked task back in the queue |
| `jonggrang task cancel tN --reason "…"` | Drop a task that is no longer needed (⊘ cancelled, terminal): leases released, its agent told, queued dependents blocked. Not for done/approval |
| `jonggrang agent hide <agent>` / `agent show <agent>` or `--all` | Park or restore a pane. The agent stays live: same task, leases and messages |
| `jonggrang agent place <agents…\|all> --to tab\|role\|pane [--tab T] [--layout L] [--save]` | Lead: move running agents to a placement now (a tab each, workers/reviewers tabs, or sharing tab T) |
| `jonggrang layout apply` | Move running agents to the tabs their `placement` gives them (after editing it), lay out and order the tabs |
| `jonggrang agent restart <agent>` | Re-spawn a gone agent (stopped, or its pane died) with the same id, name, harness, role and tab; a task it still holds stays its own |
| `jonggrang agent forget <agent>` / `jonggrang agent prune` | Remove gone agents from the team, freeing their names (`prune`: every gone agent not holding a task) |
| `jonggrang agent list` | Agents, with `hidden` on a parked pane |
| `jonggrang pane list` / `read <agent\|pane> [--scrollback]` / `wait <agent\|pane> <text> [--regex]` | Panes and tabs of the team's own space, screen text, wait for output. Only the own workspace: another team's panes are refused, even by id |
| `jonggrang pane send <agent\|pane> <text> [--no-enter]` / `keys <…> ctrl+c` / `run "<command>"` | Type into a pane, send keys, run a command in a new tab. Workers: send / keys only to their own agent pane; `run` is lead only |
| `jonggrang pane prompt <agent> <text>` / `split` / `close [--force]` / `move <pane> <tab>` / `focus` / `tab-create` / `tab-close` / `tab-rename` | Lead (and the human) only. `prompt` works while a launch is pending; closing the lead's pane or the board needs `--force` |
| `jonggrang branch [branch]` / `branch list` / `branch close <branch-or-slug>` (old name: `clone`) | A second team on git branch `<branch>` exactly as given (e.g. `feat/login-page`; an existing branch is checked out; invalid or already checked-out names are refused; a new branch starts from `--base BRANCH`, else `branch: {base: …}` in jonggrang.yaml, else the remote's default branch, never from your current one) in a worktree `<repo>.clones/<slug>` beside the repo (`feat-login-page`): a new workspace `<slug>` in the current session (never a new session; `--session` opts out). `close` pushes the real branch (`--push`), closes only that workspace, then removes the worktree |
| `jonggrang compact on` / `off` / `status [--json]` | Small-screen mode: `on` hides every worker and reviewer (never the lead) and moves the board to its own `board` tab; agents added meanwhile start hidden. `off` undoes only that: agents shown, stopped or re-hidden by hand stay as they are. Both are idempotent |

Don't run `jonggrang up`, `board`, `watch`, `attach`, `files`, `git`, `onboard` or
`runtime` from inside an agent: they are for the human's terminal.
