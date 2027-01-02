# Architecture

Jonggrang lets many coding agents work **in the same checkout at the same
time** without getting in each other's way. Each agent runs natively in a
pane of candi, the terminal workspace built into jonggrang. Jonggrang adds
the board (tasks, leases, gates), the link bus between agents, project memory and
the hooks that enforce all of it. It ships as **one Rust binary**,
`jonggrang`, with candi linked in. A tunnel daemon and a family of SDKs
let programs on other machines, phones and microcontrollers drive a team.

This page is for people working on jonggrang itself. It explains how the
pieces fit together and links to the pages that hold the details.

![System overview. On the host, one jonggrang binary holds candi, the team MCP and hook entry points, the board and orchestrator, the viewer and the tunnel daemon. Harness agents (Claude Code, Pi, Codex and others) run in candi panes; their hooks call jonggrang hook and their tools call jonggrang mcp. Everything shares the project's SQLite ledger in .jonggrang/state.db and the memory files committed in .jonggrang/memory. The board talks to candi over its socket and to the forge through gh or glab. The tunnel daemon serves remote clients over iroh (QUIC with relay fallback) and the lite transport (TCP or WebSocket with Noise); clients are the jonggrang CLI on a laptop, the Rust, TypeScript, Python and C SDKs, embedded boards and outside MCP agents using the operator API.](img/system-overview.svg)

## Contents

- [The big picture](#the-big-picture)
- [Crates](#crates)
- [jg-proto: the contract](#jg-proto-the-contract)
- [jg-core: the ledger](#jg-core-the-ledger)
- [jg-hook: hooks and policies](#jg-hook-hooks-and-policies)
- [jg-link: the link bus](#jg-link-the-link-bus)
- [jg-mcp: the team MCP and the operator MCP](#jg-mcp-the-team-mcp-and-the-operator-mcp)
- [jg-runtime and candi](#jg-runtime-and-candi)
- [jg-view: files, changes, git, issues](#jg-view-files-changes-git-issues)
- [jg-cli: the binary](#jg-cli-the-binary)
- [jg-tunnel: remote access](#jg-tunnel-remote-access)
- [SDKs](#sdks)
- [Testing](#testing)

## The big picture

Jonggrang does not wrap or host agents. An agent is a normal harness CLI
(Claude Code, Pi, Codex, opencode, Gemini and the others in
[Teams: harnesses](teams.md#harnesses)) started in a candi pane with a few
environment variables, launch flags that wire in jonggrang's hooks and MCP
server, and a one-line system prompt that tells it to run `jonggrang skill`.

Every process involved is the same binary in a different role:

| Process | Command | Lifetime | Talks to |
|---|---|---|---|
| candi server | `jonggrang runtime --session S server` | per candi session | panes (ptys), attached clients |
| candi client | `jonggrang attach` | per terminal | the candi server socket |
| board | `jonggrang board` (or `watch`) in a pane | per team | ledger, candi socket, forge CLI |
| hook | `jonggrang hook <event> --agent <kind>` | one tool call | ledger, git, stdin/stdout |
| team MCP | `jonggrang mcp` | per agent session | ledger, stdio JSON-RPC |
| operator MCP | `jonggrang mcp --operator` | per outside client | every project's ledger, candi |
| viewer | `jonggrang files` / `git` / `tab new issues` | per tab | git, `jonggrang --json issues` |
| tunnel daemon | `jonggrang tunnel up` | per host | iroh, lite listener, the above |

Short-lived hook processes share nothing in memory, so the **SQLite ledger**
(`<project>/.jonggrang/state.db`, WAL) is the only shared state of a team.
candi holds the live terminal state; git holds the code; the memory graph
lives in files committed with it.

A team's work goes through a fixed loop:

1. The lead (or a human, or `task import`) adds tasks with leased path
   globs, dependencies and a gate command.
2. A worker calls `task_next`: the ledger claims the oldest ready task and
   leases its paths in one transaction.
3. The worker edits. Before each edit the hook checks the lease and records
   the file's base content; after each Bash command it diffs `git status`.
4. The worker calls `task_done`: the gate runs; on a pass jonggrang commits
   exactly the task's files, with its learnings.
5. The board's orchestrator round reclaims dead workers, wakes waiters,
   delivers messages and nudges idle agents toward the next task.

The user-facing version of this loop is in the [Guide](guide.md); the
enforcement rules are in [How agents are guarded](guards.md).

## Crates

The cargo workspace is `crates/*`; `candi/` is its own cargo workspace,
linked in as a library. The SDKs in other languages live under `sdk/`.

| Crate | Owns |
|---|---|
| `jg-proto` | Shared types and traits (`Ledger`, `Inbox`, `Runtime`, `HookInput`, `HookDecision`, tasks, leases, memory, review), and the colour palette. No I/O. |
| `jg-core` | The SQLite ledger: tasks and their state machine, leases, waits, lease requests, review lanes, changesets, the gate runner and commit, events, agents, usage, project memory. |
| `jg-hook` | The universal hook: the harness registry (`src/harness/`, one module per agent CLI), payload normalisation, the policies, the reply rendering, hook and MCP install. |
| `jg-link` | The link bus: durable agent messages in the ledger. |
| `jg-mcp` | Two MCP servers over stdio: the team server (`task_*`, `lease_*`, `link_*`, `mem_*`, `review_*`, `agent_*`, `pane_*`, `tab_*`) and the operator server (53 tools). |
| `jg-runtime` | The candi socket client, the pure layout planner and agent liveness. |
| `jg-view` | The viewer: file tree, code, markdown, changes, the git view, the issues view. |
| `jg-tunnel` | Remote access: the iroh endpoint, the host daemon, the lite (Noise) listener, pairing, modes, the control socket, the ssh shim, fwd streams. |
| `jg-cli` | The `jonggrang` binary: every command, the board and orchestrator, harness launch, branches, issues, bot, forges, CI reactions, notifications, update, e2e. |
| `jonggrang-sdk` | The Rust client SDK (iroh and lite). Published. |
| `jonggrang-sdk-core` | The transport-independent protocol core, `no_std` + `alloc`. Published with `jonggrang-sdk`, same version. |
| `candi/` | The terminal workspace: a fully rebranded fork of [herdr](https://github.com/herdrdev/herdr) (Apache-2.0, see `candi/NOTICE`). |

Dependencies point one way: `jg-proto` at the bottom; `jg-core`, `jg-link`,
`jg-hook`, `jg-runtime` on it; `jg-mcp` on those; `jg-cli` on everything.
`jg-mcp` must not depend on `jg-cli`, so MCP tools that need CLI logic (the
lead's `agent_add`, `agent_stop`, …) run the binary itself
(`std::env::current_exe()`, `jonggrang agent add … --json`).

## jg-proto: the contract

`crates/jg-proto/src/lib.rs` holds the types and traits every other crate
codes against: `Task`, `NewTask`, `TaskStatus`, `Wait`, `Lease`,
`LeaseCheck`, `AgentInfo`, `Event`, `CommitFields`, `Learning`, `MemNode`,
`GateResult`, `ReviewConfig` and lanes, `Usage`, `HookInput`, `HookEvent`,
`HookDecision`, and the `Ledger`, `Inbox` and `Runtime` traits.
`palette.rs` builds jonggrang's colour palette from candi's theme for the
board and the viewer ([Themes](themes.md)). A change here is a change to
the contract: coordinate before editing it.

## jg-core: the ledger

### State

Everything a team shares is in `<project>/.jonggrang/state.db`. Tables:
`tasks`, `leases`, `bases` (changeset snapshots), `waits`,
`lease_requests`, `review_lanes`, `review_claims`, `cancels`, `agents`,
`agent_state` (see [Agent state](#agent-state)), `events`, `usage`, `usage_cursors`, `mem_nodes` (+ FTS5 `mem_fts`) and
`meta` (cursors, pending kickoffs and wake-ups, hidden agents, workspace of
each agent). `.jonggrang/` is git-ignored in the project except
`.jonggrang/memory/`. The event log (`jonggrang events`, NDJSON) is the
history every report, notification and board update is built from.
Every `task.*`, `review.*`, `agent.*` and `lease.*` event carries
`data.delta`: the state the write that logged it left behind, so a watcher
need not re-read the board. `delta.task` is the event's task (`id, title,
status, assignee, role, paths, deps, updated_at`, or `null` once it is
gone), `delta.leases` that task's leases (`glob, holder, acquired_at`) and
`delta.agent` the event's agent (`id, name, role, kind, status, pane_id,
context_used, last_seen`) when it is registered. `jonggrang events`
(NDJSON) and the operator's event tools include it; the board's event log
and other human text leave it out. The gate log of a failed
gate is `.jonggrang/gates/<task>-<n>.log` (the newest has the highest `n`).

### Identity

`jonggrang up` starts each agent with `JG_ROOT` (the project root),
`JG_AGENT` (its stable id, `a1`, `a2`, …), `JG_ROLE` (`lead`, `worker` or
`reviewer`) and `JG_KIND` (its harness); candi adds `CANDI_PANE_ID`. The
`agents` table is keyed by the id: the display name (`worker-1`) is
editable, former names stay as aliases, and assignees, lease holders, waits
and messages store the id, so a rename touches one row. Every place that
takes an agent accepts an id, a name or a former name
(`Ledger::resolve_agent`). The commit trailer `Jonggrang-Agent` carries the
name at commit time.

The role is never taken from the environment: `jg-cli/src/identity.rs`
resolves the agent from the nearest ancestor process that runs as an agent
and reads its role from the ledger, so an agent cannot become another one
by setting variables. The hooks refuse commands that try
([Who runs a command](guards.md#who-runs-a-command)).

### Tasks

A task has an `id`, `title`, `goal`, `paths` (lease globs), `deps`, a gate
(`accept`), an optional `role`, `agent` (harness) and `profile`, and
optional `graph` and `preview` fields. Plans (`jonggrang task import
plan.yaml`) are validated as a whole and added in one transaction
(`Ledger::add_tasks`): unique ids, known deps, no cycles, root-relative
globs. An invalid plan adds nothing.

```
queued ──next──▶ claimed ──first edit──▶ running ──done──▶ gate ✅ ──▶ done
   ▲                                      ▲   │             │ (reviewer on the team)
   │                        wake / edit ──┘   ▼ task_wait   └──▶ approval ──approve──▶ done
   │                                       waiting          gate ❌ ──▶ review
   └────────────── retry ◀── blocked ◀─────────┘   lead: cancel ──▶ cancelled
```

A task is **ready** when it is `queued` and every dependency is `done`.
`next` picks the oldest ready task the agent may take (role and harness
match) whose globs do not overlap another task's lease, then claims it and
leases its paths in one transaction. Everyone works on one branch, so there
is no merge step.

- **Waiting** (`jg-core/src/wait.rs`): `task_wait {on, path, reason}` makes
  the task `waiting`; it keeps its leases. The condition is a row in
  `waits`. A wait that would close a cycle in the wait graph is refused and
  names the cycle. The orchestrator round wakes the task when the
  condition holds, or at once on bad news (target blocked, reclaimed or
  gone), and prompts the agent with `▶ resume tN: …`, the memory the target
  recorded and the files it touched. A cycle that appears anyway shows a
  deadlock banner, wakes the newest waiter and tells the lead.
- **Split, handoff, notes** (`handoff.rs`, `task.rs`): `task_split` keeps
  what the assignee finishes and queues the rest; `task_handoff` puts the
  task back with a note and releases its leases (a queued task never holds
  one; uncommitted touched files are parked); `task_note` stores a checkpoint for the next
  holder.
- **Cancel** (`cancel.rs`): lead only; `cancelled` is terminal and blocks
  dependents.
- **Review** (`review.rs`): while the team has a live reviewer, a task whose
  gate passed is committed and waits in `approval` until every review lane
  it needs (`code`, `security`, `e2e`, …) is approved; a rejection sends it
  back to its assignee. See [Review](guards.md#review) and
  [Review lanes](guards.md#review-lanes).
- **Size hints** (`tasksize.rs`) warn when a new task looks too big for one
  context.

Context use is reported, never enforced: heartbeats carry `context_used`,
the board colours it, and compaction belongs to each harness
([How context use is measured](teams.md#how-context-use-is-measured)).

### Leases instead of worktrees

A task's `paths` are leased when it is claimed. The lease guard blocks an
edit of a path leased by another task; an edit of a free path extends the
editor's own lease, so unplanned files are still tracked. Leases end on
`done`, `review`, `blocked`, `cancelled` or `retry`; leases of a task that
leaves for `review` or `blocked` with touched files are parked
(`leases_park.rs`, [Parked leases](guards.md#parked-leases)). A holder can be
asked to release a path (`lease_request`, `leasereq.rs`).

Overlap is decided by `jg-core/src/glob.rs`: globs are compared segment by
segment and the check is conservative (it never says "no overlap" for globs
that do overlap). Symlinks are resolved, and a multi-file edit (Codex
`apply_patch`) is checked path by path before anything is leased.

### Changesets and the gate

Before a task's first edit of a path, the `change-capture` policy stores
the file's content (or "absent") as that task's base. `jonggrang diff tN`
diffs each base against the current file.

`task_done` runs the gate (`accept`, from the project root) and, when it
passes, commits only the task's paths (`git commit -- <paths>`), plus
unrecorded changes under its own globs (`gate::changed_paths`) and the
`Cargo.lock` of a changed `Cargo.toml`. Files changed outside every lease
make `task_done` refuse ([Files changed outside the lease](guards.md#files-changed-outside-the-lease)).
The commit message carries the task's goal, the `Context:` / `What:` /
`Why:` / `Tradeoff:` / `Caveats:` lines and the `Jonggrang-Task`,
`Jonggrang-Agent` and `Co-authored-by` trailers. Commits are serialised by
`flock` on `.jonggrang/commit.lock`, and git calls retry while another
process holds `.git/index.lock`.

A gate that fails in the shared tree runs again in an isolated `git
worktree` at HEAD with the task's own files copied in
(`gate/isolate.rs`, `gate/rerun.rs`), so another agent's half-done work
cannot fail it ([Isolated re-run](guards.md#isolated-re-run)).

### Project memory

What agents learn is a graph of markdown files, one node per file, in
`.jonggrang/memory/nodes/<ULID>.md`, committed in the same commit as the
task's code (`memory.rs`). Nodes are append-only: a revision is a new node
that supersedes the old one, so two branches never conflict on memory, and
`jonggrang memory doctor` reports forks. `task_next` shows the nodes whose
`about` globs overlap the task's leases. The search index (`mem_nodes`,
FTS5) is derived and rebuilt when the files change. Details:
[Memory](memory.md).

### Usage

The hook reads token and cost use from each harness's own session file
(`jg-hook/src/usage.rs`) and the ledger keeps totals per agent and task
(`usage.rs`), shown by the board and `jonggrang report`.

## jg-hook: hooks and policies

Every harness calls one entry point, `jonggrang hook <event> --agent
<kind>`, with its native JSON on stdin; the reply is in its native format.
Universal events are `pre_tool`, `post_tool`, `prompt_submit`, `stop` and
`session_start`; `notification` (Claude Code's `Notification` hook) only
records [agent state](#agent-state).

```
native payload ──normalize──▶ HookInput ──decide (policies)──▶ HookDecision ──render──▶ native reply
            (harness module)                (decide.rs)                     (harness module)
```

- **Harness registry** (`src/harness/`, one module per CLI): each exports a
  `Spec` with its tools (`mcp__jonggrang__*` or Pi's `jg_*`), launch args,
  trust args, `normalize`, `render`, `install` and the strategies that bring
  hooks and the MCP server to the agent at launch (launch flags, an env
  variable pointing at a config dir, or project files). Launch files live
  in `~/.config/jonggrang/harness/<kind>/<bin-hash>/`, never in the user's
  own harness config; only a harness that takes neither flags nor env gets
  project files. `jonggrang harness list` shows each harness's status and
  where its wiring lives. A new harness is one module plus its
  assets and tests ([Teams: harnesses](teams.md#harnesses)).
- **Policies** (`decide.rs`, first block wins). For every session:
  sensitive files (`.env`, never readable by a managed agent), secret
  commands (environment dumps, reading secret files through Bash), the
  jonggrang credential stores (`protected.rs`: the bot's forge tokens, the
  local MCP registry), commit convention, local MCP calls
  (`localmcp.rs`), output sanitising. For managed agents (`JG_AGENT` set):
  identity guard, no `git worktree add`, candi scope, the lead may not edit
  (agent-first), memory guard, lease guard, change capture, bash guard
  (`bashwatch.rs`: `git status` snapshots before and after each Bash
  command), the security review guard (`review_guard.rs`), the large-read
  hint, inbox injection, the stop gate, session start (register,
  orientation, current task, memory) and heartbeats.
- Non-security policies fail open on internal errors (a note goes to
  stderr), so a hook bug never stalls an agent.

### Agent state

Every hook of a managed agent also records that agent's state: one row per
agent in the `agent_state` table (`state`, `since`, `detail: {text,
kind, tool, target, options[{key, label}], options_source, dialog,
answer_keys[]}`), and an `agent.state` event (`state`, `from`, `since`,
`detail`) on each change, pushed like every other event. The payload is
turned into a signal in `src/harness/state.rs` and folded in
`jg_core::agentstate`; an unchanged state costs one read and no write, and
an error there never fails the hook.

| State | When |
|---|---|
| `working` | a prompt or tool call is in flight (`pre_tool`, `post_tool`, `prompt_submit`); this also answers a pending question |
| `needs_input` | the harness waits for a human: a Claude Code permission prompt (`detail.tool`/`target` from the last `pre_tool`, kept in the `agent_tool` table; `detail.options` read from the pane by the board, fallback `1`/`2`/`3`), a startup dialog the board finds on the pane (`kind` `trust_folder`), an MCP elicitation, "waiting for your input" after a turn that never reached Stop (interrupted), or a turn whose last assistant line ends with `?` (Claude Code and Codex send `last_assistant_message` on Stop) |
| `idle` | the session started, or a turn ended with no pending question |
| `blocked` | a turn ended and the agent's latest task is blocked (`detail.text`: the block note) |
| `failed` | the agent's process is gone (`status` `gone`) while it still holds a task (derived on read), or a caller recorded a non-zero exit (`mark_agent_failed`) |

`detail.text` is redacted with the secrets filter and capped at 600
characters. Claude Code's "waiting for your input" also fires a minute
after a normal Stop: it keeps `idle`/`blocked`. Codex has no approval or
notification hook, so a Codex approval shows only on its pane;
`harness::state::screen_options` reads the options (`{key, label}` per
row of a numbered menu, `y`/`n` from a `(y/n)` hint) from pane text, and
`screen_dialog` the startup dialogs; the board's pane scan
(`board/panescan.rs`) applies them ([Agents](agents.md#what-an-agent-waits-on-needs_input)). A stale
`Notification` hook run by an older binary prints "unknown event" on stderr
and exits 0.

The user-facing rules and the block messages are in
[How agents are guarded](guards.md) and [Security](security.md); the full
threat analysis is the [Threat model](threat-model.md).

## jg-link: the link bus

Agent messages are rows in the ledger: `link_send(to, body)` stores one
(`to = "*"` stores one copy per agent), `link_inbox` reads and acknowledges.
Messages stay unread until read. Delivery has three paths: an idle agent
gets the batch as a prompt from the board's round (through candi); a busy
agent gets it as extra context on its next tool call (`inbox-inject`); an
agent trying to stop is held by the stop gate until it reads them. Unread
messages also refuse `task_done`. Batches read
`[Link: N message(s) received]` then `From "name":` blocks. Team changes
(joins, leaves, renames) are broadcast from `jonggrang`.

## jg-mcp: the team MCP and the operator MCP

`crates/jg-mcp` is a hand-rolled MCP server: one JSON-RPC 2.0 message per
line on stdio. Tool failures come back as `isError: true` results so the
model sees them.

**Team server** (`jonggrang mcp`, one per agent session): the tools a team
member uses: `task_*` (next, current, done, wait, block, split, handoff,
note, get, list; lead: add, cancel), `lease_*`, `link_*`, `mem_*`,
`review_*` (reviewers), `heartbeat`, and for the lead `agent_*` and the
candi control tools `pane_*` / `tab_*`, which are scoped to the team's own
candi space (`tools_pane.rs`). Pi gets the same tools as `jg_*` from its
extension. `jonggrang skill tools` renders the list from the server's own
definitions. Each server records the binary it runs; the board marks an
agent stale when that binary is replaced (`jg-cli/src/restale.rs`,
[After a reinstall](teams.md#after-a-reinstall)).

**Operator server** (`jonggrang mcp --operator`, `operator*.rs`): 53 tools
for an **outside** agent that drives jonggrang and candi the way the user
does: projects and sessions, starting and stopping teams, the lead's
planning tools, boards, reviews, diffs and files, candi workspaces, tabs
and panes, and `events_wait` (a long-poll over the ledger and candi). It
runs in a mode (`read-only`, `control` where risky calls need the user's
confirm in candi, or `full`), sees only the projects in scope, and logs
every call. The tool table in `operator_spec.rs` is the source of the
generated [API reference](api.md) and
[docs/api/jonggrang-api.json](api/jonggrang-api.json); a test fails when
they drift. Behaviour: [Operator MCP](operator-mcp.md).

## jg-runtime and candi

### candi

candi is the terminal workspace: a server holds sessions, workspaces
("spaces"), tabs and panes with real ptys; clients attach to it. It is a
fork of herdr 0.9.5, rebranded so it never collides with an installed
herdr (config `~/.config/candi`, socket `candi.sock`, env `CANDI_*`, no
update checks) and linked into `jonggrang` as a library:

- `jonggrang runtime <candi args…>` is the candi CLI; it and `--version`
  are routed on argv before clap, so no candi code runs on other paths such
  as `jonggrang hook`. candi re-executes itself as `<jonggrang> runtime …`.
- `jonggrang up` starts the session's server when none is listening, builds
  the team's space (`jonggrang:<project>`) from the team file, and records
  it in `.jonggrang/runtime.json`. `jonggrang attach` attaches a terminal.
  Sessions, spaces and moving a team between sessions: [Sessions](sessions.md).
- Several teams share one session, one space each; candi agent names are
  unique per space, and jonggrang reaches agents by pane id (`w1:p2`).
- **Graphics**: pane apps can draw images with the kitty graphics protocol.
  Each attaching client probes its own terminal (a kitty `a=q` query, then
  DA1; environment variables as a fallback, `graphics_detect.rs`) and gets
  graphics only when its terminal is `kitty`-capable
  ([Images in panes](images.md)).
- **Remote attach**: `jonggrang attach --remote <target>` runs candi's thin
  client against a host over SSH, or over the tunnel through
  `jonggrang tunnel ssh-shim` ([Remote teams](remote.md)).
- jonggrang-specific UI in candi (the agent pane menu, hidden agents,
  operator confirm prompts, the "New tab" chooser, Sessions…) runs the
  `jonggrang` binary; candi stores no jonggrang state.

### jg-runtime

`crates/jg-runtime` is the typed client for candi's socket API
(newline-delimited JSON over a Unix socket, one connection per call). It
never reads `HERDR_*` variables, so a herdr pane cannot redirect it.
`layout.rs` is a pure planner: `plan(preset, n, board)` returns the splits
`up` and `jonggrang layout` apply. `live.rs` turns candi's agent states into
liveness (idle, working, gone) for the board. Every program-facing method
is listed in [Agent control](agent-control.md#candi-socket-api).

## jg-view: files, changes, git, issues

`jonggrang files` is a ratatui viewer built into the binary
([Files and git](files-and-git.md)): a gitignore-aware tree with git
status marks, a code view with syntax highlighting and change markers, a
markdown preview, a `Changes` view (working tree vs HEAD), a lazygit-style
`Git` view (the one part that writes: stage files, hunks and lines, commit,
branches, stash, push and pull) and an `Issues` view. The viewer never
calls gh or glab: the issues view runs `jonggrang --json issues …` on a
thread and reads typed replies. State is in `app::App` and `draw::draw` is
pure, so views are snapshot-tested with ratatui's `TestBackend`.

## jg-cli: the binary

`crates/jg-cli` wires everything into the `jonggrang` command
([Commands](commands.md); `jonggrang <command> --help` is the contract).

### Setup and teams

- **Onboarding** (`onboard/`, `wizard.rs`, `globalsetup.rs`): the guided
  setup that writes the global team file
  `~/.config/jonggrang/jonggrang.yaml` ([Onboarding](onboarding.md)).
- **Team file** (`team.rs`, `team/`): `jonggrang.yaml`: tabs, agents,
  placement, autoscale, watchdog, review lanes, automations, CI, forge,
  notifications ([Teams](teams.md)).
- **Project set-up** (`setup.rs`): `up` creates `.jonggrang/` and the team
  file on first use. Hooks reach agents at launch
  (`orchestrate::agent_launch`: permission args, trust args, harness launch
  args, the skill prompt, the env scrub that removes secret-looking
  variables from the pane environment).
- **`up` / `down`** (`orchestrate.rs`): build or close the team's space,
  spawn agents with their kickoff, lay out tabs (`placement.rs`,
  `relayout.rs`, `compact.rs`). Agents are tracked by pane id.
- **Agents** (`agentcmd.rs`): `jonggrang agent add|stop|restart|forget|
  prune|hide|show|place|rename`, also the lead's `agent_*` tools.
- **Skill** (`skill.rs`, `assets/skill/`): the agents' playbook lives only
  in the binary (`include_str!`); tests fail when a tool, a CLI command or a
  quoted block message drifts from the code.

### The board and the orchestrator

`jonggrang board` (TUI, `tui.rs`) and `jonggrang watch` (plain text) run the
same round (`engine.rs`) every couple of seconds:

1. read live agent states from candi;
2. reclaim tasks whose assignee's pane is gone or that has been silent too
   long (never a waiting task);
3. wake waiting tasks and break wait deadlocks;
4. send the lead one batched `[jonggrang] board update`;
5. send pending kickoffs and wake-up prompts; deliver link messages to idle
   agents;
6. nudge each idle worker toward a task `task_next` would hand it;
7. prompt idle reviewers with an unclaimed review (`reviewflow.rs`);
8. autoscale (`autoscale.rs`), the watchdog for stuck agents
   (`watchdog.rs`), stale binaries (`restale.rs`), automations
   (`automate.rs`), CI reactions (`ci.rs`), notifications (`notify.rs`).

Every step that prompts an agent records an event only after candi
accepted the prompt, and cursors advance by compare-and-set, so several
boards (or a restarted one) never send twice.

### Branches, issues, forges, CI and the bot

- **Branches** (`clone.rs`): `jonggrang branch <name>` runs an isolated
  team on its own branch in a worktree beside the repository
  (`<repo>.clones/<slug>`), with its own ledger and candi space
  ([Branches](branches.md)). This is the only place jonggrang uses a
  worktree.
- **Forges** (`forge.rs`, `forge/`): GitHub through `gh` or GitLab through
  `glab`, picked from the team file or the `origin` remote
  ([Forges](forges.md)). Every forge feature goes through the `Forge` type.
- **Issues** (`issues.rs`, `issues/`, `github.rs`): list and show issues,
  `pickup N` starts a branch team whose lead plans the issue, `pr N` pushes
  and opens a pull request when its tasks are done (it never merges);
  `task import` turns issues into tasks ([Issues](issues.md),
  [GitHub issues](github.md)).
- **CI reactions** (`ci.rs`, `ci/`): the board watches CI runs of pushed
  commits and turns a failed job into a fix task ([CI](ci.md)).
- **Bot** (`bot.rs`, `bot/`): `jonggrang bot run` polls the forge as its own
  account, takes commands from issue assignments and `@mentions` by users
  with write access, and runs them with its own credentials, which no agent
  can read ([Bot](bot.md)).

### Other commands

- **Notifications** (`notify.rs`): board events become a candi toast with a
  sound and an OS notification, deduplicated and batched
  ([Notifications](notifications.md)).
- **Review lanes**: `security.rs` (the pinned security-audit skill) and
  `e2elane.rs` (`jonggrang e2e review`).
- **Sessions and projects** (`session.rs`, `projects.rs`): moving a team to
  another session, the recent-projects list.
- **Remote** (`remote.rs`, `localmcp.rs`): `attach --remote`, saved
  machines, and local MCP servers for remote teams
  ([Local MCP](local-mcp.md)).
- **Update** (`update.rs`): `jonggrang update` replaces the binary with a
  checksum-verified GitHub release ([Update](update.md),
  [Release](release.md)).
- **Doctor and report** (`doctor.rs`, `report.rs`): machine checks, and a
  session report from the event log.
- **e2e** (`e2e.rs`, `e2e/`): the end-to-end runner (see [Testing](#testing)).

## jg-tunnel: remote access

`jonggrang tunnel` gives other machines, phones, SDK clients and embedded
devices access to a host's teams with no sshd, no open port and no public
address ([Tunnel](tunnel.md)). The client-facing wire is
[Client protocol 1](protocol.md).

![Client architecture: a client SDK or an embedded device reaches the host's tunnel daemon over iroh or the lite transport; the daemon checks the device allowlist and mode, then runs one operator MCP server per operator stream and jonggrang attach per term stream.](img/architecture.svg)

- **Transports**: **iroh** (`lib.rs`): QUIC between two ed25519 keys, hole
  punching, relay fallback that sees only ciphertext; one endpoint per host
  and per client device, one ALPN per stream kind. **Lite** (`lite.rs`,
  `tunnel up --lite`, port 7394): plain TCP or WebSocket on a LAN or VPN
  with a `Noise_IK` handshake on the same device key, for devices that
  cannot run iroh; it carries the operator, pair, term and pane streams
  (the same handlers as iroh: `serve_operator`, `serve_term`, `serve_pane`).
- **Pairing** (`daemon.rs`): `tunnel pair` prints a ticket (`jgt1…`) and a
  one-time code; the device sends the code, a human approves it (in the
  terminal or in candi), and its id is added to `devices.json` with a mode
  and an optional expiry. `tunnel join` is the client side.
- **Modes** (`mode.rs`): `read-only`, `control`, `full` decide which stream
  kinds a device may open and which operator tools it gets; `revoke` and
  `mode` close the device's open connections at once.
- **Stream kinds** (`proto.rs`, each its own ALPN, header `JGT\x01`):
  `operator` (an operator MCP server per stream), `term` (`jonggrang attach`
  in a pty, `term.rs`), `pair`, and the internal `candi`, `exec`, `fwd`
  (reverse unix sockets for local MCP, `fwd.rs`) and `ssh` (to the host's
  sshd, for `tunnel connect --ssh`).
- **Files and control** (`store.rs`, `ctl.rs`, `keys.rs`): the `tunnel/` dir
  in jonggrang's config dir holds `host.key`, `device.key`,
  `devices.json`, `machines.json` and `tunnel.log`; the daemon's control
  socket answers `status`, `pair`, `reload` and `stop`.
- **Client side**: `ssh-shim` (`client.rs`) is the ssh-compatible program
  candi's remote attach runs over iroh; `tunnel connect --operator` pipes
  stdio MCP to a remote operator server. The CLI half (service install,
  approvals, `~/.ssh/jonggrang.conf`) is `jg-cli/src/tunnel.rs`.
  Access-granting commands refuse to run as an agent.
- **Peers** (`jonggrang peer`): two-way server-to-server links on a `peer`
  stream kind, reusing these keys, transports and pairing: `name@peer`
  messages with store and forward, delegated tasks and `status --peers`
  ([Peers](peers.md)).

## SDKs

Programs reach a host through the tunnel daemon and speak client protocol
1: pairing, the operator API and the terminal stream
([SDKs](sdk.md), [Build a client](build-a-client.md)).

![SDK family: over iroh the Rust jonggrang-sdk (also on Linux RISC-V and ARM) and the ESP32 firmware; over lite the TypeScript, Python and C SDKs and the Rust SDK's lite client; jonggrang-sdk-core holds the shared protocol types.](img/sdk-family.svg)

| SDK | Where | Transports | How it reaches a host |
|---|---|---|---|
| `jonggrang-sdk` | `crates/jonggrang-sdk` | iroh, lite | `Client::pair` by ticket or `pair_lite`, then operator calls and the terminal |
| `jonggrang-sdk-core` | `crates/jonggrang-sdk-core` | lite (sans-I/O) | `no_std` frames, modes, pairing, the Noise handshake; the caller moves the bytes |
| C | `sdk/c` | lite | C99 for ESP32 (ESP-IDF, Arduino), POSIX and small MCUs; `jg_op_<tool>` per tool |
| TypeScript | `sdk/ts` | lite (WebSocket, TCP) | browsers, Node, Bun, Deno |
| Python | `sdk/python` | lite (TCP, WebSocket) | asyncio and sync clients |
| ESP32 firmware | `sdk/esp32-iroh` | iroh | `jonggrang-sdk` with pure-Rust TLS on std ESP-IDF |

The typed operator methods of every SDK are generated from
[docs/api/jonggrang-api.json](api/jonggrang-api.json), which the operator
server itself produces, so the SDKs cover every tool and a test fails when
one is missing.

## Testing

- **Unit and integration tests**: `cargo test --workspace`; candi's own
  with `cd candi && cargo test --lib`. Tests that need candi use a fake
  socket server (`jg-cli/src/fakecandi.rs`) with responses captured from a
  real session (`jg-runtime/src/fixtures.rs`); harness payloads are
  recorded fakes (`crates/jg-hook/tests/fakes/`); the viewer and board are
  snapshot-tested.
- **End to end**: `jonggrang e2e run` runs the scenarios in `e2e/*.yaml`,
  each in a throwaway sandbox with its own candi session, real panes, real
  MCP servers, real gates and commits, fake harnesses by default and real
  ones with `--real` ([E2e](e2e.md)).
- **Tunnel and SDKs**: the jg-tunnel tests run in-process daemons with
  relays off; each SDK has its own tests against a host
  ([SDKs: tests](sdk.md#tests)).
- **Validation**: the end-to-end red-team of the guards is recorded in the
  [Threat model](threat-model.md#red-team-results).
