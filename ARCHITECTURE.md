# Jonggrang v2 — Architecture

> candi (runtime, our rebranded fork of herdr) + luvus (work sharing) + jonggrang v1 (guardrails) + pi-link (agent chat).
> No worktrees. One Rust binary.

## What it is

Jonggrang v2 lets many coding agents (Claude Code and Pi first; Codex and
opencode later) work **in the same checkout at the same time** without stepping
on each other, talk to each other across terminals, and prove that their task
is really finished before it counts as done.

It does not wrap or host agents. Every agent runs natively in a candi pane.
Jonggrang owns four things:

1. **The board**: tasks, dependencies, who is doing what.
2. **Leases**: which task may touch which files. Enforced by hooks.
3. **The link bus**: durable messages between agents.
4. **Policy**: the v1 guardrail hooks, ported to one binary.

## Layers

```
                ┌──────────── Surfaces ─────────────┐
                │ CLI (now) │ TUI in candi (later)  │
                └──────────────┬────────────────────┘
                          jonggrang (one binary)
   ┌──────────┬──────────┬───────────┬───────────┬──────────┐
   │ jg-core  │ jg-core  │ jg-link   │ jg-core   │ jg-hook  │
   │ ledger   │ leases   │ inbox     │ changeset │ policy   │
   └──────────┴──────────┴───────────┴───────────┴──────────┘
        │ jg-runtime (candi socket)    │ jg-mcp (stdio MCP)
        ▼                              ▼
   candi panes:  [lead: claude]  [worker-1: claude]  [worker-2: pi]
        │ each agent's hooks call `jonggrang hook <event> --agent <kind>`
```

| Crate | Owns |
|---|---|
| `jg-proto` | Shared types and traits. The contract every other crate codes against. |
| `jg-core` | SQLite ledger: tasks, state machine, `next`, leases, heartbeats, changeset snapshots, events, agent registry, gate runner, diffs. |
| `jg-link` | Link bus: send, inbox, ack, batch formatting (pi-link compatible wording). |
| `jg-hook` | Normalises Claude/Pi hook payloads into one `HookInput`, runs policies, renders the decision back in each agent's format. Installers for Claude and Pi. |
| `jg-runtime` | Typed client for the candi socket API (NDJSON over a Unix socket). |
| `jg-mcp` | MCP server over stdio: `task_*`, `lease_*`, `link_*`, `mem_*` tools for agents. |
| `jg-cli` | The `jonggrang` binary. Wires everything. |
| `candi/` | The runtime: our fork of [herdr](https://github.com/herdrdev/herdr) (Apache-2.0, see `candi/NOTICE`), fully rebranded so it never collides with an installed herdr: binary `candi`, config `~/.config/candi`, sockets `candi.sock`, env `CANDI_*`, update checks disabled. Wire API identical to herdr 0.9.5. |

## State

Everything lives in `<project>/.jonggrang/state.db` (SQLite, WAL). Hooks run as
short-lived processes, so the database is the only shared memory. `.jonggrang/`
is git-ignored in the target project, except `.jonggrang/memory/` (see
"Project memory"): `init` writes `/.jonggrang/*` + `!/.jonggrang/memory/`
and migrates an old `.jonggrang/` line.

## Identity

`jonggrang up` starts each agent in a candi pane with:

| Env | Meaning |
|---|---|
| `JG_ROOT` | Project root (where `.jonggrang/` lives). |
| `JG_AGENT` | Agent name, unique per project, e.g. `worker-1`. Group form `name@group` is allowed. |
| `JG_ROLE` | `lead`, `worker` or `reviewer`. |
| `JG_KIND` | `claude` or `pi`. |
| `CANDI_PANE_ID` | Set by candi. |

Hooks and the MCP server read these. An agent's **current task** is the task in
state `claimed`/`running` whose assignee is `JG_AGENT`.

## Task

```yaml
id: t3
title: POST /todos
role: worker            # lead (may not edit files), worker, reviewer
goal: "Endpoint POST /todos with validation"
paths: ["src/todos/**", "test/todos/**"]   # lease globs
deps: [t1]
agent: claude           # optional routing: claude | pi
graph:                  # optional, from OPT_GRAPH_PROTOCOL
  nodes: [createTodo, validateTodo, TodoRepo.insert]
  edges: ["createTodo -> validateTodo", "createTodo -> TodoRepo.insert"]
accept: "npm test -- todos"                # the gate
preview: { browser: "/todos", design: "designs/todo.pen" }
```

Lifecycle (from luvus, minus merging):

```
queued ──next──▶ claimed ──first edit──▶ running ──done──▶ gate ✅ ──▶ done
   ▲                                           │             gate ❌ ──▶ review
   └────────────── retry ◀── blocked ◀─────────┘ (lease conflict / human)
```

A task is **ready** when it is `queued` and every dependency is `done`.
`next` picks the oldest ready task the agent may take (role and `agent` match)
whose path globs do not overlap a lease held by another task, then claims it
and acquires its leases **in one transaction**.

Plans (`jonggrang task import plan.yaml`) are validated as a whole and added
in one transaction (`Ledger::add_tasks`): ids unique within the plan,
dependencies in the plan (forward references are fine) or on the board, no
cycles (the cycle is named). An invalid plan adds nothing. Ids already on the
board are skipped and reported as such. Unknown fields are errors. Every task
must have an id matching `^[A-Za-z0-9][A-Za-z0-9_.-]*$`, `agent` in
{claude, pi}, and root-relative path globs (no leading `/`, no `..`).

`done` is refused when:
- the gate (`accept`) fails, or
- the agent's last reported context use is above 0.85 (compact first). For
  Claude this is estimated from the transcript: the last assistant
  `message.usage` over the model's window: 1,000,000 when `message.model`
  contains `[1m]` or usage already exceeds 200k, else 200,000;
  `JG_CONTEXT_WINDOW` (tokens) overrides; or
- the agent has unread link messages (checked after the caller is confirmed
  as the assignee, so a refused non-assignee keeps its inbox).

## Leases instead of worktrees

1. A task's `paths` are leased when it is claimed.
2. The `lease-guard` policy runs before every Edit/Write. Editing a path leased
   by another task is blocked with a message that names the owner and tells the
   agent to `link_send` them or request the lease.
3. Editing a path that no task leases is allowed only if the agent's own task
   can extend its lease to it without conflict (auto-extend), so unplanned
   files are still tracked.
4. Leases are released on `done`, `review`, `blocked` or `retry`.
5. Symlinks: lease-guard and agent-first check both the path as given and
   the file a write really lands in (symlink chains and dangling links are
   followed; for a new file the existing directory prefix is canonicalized).
   Either one being leased by another task (or, for the lead, outside
   `.jonggrang/`) blocks the edit. Change-capture records the real target.

### Bash writes (`bash-guard`)

Edit/Write are checked *before* they happen. A Bash command can write
anywhere, so it is checked *after* the fact, for managed agents only:

- `pre_tool` (Bash) stores a `git status --porcelain -z --untracked-files=all`
  snapshot (status, size, mtime per path) in
  `.jonggrang/bash/<agent>.<tool_use_id>.json`.
- `post_tool` (Bash) takes a second snapshot; every path that is new in the
  list or whose status/size/mtime changed counts as changed by the command.
  - In the agent's own lease, or free: captured like an Edit. The base is the
    `HEAD` content (`git show HEAD:<path>`, absent if untracked), since the
    pre-command content was not saved; free paths are added to the lease.
  - In another task's lease **and named by the command** (path, file name, or
    a parent directory such as `src/b`): the post_tool hook blocks with a
    reason telling the agent it modified files leased by `tX`/holder and must
    restore them, and a `lease.violation` event is emitted. Jonggrang does not
    revert anything itself (the holder may have uncommitted work there).
  - In another task's lease but **not** named by the command: most likely the
    holder edited it concurrently (one checkout, many agents), so only a
    `lease.suspect` event is emitted.

Limits, honestly: only git-visible changes are seen (git-ignored files are
invisible); paths that became clean again (equal to `HEAD`) are not
reported; a write the command makes through a script without naming the path
is attributed only via `lease.suspect`; a free path another agent's Bash
changes at the same moment may be claimed by whichever post_tool runs first;
the check needs a git work tree.

## Changesets without worktrees

Before the first Edit/Write of a path by a task, the `change-capture` policy
stores the file's current content (or "absent") as that task's base for that
path. `jonggrang diff <task>` is the diff from each base to the current file
(new files `--- /dev/null`, deleted files `+++ /dev/null`; a new or deleted
empty file is listed as `new file <path> (empty)` / `deleted file <path>
(empty)`).
`done` commits only the task's touched paths: `git commit -- <paths>`.

Commits are serialised per project with an exclusive `flock` on
`.jonggrang/commit.lock`, and every index-writing git call retries for up to
10 s while another git process holds `.git/index.lock`. If the commit still
fails, the task's paths are unstaged again (`git reset -- <paths>`), a
`task.commit_failed` event is emitted, and the task stays claimed/running
with its leases: run `done` again (the gate runs again).

Full test suites run at a **barrier**: when no lease is held.

## Link bus

- `link_send(to, body)`, `link_inbox()`, `link_list()` via MCP and CLI.
  CLI: `jonggrang link send <to> <message...> [--agent NAME]`; `--agent` may
  come anywhere, put `--` before a message that starts with `-`. Sending to an
  agent that is not registered still stores the message (it may join later)
  but warns "no such agent yet".
- Durable: messages stay unread until acknowledged.
- Delivery:
  - target agent idle in candi → `agent.prompt` with the batch;
  - target busy → the `inbox-inject` policy adds the batch as extra context on
    its next tool call;
  - target trying to stop → the `stop` policy blocks the stop and shows the batch.
- Batch wording follows pi-link: `[Link: N message(s) received]` then
  `From "name":` blocks.

## Hooks

One entry point: `jonggrang hook <event> --agent <claude|pi>`. Input is the
agent's native JSON on stdin. Output is the agent's native decision format.

Universal events: `pre_tool`, `post_tool`, `prompt_submit`, `stop`,
`session_start`.

| Policy | Event | From |
|---|---|---|
| `block-secret-commands` | pre_tool (Bash), incl. reading a sensitive file (`cat/less/head/tail/grep/source … .env`, `< .env`) by the same rule as `block-sensitive-files`; for managed agents also env globs (`cat .env*`) | v1 + new |
| `block-sensitive-files` | pre_tool (Read/Edit/Write/Grep/Glob). Env files (`.env`, `.env.*`): unmanaged sessions keep the v1 rule (denied unless git-ignored); **managed agents (`JG_AGENT` set) are always denied**, git-ignored or not, so secrets never enter their context; `*.example`, `*.sample`, `*.template` stay readable | v1 + new |
| `sanitize-output` | post_tool | v1 |
| `commit-convention` | pre_tool (Bash git commit) | v1 |
| `agent-first` (lead may not edit) | pre_tool (Edit/Write) | v1 |
| `context-gate` | pre_tool (Task / spawn) and `done` | v1 compaction-gate |
| `memory-guard` | pre_tool (Edit/Write): `.jonggrang/memory/` is never edited directly (all roles); memory changes only through `task_done` learnings / `mem_add` | new |
| `lease-guard` | pre_tool (Edit/Write) | new |
| `change-capture` | pre_tool (Edit/Write) | new |
| `bash-guard` | pre_tool + post_tool (Bash): git-status diff, capture / `lease.violation` (see "Bash writes") | new |
| `inbox-inject` | post_tool, prompt_submit | new |
| `stop-gate` | stop: unread messages, running task not finished, scattered `.md` | v1 feedback-loop + quality-gate + output-enforcement |
| `report-state` | all: heartbeat to ledger (pre_tool: status only + Pi's reported use, no transcript parse) | new |

## Project memory

What agents learn (decisions, gotchas, conventions, facts, module notes) is
kept as a small graph **in files committed with the code**, so every branch
carries its own memory and later tasks start from it.

- **One node per file**: `.jonggrang/memory/nodes/<ULID>.md`, markdown with
  YAML frontmatter: `id`, `kind` (fact | decision | convention | gotcha |
  module | retracted), `title`, `about` (root-relative paths/globs), `links`
  (ids), `supersedes` (ids), `by` {agent, task, branch}, `created` (RFC
  3339); the body is short text + why.
- **Append-only**: a node is never edited. A revision is a new node that
  `supersedes` the old one; a tombstone is a `retracted` node superseding
  it. *Heads* are nodes nobody supersedes; superseding a node that already
  has a successor is refused (supersede the current version instead).
- **Why this is conflict-free**: ULID file names are unique (time + 80
  random bits), and existing files never change. Two branches that each
  add nodes touch disjoint files, so `git merge` never conflicts on memory.
  The one semantic conflict, both branches revising the same node, shows up
  after the merge as a *fork* (one node, two or more heads on different
  lines); `jonggrang memory doctor` lists forks (exit 1), dangling ids,
  unparsable files and a git-ignored memory dir. A fork is resolved by a node
  that supersedes all its heads.
- **Writing**: `task_done` (MCP, Pi `jg_task_done`, `jonggrang task done
  --learnings JSON|@file`) takes up to 5 learnings `{kind, title, body,
  about?, links?, supersedes?}`. They are validated (kinds, one-line title ≤
  120, body ≤ 2000, relative globs, ids exist, no double supersede, no
  secret-looking text: `jg_hook::security::looks_secret`) all-or-nothing,
  written, and recorded as touched by the task, so `finish` commits them in
  **the same commit as the task's code**. Re-running `task_done` with the
  same learnings does not duplicate them (same task + kind + title). If the
  gate fails, the nodes stay with the task and are committed when it is
  done. `mem_add` records one node mid-task (needs a current task); a human
  uses `jonggrang memory add` (no task: commit it yourself). Agents cannot
  Write/Edit memory files (`memory-guard`).
- **Reading**: `mem_search {query?, path?, limit}` (text and/or `about`
  overlapping the path, heads only, plus 1-hop linked nodes), `mem_get {id}`
  (node, links, supersede chain, superseded_by; unique id prefixes work).
  When a task is claimed (`task_next`, `task current`, `task next --json`
  field `memory`, the session-start hook) the agent gets "Project memory for
  these paths": heads whose `about` overlaps the task's lease globs, gotchas
  first, plus their linked heads, at most ~1500 chars.
- **Index**: derived, local, in `state.db` (`mem_nodes` + FTS5 `mem_fts`;
  substring matching if FTS5 is unavailable). It is rebuilt whenever the
  signature of the node-file listing (names, sizes, mtimes) changes, e.g.
  after a checkout or merge.
- **Surfaces**: `jonggrang memory list|show|search|doctor|add`; board key
  `m` (MEMORY view, ⏎ shows a node). Memory files are invisible to
  `bash-guard` (it skips `.jonggrang/`), so a tool write is never claimed by
  another task.

## Surfaces

- **CLI** first. Every TUI action calls the same functions as the CLI.
- **`jonggrang up`** builds one candi workspace `jonggrang:<project>`: agent
  panes on the left (lead on top; workers stacked, or two per row from three
  workers up), a board pane on the right (36% wide) running `jonggrang board`
  with the same `JG_ROOT` and candi socket. Pane titles come from
  `pane.report_metadata` (source `jonggrang`): `worker-1 · claude · t1 Todo
  store`, `board`. Each agent's kickoff (role, loop, tool names) is stored
  as pending in the ledger (`meta` key `kickoff:<agent>`) before the agent
  starts. Agents are tracked by **pane id**, never by candi agent name
  (candi may drop the name, e.g. after Claude's trust dialog): ready =
  `agent.get <pane>` reports status `idle` or `done` (Pi says `done` when
  waiting), no pending launch, and `interactive_ready` (or, when candi
  dropped the managed name, a detected agent in the pane). Then `up`
  re-asserts the name (`agent.rename`, failure ignored) and prompts by pane
  id, retrying `agent_not_ready`/`agent_not_found` for up to 90 s. The
  pending kickoff is taken atomically by whoever sends it; if `up` cannot,
  it stays pending and the board/watch sends it as soon as the pane is ready,
  before any link delivery or nudge. So it reaches every agent exactly once
  (`agent.kickoff` event).
- **`jonggrang board`** (ratatui) and **`jonggrang watch`** (plain text) run
  the same orchestrator round (`jg-cli/src/engine.rs`): live statuses from
  candi; reclaim (a claimed/running task whose assignee's pane is gone, or
  whose assignee has been silent for 10 min and is not seen working, goes back
  to `queued` with note `assignee <name> gone` and a `task.reclaimed` event);
  send pending kickoffs; deliver link messages to idle agents; nudge idle
  workers toward a ready task once per task revision (`agent.nudged` events,
  written only after candi accepted the prompt, so a refused nudge is retried
  next round and several boards do not repeat it); keep pane titles current.
  "Idle" means candi status `idle` or `done`; prompts go by pane id.
  `link list` shows the same live statuses as the board (`gone` for a closed
  pane). `watch` exits when all tasks are done;
  `board` shows a "✔ all done" banner. Board keys: `j/k` select, `⏎` focus
  the worker's pane, `d` diff, `f` the task's file in relief, `D` relief diffs,
  `r` retry, `b` block (tells the worker), `l` links, `m` project memory, `?` help, `q` quit;
  detail panel at ≥ 100 columns.
- **Files**: relief in its own candi tab, see "Files (relief)".
- **TUI** later, inside candi (plugin pane): board, per-task diff, review notes
  that become link messages.
- **Previews**: anoa (headless browser, MCP + `/view` stream) and pen.dev (MCP,
  `.pen` files) are attached per task through `preview`.

## Files (relief)

The session's file manager is **relief**, a terminal code editor (file tree,
tabs, search, git marks, `relief diffs`, review notes): our fork of
letstri/druk 1.40.1 (MIT, upstream archived), kept in `vendor/relief/` (see
`vendor/relief/FORK.md`) and renamed so it never collides with an installed
upstream druk, as candi is for herdr: binary `relief`, config
`$XDG_CONFIG_HOME/relief`, state/log `$XDG_STATE_HOME/relief`, data
`$XDG_DATA_HOME/relief`, cache `$XDG_CACHE_HOME/relief`, project folder
`.relief/`, environment `RELIEF_*` (`DRUK_*` is never read and is dropped at
startup). Fork changes are marked `jonggrang fork:`: no update checks or
background extension-market calls by default, `relief update` only says it is
updated with jonggrang, nothing can be published, and `RELIEF_ROOT` keeps the
tree at the project root when a file inside it is opened.

- **Build**: `scripts/install.sh` (bun: `bun install` + `bun run build` in
  `vendor/relief`, a self-contained binary copied to `target/relief/relief`,
  then `$PREFIX/bin/relief`; the same script installs `jonggrang` and `candi`).
- **Located** as `$JG_RELIEF`, else `relief` next to the `jonggrang` binary,
  else on `PATH`; otherwise an error with the install hint.
- **Appearance**: relief follows the OS light/dark setting; candi is always
  dark, so jonggrang passes `RELIEF_OS_APPEARANCE=dark` unless the caller's
  environment sets `RELIEF_OS_APPEARANCE`.
- **`jonggrang files [path] [--diffs] [--here]`**: inside the jonggrang candi
  session (`CANDI_PANE_ID` set, `.jonggrang/runtime.json` names a live
  workspace on the same socket) it works with tabs of the team's workspace
  (`tab.list` / `tab.focus` / `tab.create`, then `exec env RELIEF_ROOT=<root>
  RELIEF_OS_APPEARANCE=<a> relief …` in the new tab's pane, so quitting relief
  closes the tab): no path → focus the `files` tab (or create it); a path →
  always a new tab `files:<name>`; `--diffs` → focus or create `diffs` running
  `relief diffs`. Anywhere else (or with `--here`) it execs relief in the
  current terminal. It needs no initialised project.
- **`jonggrang up`** opens a second tab `files` with relief at the project root,
  unfocused, so the agents tab stays in front (`--no-files` skips it; a
  missing relief is a warning).
- **Board**: `f` opens the selected task's first touched file that still
  exists, else the literal prefix of its first lease glob (`src/todos/**` →
  `src/todos`), else the `files` tab; `D` opens `diffs`. Both only work inside
  the session (the board never takes over its own terminal) and report in the
  flash line.

## Init

`jonggrang init` writes hooks (`.claude/settings.json`), `.mcp.json` and the Pi
extension. They call the bare command `jonggrang` when `jonggrang` on `PATH`
resolves (canonical path) to the binary running `init`, else its absolute
path. `jonggrang up` runs `init` (all agent kinds) first when the project has
no `.jonggrang/state.db`, saying so in one line on stderr.

## Not in scope yet

Device tunnels, bot reviewer, web dashboard, Codex/opencode adapters,
automations.
