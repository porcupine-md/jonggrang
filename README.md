# jonggrang

Many coding agents, one checkout. Jonggrang is a multi-agent orchestrator: a
task board, file leases, a link bus and guardrail hooks, all in **one binary**.
The terminal workspace (candi, a rebranded fork of herdr) is built in. Agents
run natively in panes of that workspace. There are **no worktrees** and no
per-agent branches: everyone edits the same tree, and hooks keep them apart.

Claude Code and Pi are wired up today. Codex and opencode are later.

Deeper design: [ARCHITECTURE.md](ARCHITECTURE.md). Milestones: [ROADMAP.md](ROADMAP.md).

## Install

You need Rust (`cargo`) and, to actually run a team, `claude` and `pi` on
`PATH`. There is no separate candi install.

```bash
scripts/install.sh                  # builds --release, installs ~/.local/bin/jonggrang
PREFIX=/usr/local scripts/install.sh
```

`PREFIX` defaults to `~/.local`. The script copies the binary into
`$PREFIX/bin` atomically. Put that directory on `PATH` so agent hooks can call
`jonggrang`. Check with `jonggrang --version` (prints `jonggrang X (candi Y)`)
and `jonggrang doctor` (candi socket, agent CLIs, hooks, database, gitignore).

Every command takes `--root DIR` (else `$JG_ROOT`, else the nearest ancestor
with `.jonggrang/`, else the git toplevel) and most take `--json`.

## Five-minute tour

From a git checkout:

```bash
cd your-project
jonggrang init                  # .jonggrang/, gitignore it, hooks + MCP (claude,pi)
jonggrang doctor
```

`init --agents claude,pi` is the default. State lives in `.jonggrang/state.db`
(git-ignored). Project memory under `.jonggrang/memory/` is the exception: it
is committed with the code.

### Add work

One task:

```bash
jonggrang task add \
  --title "Todo store" \
  --goal "Store class in todo/store.py plus tests" \
  --paths "todo/**,tests/test_store.py" \
  --accept "python3 -m unittest tests.test_store -v"
```

Or a plan (validated as a whole, added in one transaction):

```bash
jonggrang task import examples/todo-demo/plan.yaml
jonggrang task list
jonggrang task get t1
```

A plan is YAML with a `tasks:` list. Each task needs an id (`t1`, or any
`^[A-Za-z0-9][A-Za-z0-9_.-]*$`), and may set `title`, `goal`, `paths` (lease
globs, root-relative, no `..`), `deps`, `agent` (`claude` or `pi`), `role`
(`lead`, `worker` or `reviewer`), `accept` (the gate), `graph` and `preview`.
Unknown fields are errors. Ids already on the board are skipped. See
`examples/todo-demo/plan.yaml`.

The same flags exist on `task add`: `--title` (required), `--goal`, `--paths`
(comma-separated), `--deps`, `--agent`, `--role`, `--accept`, `--id`.

A task is ready when it is queued and every dependency is done. `task list
--status queued` filters the board. Statuses: `queued`, `claimed`, `running`,
`waiting`, `review`, `blocked`, `done`.

### Start the team

```bash
jonggrang up
# another terminal:
jonggrang attach
```

`up` starts a candi session (default name `jonggrang`, or `--session`, or
`$CANDI_SESSION`) if none is listening, then opens a workspace: a lead pane
and worker panes on the left, `jonggrang board` on the right, and a `files`
tab. Defaults: `--lead claude`, `--workers claude,pi` (worker-1, worker-2, …).
`--lead none` skips the lead. `--no-kickoff` does not send the opening
prompts. `--no-files` skips the files tab. `--ask` leaves Claude permission
prompts on; the default is full automation, with jonggrang's hooks still the
guardrail.

`attach` joins the session `up` recorded for this project (or `--session`).

Each agent is told its role and the work loop: claim a task, edit only leased
paths, run the gate, finish. You can watch without the TUI:

```bash
jonggrang watch          # board + reclaim + nudges + message delivery; exits when all done
jonggrang status         # one snapshot; --watch redraws every second
jonggrang events -f      # NDJSON log; --since N skips older events
```

`watch` and `board` share an orchestrator round (default every 2 seconds,
`--interval`). Dead panes and agents silent for 10 minutes have their
claimed work put back on the queue. A waiting agent is never reclaimed for
silence. Idle workers are nudged toward a ready task.

### Board keys

`jonggrang board` stays open after everything is done (a "all done" banner).
`?` opens help.

| Key | Action |
|---|---|
| `j` / `k` | select a task (`g` / `G` first / last) |
| Enter | jump to that worker's pane |
| `d` | diff of the selected task (`jonggrang diff t1`) |
| `f` | open the task's file in the viewer |
| `D` | uncommitted changes |
| `r` | retry a review or blocked task (`task retry`) |
| `b` | block the task and tell its worker |
| `l` | link messages |
| `m` | project memory (Enter shows a node) |
| `q` | quit |

`f` and `D` only work inside the candi session; the board will not take over
its own terminal.

### Files and git

```bash
jonggrang files                 # tree + viewer; inside the session, a files tab
jonggrang files src/lib.rs:40   # scroll to a line
jonggrang files --diffs         # uncommitted changes
jonggrang files --here          # this terminal even inside the session
jonggrang git                   # lazygit-style; a git tab in the session
jonggrang git --here
```

The viewer is read-only: tree (`.` shows hidden files), syntax highlighting,
markdown preview (`m` toggles source), search (`/`, `n` / `N`). Header tabs:
`1` Files, `2` Changes, `3` Git. `?` is help, `q` quits.

The git view is the one part that writes: stage files, hunks and lines, commit,
branches, stash, push, pull and fetch. Destructive actions ask first. Agents
do not use this view to commit; `task done` commits their leased paths.

The candi CLI itself is `jonggrang runtime <args>`, for example
`jonggrang runtime session list` or `jonggrang runtime server stop`.

## How agents are guarded

Hooks are installed by `init` and call `jonggrang hook`. They are the real
boundary, not the prompt.

**Leases.** Claiming a task leases its `paths`. An edit to a path another task
leases is blocked, and the block names the owner. A path nobody leases is
added to the agent's own lease (auto-extend), so unplanned files are still
tracked. Leases drop on done, review, blocked or retry. `jonggrang lease list`
shows who holds what. Symlinks are checked both as written and as the real
target.

**Bash.** Edit and Write are checked before they run. A shell command is
checked after, against `git status`. A write into another task's lease that
the command named is a violation: the agent must undo it by hand. Jonggrang
does not revert it (the holder may have uncommitted work there). Do not
`git checkout`, `git restore` or `git reset` a shared file to "fix" that.

**Gate.** `accept` is a shell command run from the project root when the task
is finished. Pass: the task is done and jonggrang commits **only the paths
that task touched**, as `tN: <title>`, with `Jonggrang-Task` and
`Jonggrang-Agent` trailers. Fail: the task goes to `review` and its leases
are released. Done is also refused while link messages are unread. Context
use is shown on the board but never blocks anything: each agent's harness
compacts on its own. Humans retry with `jonggrang task retry tN`.

**task_wait.** If a worker needs another task's output first, it waits
(`jonggrang task wait --on tN` and/or `--path P`, plus `--reason`) and stops.
The task stays claimed, keeps its leases, and the board wakes the agent when
the dependency is done or the path is free (or if the dependency is blocked,
in review, or reclaimed). A wait that would cycle is refused.

**Other policies.** Managed agents cannot read `.env` or `.env.*`. The lead
role may not edit project files (only `.jonggrang/`). Nobody edits
`.jonggrang/memory/` directly. Stopping is blocked while a claimed or running
task is unfinished, or while messages are unread. A waiting task may stop.

Agents talk with `jonggrang link send <name> <message>` (or their MCP /
`jg_` tools). `link inbox` reads and acknowledges the next batch. `link list`
shows agents, status and current task. Messages are durable until acked:
delivered to an idle pane, injected on the next tool call if the agent is
busy, or shown if it tries to stop.

## Project memory

Decisions, gotchas, conventions and facts live as one markdown file per node
under `.jonggrang/memory/nodes/`. Nodes are append-only: a change is a new
node that supersedes the old one, so two branches never conflict on memory.
`jonggrang memory doctor` reports forks, dangling links and parse errors.

```bash
jonggrang memory search store --path 'todo/**'
jonggrang memory show <id-prefix>
jonggrang memory list
jonggrang memory add --kind gotcha --title "…" --body "…" --about 'todo/**'
```

Kinds: `fact`, `decision`, `convention`, `gotcha`, `module`, `retracted`.
Agents normally pass learnings when they finish a task (`task done
--learnings JSON` or `@file`, at most five). Those nodes are committed in the
same commit as the code. Claiming a task surfaces the memory that overlaps
its paths.

## Useful commands

| Command | What |
|---|---|
| `jonggrang init` | create `.jonggrang/`, hooks, MCP |
| `jonggrang task …` | `import`, `add`, `list`, `get`, `next`, `current`, `done`, `block`, `wait`, `retry` |
| `jonggrang lease list` | who holds which glob |
| `jonggrang diff tN` | that task's changes, from its base to the file now |
| `jonggrang up` / `attach` | start the team / join the session |
| `jonggrang board` / `watch` / `status` | orchestrator, interactive or plain |
| `jonggrang files` / `git` | viewer and git UI |
| `jonggrang link …` | `send`, `inbox`, `list` |
| `jonggrang memory …` | `list`, `show`, `search`, `doctor`, `add` |
| `jonggrang events` | event log |
| `jonggrang doctor` | candi, CLIs, hooks, database |
| `jonggrang skill` | the playbook agents read first (`skill --list`) |
| `jonggrang runtime …` | the embedded candi CLI |

`jonggrang <command> --help` is the contract. If this file and `--help`
disagree, trust `--help`.
