# Jonggrang — Architecture

> candi (runtime, our rebranded fork of herdr) + a task board with file leases (work sharing) + guardrails (hooks) + pi-link (agent chat).
> No worktrees. One Rust binary.

## What it is

Jonggrang lets many coding agents (Claude Code, Pi, Codex and opencode;
the last two built from their docs, not yet run against the real CLIs) work **in the same checkout at the same time** without stepping
on each other, talk to each other across terminals, and prove that their task
is really finished before it counts as done.

It does not wrap or host agents. Every agent runs natively in a candi pane.
Jonggrang owns four things:

1. **The board**: tasks, dependencies, who is doing what.
2. **Leases**: which task may touch which files. Enforced by hooks.
3. **The link bus**: durable messages between agents.
4. **Policy**: the guardrail hooks of the old JavaScript line, ported to one binary.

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
| `jg-hook` | The harness registry (`src/harness/`: claude, pi, codex, opencode): normalises each agent's hook payloads into one `HookInput`, runs policies, renders the decision back in each agent's format, installs each harness's hooks and MCP config. |
| `jg-runtime` | Typed client for the candi socket API (NDJSON over a Unix socket). |
| `jg-mcp` | MCP server over stdio: `task_*`, `lease_*`, `link_*`, `mem_*` tools for agents. |
| `jg-tunnel` | `jonggrang tunnel`: the iroh endpoint, the host daemon (allowlist, modes, exec/candi/ssh/fwd/pair streams), its control socket, the client side (`join`, `ssh-shim`, `connect --ssh`, the fwd link). See "Tunnel" below. |
| `jg-cli` | The `jonggrang` binary. Wires everything. |
| `candi/` | The runtime: our fork of [herdr](https://github.com/herdrdev/herdr) (Apache-2.0, see `candi/NOTICE`), fully rebranded so it never collides with an installed herdr: config `~/.config/candi`, sockets `candi.sock`, env `CANDI_*`, update checks disabled. Wire API identical to herdr 0.9.5. Built as a library into `jonggrang` (see "One binary"); `candi/` stays its own cargo workspace and still builds a standalone `candi` for development. |


## One binary

There is no separate `candi` binary. `jg-cli` links candi as a library
(`candi::run(args)`, the old `main`; the root workspace mirrors candi's
`[patch.crates-io]` for its vendored portable-pty):

- `jonggrang runtime <candi args…>` is the candi CLI (`runtime --session S
  server`, `runtime session list`, `runtime api …`, …); hidden alias
  `jonggrang candi …`. It and `--version` (`jonggrang X (candi Y)`) are
  routed on argv before clap, so no candi code (logging, terminal setup,
  tokio) runs on any other path, e.g. `jonggrang hook`.
- candi re-executes itself (server daemon, live handoff, client) as
  `<jonggrang> runtime …` (`candi::set_launch_prefix(["runtime"])`), and
  exports `CANDI_BIN_PATH=<jonggrang>` + `CANDI_BIN_ARGS=runtime` to panes,
  hooks, plugins and custom commands; its bundled integration scripts put
  `CANDI_BIN_ARGS` between the two. User-facing candi hints and help say
  `jonggrang runtime …`.
- `jonggrang attach [--session S]` attaches this terminal: `--session`, else
  the session `.jonggrang/runtime.json` records for the project, else the
  session `up` falls back to (`runtime::up_default`).
- `jonggrang up` uses `--session` (joined, or created when missing), else
  `$CANDI_SESSION`, else the session recorded in `runtime.json` while its
  server answers or its state is saved (`runtime::session_exists`), else
  the shared session `default` (`runtime::SHARED_SESSION`, candi's own
  default socket `<candi config>/candi.sock`), where each team is a
  workspace `jonggrang:<project>`. With `[session] per_project = true` in
  candi's config.toml (`runtime::per_project`), or for the wizard's New
  session row, it is one session per project
  (`runtime::default_session`: the slug of the directory name, or
  `<slug>-<hash6>` when a claim file
  `<candi config>/sessions/<name>/jonggrang-root` names another root).
  `jonggrang down` closes only the recorded workspace
  (`orchestrate::down_plan`), and stops the server only for a non-default
  session left empty. It
  never uses herdr or an inherited `CANDI_SOCKET_PATH`. It starts that
  session's server when none is listening (`jonggrang runtime --session S
  server`, detached with `setsid`, waits up to 15 s for the socket). When
  one of the session's socket paths (`<candi config>/sessions/<S>/candi.sock`
  and the server's client socket `candi-client.sock` beside it, 7 bytes
  longer) is too long for a Unix socket (103 bytes on macOS, 107 on
  Linux), `up` fails at once with an error naming the path instead of
  starting a server that cannot bind: use a shorter `HOME`/`XDG_CONFIG_HOME`
  or session name. A candi server that fails to start or stops with an
  error logs it at ERROR (`event="server.failed"`) in `candi-server.log`,
  since the detached server's stderr is discarded. Integration tests that bind a fake candi socket use a
  short dir under `/tmp` (`crates/jg-cli/tests/common::short_tempdir`;
  `fakecandi` falls back to one), never a long `$TMPDIR`. So the
  flow is `jonggrang up`, then `jonggrang attach`. Without `--root`, `up`
  refuses when `$JG_ROOT` names another project than the cwd's (a command
  typed in another project's agent pane).
- Remote (SSH): `jonggrang attach --remote <target> [--session S]` runs
  candi's thin client (`--remote`), and `jonggrang machine …` is candi's
  saved-machine CLI (`rm` maps to `remove`), both in `jg-cli/src/remote.rs`.
  On the remote host candi calls the same binary: `remote::args::RemoteProgram`
  is `candi` when standalone, else the local executable's name plus the
  launch prefix (`jonggrang runtime …`). Every remote command line, PATH
  lookup, install path (`~/.local/bin/jonggrang`) and hint goes through it.
  A missing or incompatible remote binary is seeded from this binary on an
  interactive attach (same OS/arch), or from `CANDI_REMOTE_BINARY`. Nothing
  is downloaded.
- candi's self-update, release notes and product announcements are removed
  (`update`/`channel` subcommands, update checks, their overlays and API
  methods); it never fetches herdr's release channel.
- `scripts/install.sh` installs `$PREFIX/bin/jonggrang` only, and removes an
  old standalone `$PREFIX/bin/candi` (only if it reports `candi X`).

## State

Everything lives in `<project>/.jonggrang/state.db` (SQLite, WAL). Hooks run as
short-lived processes, so the database is the only shared memory. `.jonggrang/`
is git-ignored in the target project, except `.jonggrang/memory/` (see
"Project memory"): setting a project up writes `/.jonggrang/*` + `!/.jonggrang/memory/`
and migrates an old `.jonggrang/` line.

Tables: `tasks`, `leases`, `bases`, `agents`, `events`, `meta`, `waits`,
`mem_nodes`. `agents` is keyed by the stable id:

| Column | Meaning |
|---|---|
| `id` | `a1`, `a2`, … allocated on first registration; never changes |
| `name` | current display name, unique (index); editable |
| `aliases` | JSON list of former names (and a pre-id name) |
| `role`, `kind` | `lead`/`worker`/`reviewer`, `claude`/`pi` |
| `pane_id` | candi pane, `NULL` once stopped |
| `status`, `context_used`, `last_seen` | liveness as last reported |

Opening an old database migrates it (`agents.name` becomes `id`, `name` and
`aliases` are added). Assignees, lease holders, waits and link messages store
the **id**, so a rename touches one row.

## Identity

`jonggrang up` starts each agent in a candi pane with:

| Env | Meaning |
|---|---|
| `JG_ROOT` | Project root (where `.jonggrang/` lives). |
| `JG_AGENT` | Agent id, e.g. `a2` (an older name is resolved too; an unknown one registers with id = name). |
| `JG_ROLE` | `lead`, `worker` or `reviewer`. |
| `JG_KIND` | `claude` or `pi`. |
| `CANDI_PANE_ID` | Set by candi. |

Hooks and the MCP server read these. An agent's **current task** is the task in
state `claimed`/`running`/`waiting` whose assignee is `JG_AGENT`.

Every place that takes an agent (CLI, MCP tools, `link send`) accepts an id,
the current name or a former name: `Ledger::resolve_agent` returns the id
(`canon_agent` compares). Output shows the current name (`AgentNames`), and
the commit trailer `Jonggrang-Agent` carries the name at commit time. Names
are lowercase letters, digits and `-`, not shaped like an id (`a<digits>`).
`rename_agent` keeps the old name as an alias, emits `agent.renamed`, and
`jonggrang agent rename` (and the lead's `agent_rename`) broadcasts
`<old> is now <new> (id aN); messages to the old name still arrive`.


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

Lifecycle (everyone works on one branch, so there is no merge step):

```
queued ──next──▶ claimed ──first edit──▶ running ──done──▶ gate ✅ ──▶ done
   ▲                                      ▲   │             gate ❌ ──▶ review
   │                        wake / edit ──┘   ▼ task_wait
   │                                       waiting
   └────────────── retry ◀── blocked ◀─────────┘ (lease conflict / human)
```

### Waiting (`task_wait`)

A worker that needs another task's work first (typically: lease-guard blocked
an edit because the file is leased by `tN`) calls `task_wait` (MCP; Pi
`jg_task_wait`; CLI `jonggrang task wait --on tN | --path P --reason R`)
with `on` (a task id) and/or `path` (a path or glob), plus a `reason`, and
ends its turn.

- Only the assignee of an active task may wait. The task becomes `waiting`:
  it stays the agent's current task (`task_next` gives it nothing else, nudges
  skip it), **keeps its leases**, and the stop gate lets the agent stop.
  `Ledger::wait_task` is one transaction; the condition is stored in the
  `waits` table (`task_id`, `agent`, `on_task`, `on_path`, `reason`, `since`,
  `on_status` = the target's status at wait time); `task.waiting` is emitted.
- Nothing to wait for → no wait, the answer says to continue: the target is
  already `done` ("already done (commit …)"), or no other task leases the
  path ("free now"). Refused: no active task, `on` is the caller's own task,
  an unknown task, a `blocked`/`review` target (it would not end), or a wait
  that would close a **cycle** in the wait graph (edges: a waiting task → its
  `on_task`, and → every other task holding a lease that overlaps its
  `on_path`); the refusal names the cycle (`t1 → t2 → t1 (t2 (w2) waits on
  t1)`).
- Any status change away from `waiting` clears the wait. Editing a file
  while waiting (`mark_running`) resumes the task (`task.resumed`, "the agent
  continued on its own"); so does `task_done`.
- **Auto-wake** (engine round, see "Surfaces"): the wait ends when every
  given condition holds (`on_task` done, `on_path` no longer leased by another
  task), or at once on bad news about `on_task` (blocked, review, back in the
  queue after being active = reclaimed, or gone). The round resumes the task
  (`task.resumed` with the reason) and, in the same transaction, stores a
  wake-up prompt (`meta` `wake:<agent>`), then prompts the agent's pane once it
  is idle: `▶ resume t3: t2 is done (commit abc123). t2: <goal>` + the memory
  nodes t2 recorded + the files t2 touched + `Continue your task t3.`; or
  `` `src/x` is free now ``; or the bad news with "Decide: work around it, ask
  the lead, wait again later, or task_block". A refused prompt stays stored
  and is retried next round; an accepted one emits `agent.woken`. If the
  waiting agent's pane is gone, the normal reclaim applies (a waiting agent
  is never reclaimed for being silent).
- **Deadlock**: if a cycle appears anyway (e.g. a path lease moves to a task
  that is itself waiting), the round emits `task.deadlock` (`cycle`), wakes
  the most recent waiter in it with the cycle explained ("proceed
  differently … or task_block"), shows a red `⚠ deadlock t3 → t4 → t3`
  banner on the board (while the cycle exists, and 5 min after it was
  broken) and in `status`, and tells the lead.
- **Lead updates**: each round sends the lead (role `lead`, if registered)
  at most one link message from `jonggrang`, `[jonggrang] board update:`
  with one line per task event since the last round: done (commit), blocked
  (reason), review, waiting (on, reason), resumed (why), reclaimed, deadlock.
  The cursor (`meta` `lead_notify_seq`) advances by compare-and-set, so
  several boards never send a batch twice; the first round sends no backlog.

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
- the agent has unread link messages (checked after the caller is confirmed
  as the assignee, so a refused non-assignee keeps its inbox).

Context use is reported, never enforced (decision 2026-12-22). Heartbeats
carry `context_used`; for Claude it is the current prompt size from the
transcript over the context budget ([teams](teams.md#how-context-use-is-measured)):
the last main-thread assistant `message.usage` (input + cache read + cache
creation), the `compact_boundary`'s `postTokens` after a compaction, and 0
for a new session; the budget is `JG_CONTEXT_WINDOW`, else the team file's
`context_budget`, else 200,000, whatever the model's real window. The board colors it red above
`CONTEXT_WARN` (0.85), and that is all: compaction belongs to each agent's
harness (Claude Code auto-compact, pi's own). An earlier 85% gate on `done`
and on spawning deadlocked agents, which cannot compact themselves on demand.

## Leases instead of worktrees

1. A task's `paths` are leased when it is claimed.
2. The `lease-guard` policy runs before every Edit/Write. Editing a path leased
   by another task is blocked with a message that names the owner and tells the
   agent to `link_send` them or request the lease, or, if it needs that task's
   work first, to `task_wait {on: "tN"}` (Pi: `jg_task_wait`) and stop. The
   Bash guard's violation message carries the same hint.
3. Editing a path that no task leases is allowed only if the agent's own task
   can extend its lease to it without conflict (auto-extend), so unplanned
   files are still tracked.
4. Leases are released on `done`, `review`, `blocked` or `retry`.
5. Symlinks: lease-guard and agent-first check both the path as given and
   the file a write really lands in (symlink chains and dangling links are
   followed; for a new file the existing directory prefix is canonicalized).
   Either one being leased by another task (or, for the lead, outside
   `.jonggrang/`) blocks the edit. Change-capture records the real target.
6. Edits that touch several files in one call (Codex `apply_patch`) carry
   every path in `HookInput::file_paths` (the patch's Add/Update/Delete/Move
   headers). The sensitive-file, memory, agent-first and lease guards check
   each one before the tool runs. Lease-guard runs in two passes: it checks
   every path first, and only then extends the lease to free paths and
   records their bases. So one foreign path denies the whole call, names that
   path, and leaves no lease behind. A shell command that pipes a patch to
   `apply_patch` stays a Bash call (bash-guard still sees it) and also
   carries `file_paths`.
7. Overlap (`jg-core/src/glob.rs`): two tasks may not hold overlapping globs.
   Globs whose literal directory parts agree are compared segment by segment.
   A `**` segment matches anything from there on. Other segments can only
   match the same name when their literal prefixes are compatible, so
   `tests/codex*.rs` and `tests/policies.rs` don't overlap. The check is
   conservative: it never reports "no overlap" for globs that do overlap, and
   with a `{a,b}` alternation it falls back to the directory parts.

### Bash writes (`bash-guard`)

Edit/Write are checked *before* they happen. A Bash command can write
anywhere, so it is checked *after* the fact, for managed agents only:

- `pre_tool` (Bash) stores a `git status --porcelain -z --untracked-files=all`
  snapshot (status, size, mtime per path) in
  `.jonggrang/bash/<agent>.<tool_use_id>.json`.
- `post_tool` (Bash) takes a second snapshot. For Claude it also runs on
  `PostToolUseFailure`, which Claude sends instead of `PostToolUse` when a
  tool call errors (any Bash command with a non-zero exit); without it a
  failed command's writes were never attributed. Every path that is new in the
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
Unrecorded changes under the task's own lease globs are added
(`gate::changed_paths`): tracked paths that differ from HEAD in the worktree
or the index (modified, added, deleted, already staged with `git rm`), and
untracked files that are neither ignored nor build output. No Edit/Write ever
records a deletion as touched, and a Bash write is lost when its post hook
never runs; leases are exclusive, so these changes are the task's. The extras
are listed in a `task.commit_extra` event (`{commit, paths}`). Staged
deletions skip `git add` (it rejects a path in neither the index nor the
worktree) and are left staged if the commit fails.

Commits are serialised per project with an exclusive `flock` on
`.jonggrang/commit.lock`, and every index-writing git call retries for up to
10 s while another git process holds `.git/index.lock`. If the commit still
fails, the task's paths are unstaged again (`git reset -- <paths>`), a
`task.commit_failed` event is emitted, and the task stays claimed/running
with its leases: run `done` again (the gate runs again).

A gate that fails in the shared tree runs again in an isolated tree
(`jg-core/src/gate/isolate.rs`, `gate/rerun.rs`): a detached `git worktree`
at HEAD under `.git/jg-gate/<task>-<pid>-<nanos>`, with the task's own files
copied in from the shared tree (touched paths and changes under its lease
globs, minus paths another task leases now, plus the `Cargo.lock` of a
changed `Cargo.toml`) and the `gate.isolate_copy` globs. The run gets the
`gate.isolate_env` variables. Its result decides the outcome and is stored in
`GateResult::isolated` (`IsolatedGate`: `passed`, `shared_output`, `dirty`,
`holders`, `error`) and a `task.gate_isolated` event. `IsolatedTree` removes
the worktree on drop (`git worktree remove --force --force`, then the dir
and its own admin dir by hand), so a timeout or a panic cleans up too.
`GateConfig::load` reads the `gate:` block of `jonggrang.yaml`; a missing or
bad block gives the default (on). See [guards.md](guards.md#isolated-re-run).

Full test suites run at a **barrier**: when no lease is held.

## Link bus

- `link_send(to, body)`, `link_inbox()`, `link_list()` via MCP and CLI.
  CLI: `jonggrang link send <to> <message...> [--agent NAME]`; `--agent` may
  come anywhere, put `--` before a message that starts with `-`. Sending to an
  agent that is not registered still stores the message (it may join later)
  but warns "no such agent yet".
- Broadcast: `to` = `*` stores one copy per registered agent except the
  sender; each reads it as sent to `*`. Team changes (`agent add/stop/rename`)
  are broadcast from `jonggrang`.
- Durable: messages stay unread until acknowledged.
- Delivery:
  - target agent idle in candi → `agent.prompt` with the batch;
  - target busy → the `inbox-inject` policy adds the batch as extra context on
    its next tool call;
  - target trying to stop → the `stop` policy blocks the stop and shows the batch.
- Batch wording follows pi-link: `[Link: N message(s) received]` then
  `From "name":` blocks.

## Hooks

One entry point: `jonggrang hook <event> --agent <kind>` (`claude`, `pi`,
`codex`, `opencode`: see "Harnesses"). Input is the
agent's native JSON on stdin. Output is the agent's native decision format.

Universal events: `pre_tool`, `post_tool`, `prompt_submit`, `stop`,
`session_start`.

| Policy | Event | From (JS = the old JavaScript line) |
|---|---|---|
| `block-secret-commands` | pre_tool (Bash), incl. reading a sensitive file (`cat/less/head/tail/grep/source … .env`, `< .env`) by the same rule as `block-sensitive-files`; for managed agents also env globs (`cat .env*`), `.env` named in inline interpreter code and in git content commands (`show`, `log`, `diff`, `cat-file`, `blame`, `grep`, `archive`). Environment dumps for every session: `env`/`printenv`/`set`/`export`, `declare`/`typeset -x`/`-p`, `compgen -v`/`-e`, any `/proc/*/environ` read, inline interpreter dumps. Words are normalised first (quotes, backslashes, program basename, redirections) and the real program is found past wrappers (`sudo`, `command`, `exec`, `nice`, `timeout`, `xargs`, `env -u X FOO=1`) | JS + new |
| `block-sensitive-files` | pre_tool (Read/Edit/Write/Grep/Glob). Env files (`.env`, `.env.*`): unmanaged sessions keep the JavaScript line's rule (denied unless git-ignored); **managed agents (`JG_AGENT` set) are always denied**, git-ignored or not, so secrets never enter their context; `*.example`, `*.sample`, `*.template` stay readable | JS + new |
| `sanitize-output` | post_tool | JS |
| `commit-convention` | pre_tool (Bash git commit) | JS |
| `agent-first` (lead may not edit) | pre_tool (Edit/Write), every path of a multi-file edit | JS |
| `memory-guard` | pre_tool (Edit/Write): `.jonggrang/memory/` is never edited directly (all roles); memory changes only through `task_done` learnings / `mem_add` | new |
| `lease-guard` | pre_tool (Edit/Write), every path of a multi-file edit | new |
| `change-capture` | pre_tool (Edit/Write), every path of a multi-file edit | new |
| `bash-guard` | pre_tool + post_tool (Bash): git-status diff, capture / `lease.violation` (see "Bash writes") | new |
| `inbox-inject` | post_tool, prompt_submit | new |
| `stop-gate` | stop: unread messages, claimed/running task not finished (a `waiting` task may stop), scattered `.md` | JS feedback-loop + quality-gate + output-enforcement |
| `session-start` | session_start: registers the agent (pane from `CANDI_PANE_ID`), orientation incl. `task_wait`, current task (and its wait), project memory, the `jonggrang skill` pointer; an unmanaged session gets only the pointer | new |
| `report-state` | all: heartbeat to ledger (pre_tool: status only + Pi's reported use, no transcript parse) | new |

## Harnesses

`crates/jg-hook/src/harness/` has one module per agent CLI. Each exports a
`Spec`: `name`, `available`, its tools (`Tools::Mcp {prefix}` or Pi's `jg_`
tools), pane color, skill note, `launch_args(yolo)`, an optional
`trust_args(root)`, `normalize` (native payload → `HookInput`), `render`
(`HookDecision` → native stdout/exit code), `install` (project hook + MCP
files, for `up --agents`), `installed(root)` (those files are already
there), `strategies` (how hooks and tools reach the agent at launch, in
order of preference) and `env_allow` (the secret-looking variables it signs
in with). `harness::KINDS` lists the available specs. The CLI, the MCP schema,
`up`, the team-file validation and the skill text all take their
lists from it, so a new harness is one module plus its strategy, assets and
tests.

Hooks at launch. `harness::launch(kind, root, bin)` returns extra args, pane
env and the files it wrote. It uses the first `Strategy` that succeeds:
`Flags` (launch flags pointing at files in `.jonggrang/launch/<kind>/`, or
inline values), `Env` (an env variable pointing at an extra config there),
`ProjectFiles` (`install`, the fallback for a harness that takes neither).
When `installed(root)` is true it returns nothing: the project's committed
files already wire the harness, and passing both would run every hook twice.
`orchestrate::agent_launch` wraps it for every spawn (`up`, `agent add`,
`agent restart`, autoscale): permission args, trust args, launch args, then
the skill prompt; launch env and the env scrub go into the pane env.
`.jonggrang/` is git-ignored, and nothing is written to the user's home
config.

| Harness | Payload / reply | At launch | `up --agents` writes | Launch flags |
|---|---|---|---|---|
| claude | Claude Code hook JSON / exit code + JSON | `--settings <dir>/settings.json --mcp-config <dir>/mcp.json` | `.claude/settings.json`, `.mcp.json` | `--dangerously-skip-permissions` (yolo), else `--permission-mode acceptEdits` |
| pi | the jonggrang Pi extension's payload / serialized decision | `--extension <dir>/jonggrang.ts` | `.pi/extensions/jonggrang.ts` | `--approve` |
| codex | Claude-shaped hook JSON / `permissionDecision` or `decision: block` | `-c mcp_servers.jonggrang={…}` and `-c hooks={…}` (hooks.json shape inline, nothing written) | `.codex/hooks.json`, `.codex/config.toml` block | approval/sandbox flags, `--dangerously-bypass-hook-trust`; yolo adds the trust override |
| opencode | plugin V2 / serialized decision | `OPENCODE_CONFIG_DIR=<dir>` (plugins/, opencode.json, package.json) | `.opencode/plugins/jonggrang.ts`, `.opencode/opencode.json` | none (opencode allows every tool) |

Codex trust: Codex disables a project's `.codex/` layers (our hooks and MCP)
in an untrusted directory and asks once per directory. Without `--ask`
(`up`, and always for `agent add` and autoscale), `Spec::trust_args(root)`
adds `-c projects={"<root>"={trust_level="trusted"},…}` for the root and its
git root, for that run only. It is one inline-table value because Codex
splits `-c` keys on `.`. Nothing is written to `~/.codex/config.toml`.
Codex `apply_patch` normalizes to Edit (Write for a one-file Add) with every
patched path in `file_paths`.

Status: codex and opencode were built from their documentation and tested
with recorded payloads (`crates/jg-hook/tests/fakes/`). They have not been
run against the real CLIs yet, and neither has their launch wiring (inline
`-c hooks`, `OPENCODE_CONFIG_DIR`).

Secrets in the agent env. Panes inherit the candi server's environment, so
`orchestrate::scrub_env` gives every spawn removal patterns
(`SECRET_PATTERNS`: `*TOKEN*`, `*SECRET*`, `*PASSWORD*`, `*CREDENTIAL*`,
`*API_KEY*`, `*_KEY`, `*_PAT`, `*_DSN`, `AWS_*`, `GH_*`, `DATABASE_URL`, plus
lowercase word forms) and keep patterns (the harness's `env_allow`, the
team's `env_passthrough:`, the launch's own variables). candi
(`pane/env_scrub.rs`) removes matching inherited variables at pane creation.
The patterns travel in the pane env map under the reserved keys `=remove` and
`=keep`, which can't be real names. `agent.start` (`env_remove`/`env_keep`)
runs the agent through an `sh -c` wrapper that unsets matches again right
before `exec`, which covers shell rc exports (the names come from awk
`ENVIRON`). Against an older server that answers `invalid_env`, jg-runtime
retries once with blank values instead.

Long launch lines. `agent.start` types the launch command (the `sh -c`
scrub wrapper, the harness and its args) into the pane's shell as one line.
A tty in canonical mode refuses a line longer than `MAX_CANON`, which is
1024 bytes on macOS (4096 on Linux), and the scrub patterns plus a skill
prompt pass that easily. So a command longer than 512 bytes is written to a
launcher script instead (`platform/agent_launcher.rs`): a random name in
`$TMPDIR/candi-launch-<uid>/`, a directory candi creates 0700 and refuses
if it is not private to the user, the file itself 0700. The shell gets a
short `sh '<script>'` line. The script removes itself and then `exec`s the
same quoted argv, so the env scrub, agent detection and the pane's agent
state are unchanged. It holds nothing the typed line would not have held.
Scripts a shell never ran are swept after a day.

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
- **`jonggrang up`** (starting the session's candi server if needed, see "One
  binary") builds one candi workspace `jonggrang:<project>` from the team
  (see "Team"): one candi tab per team tab, agent panes arranged by the tab's
  layout preset, and the board pane (36% of the tab) running `jonggrang
  board` with the same `JG_ROOT` and candi socket. `runtime.json` records the
  socket, session, workspace, board pane and the team config used. Pane titles come from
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
  whose assignee has been silent for 10 min and is not seen working (never
  for a `waiting` task), goes back to `queued` with note `assignee <name>
  gone` and a `task.reclaimed` event); wake waiting tasks whose wait ended
  and break wait deadlocks (see "Waiting"); send the lead one batched board
  update; send pending kickoffs; deliver stored wake-up prompts; deliver link
  messages to idle agents; nudge idle
  workers toward a ready task once per task revision (`agent.nudged` events,
  written only after candi accepted the prompt, so a refused nudge is retried
  next round and several boards do not repeat it). A nudge is offered only
  for a task `task_next` would hand out right then: dep-ready, no lease
  overlap with another task, ready tasks and leases re-read for each agent;
  a task reserved for an agent that is gone is offered to anyone, as in
  `task_next`. Nudges do not depend on a lead (`lead: none` teams too).
  A nudge holds its task for the nudged agent for 120 seconds, or until that
  agent is gone or has another task, so a second idle agent is not sent to
  the same task. Keep pane titles current.
  "Idle" means candi status `idle` or `done`; prompts go by pane id.
  `link list` shows the same live statuses as the board (`gone` for a closed
  pane). `watch` exits when all tasks are done;
  `board` shows a "✔ all done" banner. A waiting task shows `◔` (light
  blue) and `⏳t2` before its title; the detail panel / narrow strip show
  `waiting on t2 (reason) since 3m`; `status` shows the same (and
  `status --json` a `wait` object per waiting task and `deadlock`). Pane
  titles mark a waiting task with `◔`. Board keys: `j/k` select, `⏎` focus
  the worker's pane, `d` diff, `f` the task's file in the viewer, `D` diffs,
  `r` retry, `b` block (tells the worker), `l` links, `m` project memory,
  `[`/`]` select an agent, `a` add one, `x` stop it (confirm), `n` rename it,
  `y` cycle its tab's preset, `?` help, `q` quit; detail panel at ≥ 100
  columns. The agent keys call `agentcmd`, `rename` and `relayout`, the same
  functions as the CLI, and the board repaints afterwards (they print).
- **Files**: the built-in read-only viewer in its own candi tab, see "Files".
- **TUI** later, inside candi (plugin pane): board, per-task diff, review notes
  that become link messages.
- **Previews**: anoa (headless browser, MCP + `/view` stream) and pen.dev (MCP,
  `.pen` files) are attached per task through `preview`.

## Team

`jonggrang.yaml` (`jg-cli/src/team.rs`): `max_agents` (default 6, the lead
included; at least the agents listed), `tabs` (`name`, `kind`
agents|files|git, `layout` preset, `board` right|bottom|none on exactly one
agents tab), `agents` (`name`, `role`, `harness`, `tab`) and
`env_passthrough` (secret-looking variable names or `*` globs agents still
get; see "Harnesses", secrets in the agent env). Unknown fields
and bad values are errors with the line. `up` picks the config with
`team::choose`: `--config project|global|<path>` wins; else the project file
and `$XDG_CONFIG_HOME/jonggrang/jonggrang.yaml` (default `~/.config/…`) →
asked on a terminal, project without one; one of them → it; none → the lead
alone (the built-in example). `--lead`/`--workers` replace the agents and
raise `max_agents` to fit.

Layout is a pure planner (`jg-runtime/src/layout.rs`): `plan(preset, n,
board)` returns splits of member 0's pane (board first). `up` splits new
panes; `jonggrang layout <tab> [preset] [--board] [--save]` and the team
changes below rearrange a running tab with `orchestrate::apply_tab_layout`:
park every pane but the first in a new tab, then `pane.move` them back in
plan order. Pane ids and processes survive, so the ledger is untouched.

A running team changes with `jonggrang agent add` (spawn beside the tab's last
agent with the same kickoff as `up`, register `starting`, re-layout; refused
at `max_agents` unless `--force`), `agent stop` (close the pane, mark the
agent `gone` with no pane, requeue its task by the board's reclaim rule,
re-layout; the lead needs `--force`) and `agent rename`. `--save` writes the
team file `up` used (`Team::active_path`). The lead's tools `agent_add`
`{role, harness, name?, tab?}`, `agent_stop {agent}` and `agent_rename`
(MCP, and `jg_agent_*` in the pi extension) are refused for any other role.
`jg-mcp` must not depend on `jg-cli`, so they run the jonggrang binary itself
(`std::env::current_exe()`: `jonggrang agent add|stop … --json`) and return
its result; they never pass `--force`, so `max_agents` is a hard cap for the
lead (refusal: `team is at max_agents (N); stop an idle agent or raise
max_agents`). The lead starts alone and its kickoff tells it to add workers
sized to the parallel work, up to `max_agents`, and to stop idle ones when the
queue is empty.

Hidden agents. `jonggrang agent hide <agent>` moves the agent's pane to a
background `hidden` tab in the team's workspace (created on demand) and
re-lays out the team tab without it; `agent show <agent>|--all` moves it back
to the team tab it came from and re-lays that tab out. The pane id and the
process survive, so a hidden agent is still live: it keeps its task and
leases, receives link messages, counts toward `max_agents`, and the board's
nudge and reclaim rules treat it like any other agent. The ledger records
only the origin tab (`meta agent.hidden.<id>` → tab; `hidden_agents()` lists
them), `agent list` marks them `hidden`, and the board shows such agents as
`hidden` (`h` toggles, `o` opens the agent menu). The lead may hide and show
agents with the CLI. In candi,
`ctrl+b i` hides the focused agent pane, `ctrl+b I` opens a picker of hidden
agents to show, and the pane menu (right-click, `ctrl+b m`, `shift+F10` or
Menu) has "Hide agent pane" and "Hidden agents ▸". The client finds hidden
agents from its snapshot: agents in a tab labeled `hidden` whose pane is in the
same project. Every command runs the jonggrang binary (`current_exe`), so
candi itself stores no jonggrang state.

## Files

`jonggrang files` is a file viewer built into the `jonggrang` binary
(crate `jg-view`, ratatui + crossterm; read-only except the Git view):

- **Tree** (left): the project root, folders listed lazily on expand,
  `.gitignore`/hidden files skipped (via the `ignore` crate; `.` shows them,
  `.git` never), git status marks per file (`M`/`A`/`U`/`D` from
  `git status --porcelain=v1 -z`; folders get a `•` in the merged color),
  fuzzy file finder (`Ctrl+P`, or `/` in the tree).
- **Viewer** (right): syntax highlighting (syntect's bundled syntaxes,
  `base16-ocean.dark` foreground colors, pure-Rust `fancy-regex`; highlighted
  incrementally, plain above 50 000 lines or 2 000-column lines), line
  numbers, change markers vs HEAD in the gutter (`git diff -U0`), `j/k`,
  PgUp/PgDn, `g/G`, mouse wheel, `w` soft wrap, `←/→` sideways, `/` search
  with `n/N` (smart case). Folders, binaries (NUL in the first 8 KiB), files
  over 2 MiB and images (format, pixel size, bytes) show a notice instead.
- **Markdown** (`.md`, `.markdown`, `.mdx`) opens rendered (pulldown-cmark →
  ratatui lines at the pane width: headings, emphasis, strikethrough, lists,
  task lists, quotes, highlighted fenced code, tables, links as text + url,
  rules); `m` toggles the source. The project README opens at start.
- **Changes**: header tabs `1 Files` / `2 Changes` / `3 Git` (number keys;
  `D` toggles 1-2; `--diffs` starts there): the changed files and the diff of
  the selected one (working tree vs HEAD, the empty tree before the first
  commit; untracked files show as all added). `d` shows one file's diff in
  the files view. A new top-level view is a `Mode` variant plus an entry in
  `jg_view::app::VIEWS`.
- **Git** (`3 Git`, `jonggrang git [--here]`, a `git` tab in the session):
  the one part of the viewer that writes. Lazygit-style panels (status with
  upstream ↑/↓ and merge/rebase state; files as Staged / Changes / Untracked
  / Conflicts, tree or flat; branches; stash; a `--graph --topo-order` log
  with box-drawing lanes, ref chips and the jonggrang task + agent of `tN:`
  commits, from the ledger's assignee or `Co-authored-by`) and a preview of
  the focused item. Hunk and line staging builds a one-hunk patch (context
  kept, CRLF and `\ No newline` byte-exact) for `git apply --cached
  [--reverse]` / `git apply --reverse` (discard); new, deleted, renamed,
  binary and untracked files stage whole. Commits are plain `git commit -F -`
  with the user's identity (the commit-convention policy is an agent hook,
  not a git hook). Every destructive action asks first; commands run with
  `GIT_EDITOR=true`; push/pull/fetch run on a thread with
  `GIT_TERMINAL_PROMPT=0` and ssh `BatchMode`, failures in a dismissable
  panel (auth failures suggest `gh auth login` / ssh setup); a rejected push
  offers pull or `--force-with-lease`, a non-fast-forward pull rebase or
  merge. Auto-refresh polls the mtimes of the index, HEAD and refs.
- Git status, the tree and the open file refresh every 2 s; git runs with
  `--no-optional-locks`, so the viewer never contends with agents.
- **Layout**: always-visible hint bar (the board's greedy-wrap helper, now
  `jg_view::hints`), `?` help, `Tab` switches focus; below 90 columns only
  the focused pane shows. `file:LINE[:COL]` opens the file scrolled to that
  line with the tree still rooted at the project root (a target outside the
  root roots the tree at its folder).
- **`jonggrang files [path] [--diffs] [--here]`**: inside the jonggrang candi
  session (`CANDI_PANE_ID` set, `.jonggrang/runtime.json` names a live
  workspace on the same socket) it works with tabs of the team's workspace
  (`tab.list` / `tab.focus` / `tab.create`, then `exec <jonggrang> --root
  <root> files --here …` in the new tab's pane, so quitting the viewer closes
  the tab): no path → focus the `files` tab (or create it); a path →
  always a new tab `files:<name>`; `--diffs` → focus or create `diffs`.
  Anywhere else (or with `--here`) the viewer runs in the current terminal. It needs no initialised project.
- **`jonggrang up`** opens a second tab `files` with the viewer at the project
  root, unfocused, so the agents tab stays in front (`--no-files` skips it; a
  failure is a warning).
- **Issues** (`Mode::Issues`, `crates/jg-view/src/issues*.rs`): the viewer
  never calls gh or glab. It runs `jonggrang --json issues list|show|pickup|pr`
  in a background thread and reads the reply types of `jg_view::issues`,
  which jg-cli (`crates/jg-cli/src/issues*`) builds from the forge CLI. See
  [Issues](issues.md).
- **Board**: `f` opens the selected task's first touched file that still
  exists, else the literal prefix of its first lease glob (`src/todos/**` →
  `src/todos`), else the `files` tab; `D` opens `diffs`. Both only work inside
  the session (the board never takes over its own terminal) and report in the
  flash line.

Automations (`jg-cli/src/automate.rs`): the optional `automations:` list of
rules `{name, on, do, …}`. Triggers are `gate_failed` (`count`),
`task_blocked`, `every` (`interval`) and `all_done`. Actions are `add_task`
(a `<task>-fix` task with the source's paths, role, agent and gate),
`message` (`to`, `text`, from `jonggrang`) and `run` (`command`, `sh -c` in
the background, `automation.run` event on exit). The board's engine calls
`automate::tick` every round after autoscale. A firing is recorded as an
`automation.fired` event keyed by rule + trigger key, and the fired keys are
read back from the ledger, so a rule fires once per key across board
restarts and several boards. Validation names the line, like the rest of the
team file.

Session report (`jg-cli/src/report.rs`, `jonggrang report`): built from the
event log and the task list only. The window is the last `up` (its burst of
`agent.started` events), `--since <seq|RFC3339|duration>` or `--all`.
Output is a text table, the global `--json`, or `--html FILE` (one
self-contained page). Older events name agents by display name and newer
ones by id; `name_map` folds both.

## Setting a project up

`jonggrang up` (`setup::auto_init_with`; with `--no-start` and no wizard,
`setup::set_up`, which also reports) creates `.jonggrang/` (state database,
git-ignore lines) and the team file, and runs the `install` of each listed
harness that needs project files (`--agents`; `up --no-start` defaults to
claude,pi): Claude hooks (`.claude/settings.json`) and `.mcp.json`, the Pi
extension, Codex `.codex/hooks.json` + `.codex/config.toml`, and the opencode
plugin + `.opencode/opencode.json`. These project files are for people who
run a bare harness outside `up`. Agents started by jonggrang get the same
wiring at launch (see "Harnesses"). Hook commands call the bare command
`jonggrang` when `jonggrang` on `PATH` resolves (canonical path) to the
running binary, else its absolute path. `jonggrang up` (and `task add` /
`task import`) sets the project up first when it has no
`.jonggrang/state.db`, saying so in one line on stderr. That set-up writes
harness files only for kinds that cannot take them at launch
(`harness::needs_project_files`; none today). The Claude settings (project
or launch) also get `permissions.allow` `Bash(<bin> skill:*)` (an older rule
for another binary path is replaced), so reading the skill never prompts,
even with `up --ask`. `doctor` reports hooks as "passed at launch" when the
project files are absent.

## Spaces: one team per candi workspace

A candi session can hold several teams, one per workspace ("space"): two
projects started in one session each get their own workspace, each with its
own lead, workers, reviewer and board. Nothing is shared between them:

- `runtime.json` records the team's workspace; the ledger records every
  agent's workspace (`meta agent.ws.<id>`, set by `up`, `agent add` and
  restart).
- candi agent names are unique **per workspace** (`agent_name_conflicts`
  only looks at the target pane's workspace), so every team keeps a plain
  `worker-1`. A bare name still resolves when it is unique in the session;
  `<workspace_id>/<name>` (e.g. `w2/worker-1`) picks one workspace's agent
  (`resolve_agent_target`, `resolve_terminal_target`). Names cannot contain
  `/`, so the old API is unchanged. `orchestrate::candi_name` prefixes the
  project (`jonggrang2-worker-1`) only when the name is taken in our own
  workspace, or by an older candi that keeps names unique per session.
- jonggrang reaches agents by pane id (`w1:p2`, which names the workspace),
  never by a bare name.
- Every tab lookup (`agentcmd::all_tabs` / `open_tab`, `layout`) lists only
  the team's workspace: the `hidden` tab is per workspace, and `agent hide
  --all` / `show --all`, `compact`, `layout`, board placement, kickoffs and
  nudges never touch another team's tabs or panes.
- `jonggrang clone` teams run in their own session (`<repo>-<name>`), so
  they are isolated already.

## Clones

`jonggrang clone [name]` (`jg-cli/src/clone.rs`) runs an isolated team on a
fresh branch. It runs `git fetch origin`, takes origin's HEAD branch (`git
ls-remote --symref origin HEAD`; without origin, local `main`/`master`), and
runs `git worktree add -b clone/<name> <repo-parent>/<repo>.clones/<name>
<base>`. It then sets the project up and runs `orchestrate::up` there with `--session
<repo>-<name>`. The clone is its own project root: a fresh ledger, its own
session, the committed memory from the checkout. Files that set-up generated in
the clone are listed in `.jonggrang/clone-generated.json`, so `close` does
not count them as the user's changes while they are unchanged. `clone list`
reads `git worktree list --porcelain` for `refs/heads/clone/*`; `main_repo()`
goes through `--git-common-dir`, so every subcommand works from inside a
clone. `clone close` pushes (`git push -u origin clone/<name>`) or, after a
confirmed warning that lists uncommitted changes, drops the worktree. It
sends `server.stop` to the session and runs `git worktree remove --force` +
prune; the branch stays. Run from inside the clone's own session, the
worktree goes first, because stopping the server ends the calling pane.

## Agent skill

The agents' playbook lives **only in the binary**: nothing is installed into
the project (no `.claude/skills/`, no `.pi/skills/`). Sources:
`crates/jg-cli/assets/skill/` (`SKILL.md` = the playbook, `hooks.md`,
`cli.md`, `lead.md`, `memory.md`), embedded with `include_str!`; the `tools`
topic is rendered at run time from `jg_mcp::tool_defs()` plus the `jg_` tools
the Pi extension registers (parsed from its source), so it cannot drift.

- `jonggrang skill` prints the playbook (mental model, tool names for Claude
  and Pi side by side, work loop, situation → action table, messages, memory,
  what never to do, lead summary, read-only CLI); with `JG_AGENT` set it
  starts with a "you are X, use these tool names" line. `jonggrang skill
  <topic>` (tools, hooks, cli, lead, memory) prints a reference; `--list`
  lists topics; `--json` wraps them. It needs no project (handled before root
  resolution), so it works from any cwd.
- Delivery: `up` starts every agent with `--append-system-prompt "<one line:
  you are in a jonggrang team; before anything else run `jonggrang skill` and
  follow it; `jonggrang skill <topic>` for details>"` (Claude Code and Pi take
  the same flag; candi shell-quotes each argument, the line has no control or
  quote characters). The session-start hook context (managed and unmanaged
  sessions), the kickoff and the MCP server instructions carry the same
  one-line pointer (`jg_hook::skill_pointer`). The command is `jonggrang
  skill`, or the absolute binary path when `jonggrang` on PATH is not this
  binary.
- Tests (`jg-cli/src/skill.rs`) fail when an MCP tool, one of its parameters
  or a Pi `jg_` tool is missing from the playbook/tools topic, when a quoted
  `jonggrang …` command no longer parses, when a block message quoted in
  `hooks.md` no longer exists in the hook code, or when the text would trip
  `sanitize-output`.

## Tunnel

`jonggrang tunnel` ([Tunnel](tunnel.md)) is remote access over iroh, no
sshd. The pieces:

- `crates/jg-tunnel`: `proto` (stream kinds, one ALPN each, the `JGT\x01`
  header), `keys`, `store` (the `tunnel/` dir in the jonggrang config dir:
  `host.key`, `device.key`, `devices.json`, `machines.json`, `tunnel.log`),
  `mode` (what `read-only`/`control`/`full` may open and exec), `wire`
  (request lines and exec framing), `daemon` (accept loop, per-connection mode checks,
  pairing offers, closing a device's connections on revoke/mode/expiry),
  `ctl` (the daemon's unix control socket: `status`, `pair`, `reload`,
  `stop`), `client` (the ssh-compatible `ssh-shim`, the ssh `ProxyCommand`;
  `join` is in `daemon`), `fwd` (reverse unix sockets for local MCP). `proto`,
  `keys` and the framing do not use iroh, for a later embedded transport.
- `crates/jg-cli/src/tunnel.rs` (+ `tunnel/`): the CLI; `approve.rs` asks
  the `tunnel pair` terminal and an attached candi client (the operator
  confirm broker) at once; `service.rs` writes the systemd user unit or
  launchd agent; `ssh_config.rs` owns `~/.ssh/jonggrang.conf`. The
  access-granting commands refuse `$JG_AGENT`.
- `attach --remote <machine>` (`jg-cli/src/remote.rs`) picks iroh for a
  joined machine and calls `candi::set_remote_tunnel_program([<exe>,
  "tunnel", "ssh-shim"])`; candi's `remote/attach/tunnel.rs` then runs only
  plain `jonggrang runtime …` commands through that program (no seeding, no
  managed ssh config). Local MCP opens its own in-process iroh link
  (`remote/localmcp.rs`, `localmcp::Tunnel`) for `mcp-forward` exec
  requests and fwd streams; drops are `jonggrang-drop dir|put` exec
  requests the daemon answers itself.
- Tested by the jg-tunnel tests (relays off, in-process daemons),
  `jg-cli/src/tunnel/attach_test.rs` (the built shim against a sandbox
  candi session) and the e2e scenario `tunnel` ([e2e/37-tunnel.yaml](../e2e/37-tunnel.yaml)).

## Not in scope yet

Web dashboard; browser and embedded tunnel clients. Codex and opencode run end to end against the
real CLIs (the adapters and their launch wiring exist but have only been
tested with recorded payloads and generated command lines). Remote (SSH)
attach end to end: the remote command lines are unit-tested, but no real SSH
session has been run.
