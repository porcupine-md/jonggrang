# Changelog

All notable changes to jonggrang are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions
follow [Semantic Versioning](https://semver.org/). How a release is cut:
[docs/release.md](docs/release.md).

## [Unreleased]

### Added

- `jonggrang branch --base BRANCH` and `branch: {base: …}` in
  `jonggrang.yaml`: the branch a new branch starts from. `issues pickup`
  (`--base` too), the bot and the operator tool `branch` use it. See
  [Branches](docs/branches.md#the-base-branch).
- `jonggrang branch list --json` shows each branch's `base`.

### Changed

- `jonggrang branch` warns when a new branch starts from the remote's
  default branch while you are on another one.
- `issues pr` and the bot open the pull request into the branch the work
  started from, not always into the default branch.

### Fixed

- `jonggrang up` without a terminal, and `up --default`, use the global team
  file in a project without its own `jonggrang.yaml`. They wrote the example
  file (lead `claude`) into the project, which then won over the global one.
  `up --dry-run` and `up --config …` do not write it either. See
  [Teams](docs/teams.md).

## [0.54.1] - 2027-01-02

A fix for handed-off tasks: a task put back in the queue no longer keeps
its leases, so any agent, including a freshly restarted one, can claim it
again.

### Added

- `jonggrang task handoff [--note TEXT] [--to AGENT]`, the CLI
  counterpart of MCP `task_handoff`, run as the agent. See
  [Commands](docs/commands.md#hand-a-task-off).

### Changed

- `jonggrang task retry` on a queued task that still holds leases
  releases them so the task can be claimed, instead of refusing. On a
  queued task with no leases it is still refused.
- The board releases leases still held by a queued task each round and
  logs it as a `lease.healed` event, so a project upgraded from an older
  release recovers on its own. `jonggrang doctor` suggests `task retry`
  for such a task instead of cancelling it. See
  [Guards](docs/guards.md).

### Fixed

- After `task_handoff` and the board's fresh restart of the worker, the
  task showed as queued, but `task_next` answered "no task ready" for
  every agent, and `jonggrang lease list` still showed its leases held by
  the old worker. A queued task now never holds a lease: handoff, an
  agent stopped, forgotten or marked gone, the watchdog and a review
  rejection all release the task's leases in the same step. Files a
  handed-off task changed and has not committed stay parked for it, so
  no other task can take them over.
- A worker restarted with a fresh session could not reclaim the task it
  had just handed off while another worker merely looked free, even one
  unable to take that task. It is now offered to other agents first and
  goes back to its giver when the giver has nothing else to claim.
- A freshly relaunched agent inherited the old session's context reading,
  so `task_next` refused it until its first heartbeat. A fresh launch now
  starts with no context reading.

### Known issues

- A CLI handoff outside a git repository parks no files.
- macOS binaries are not signed yet.

## [0.54.0] - 2027-01-02

Terminal views stay still: reading an agent's screen over the operator
API no longer scrolls a full-screen agent, and a second viewer can
follow the size of the main one instead of resizing its panes. Operator
clients can title the tabs and panes they open, see how many permission
prompts are stacked, learn why `jonggrang mcp --operator` failed to
start, and get real login checks for every harness.

### Added

- `tab_create`, `pane_split` and `pane_open_shell` take an optional
  `name`, which titles the new pane (and the new tab, for `tab_create`
  and `pane_open_shell`). `pane_list` returns it as `name` and `title`.
  A host whose candi cannot rename panes answers `unsupported:`; the
  pane is still opened, untitled. See [Operator MCP](docs/operator-mcp.md).
- The Rust SDK's `NeedsInput` carries `pending`, the number of stacked
  permission prompts, and keeps unknown fields in an `extra` map (as
  does `PromptOption`), so newer hosts' fields are not dropped. The
  TypeScript and Python SDKs return it as part of `team_status`.
- `harness_status` and `host_info` report `logged_in_source`
  (`credential_file`, `env`, `none` or `unknown`) next to `logged_in`.
  `logged_in` now comes from real local checks: Claude's credential
  file, keychain or API-key variables; Codex's `auth.json` with a token
  or its API-key variables; pi and opencode `auth.json` with at least one
  provider, or provider key variables. pi and opencode no longer report
  `unknown` when they can tell. Only presence is checked: no secret is
  read out, logged or sent, and no network call is made. See
  [Teams](docs/teams.md#login-status).
- `jonggrang mcp --operator` startup failures are machine-readable.
  Before exiting, the server prints a human line, a `hint:` line and one
  JSON line `{"jonggrang_error": {"code", "message", "hint"}}` on stderr,
  and exits with a distinct status per code, from 80 to 88 (`no_project`,
  `not_found`, `not_running`, `version`, `mode`, `config`, `auth`,
  `usage`, `internal`). The Rust SDK's stdio transport returns it as
  `Error::Startup`. See
  [Operator MCP](docs/operator-mcp.md#startup-failures).
- `jonggrang attach --follow-size` opens a view that never takes a tab's
  size away from another client; alone, it sizes the tab as before. The
  tunnel's terminal stream always attaches this way. See
  [Sessions](docs/sessions.md#a-second-view---follow-size).
- `jonggrang runtime pane read --scroll-history` and `agent read
  --scroll-history` (candi `pane.read` / `agent.read` with
  `scroll_history: true`) pull a full-screen agent's history on purpose.

### Changed

- Reading a full-screen agent (`pane_read`, candi `pane.read` and
  `agent.read`) returns only its screen by default. Before, asking for
  more lines than the screen made candi scroll the idle agent up and back
  down to harvest its history, which repainted the agent and made every
  view of it jump, once per read. A client polling `pane_read`, such as
  a desktop view, made the candi TUI jump continuously. Pass
  `--scroll-history` (`scroll_history: true`) to get the old behaviour,
  or use `agent_transcript` for the history. See
  [Agent control](docs/agent-control.md#reading-history-never-scrolls-an-agent).
- `pane_open_shell` for a project whose candi session has no workspace
  now answers with code `not_running` instead of `internal`. Other
  operator errors that describe a condition the user can fix now carry
  their own code (`not_running`, `not_found`, `invalid_args`,
  `conflict`, `refused` or `unsupported`) instead of `internal`.
- `jonggrang mcp --operator` with a `--project` that does not exist, or
  with a global team file that is not valid YAML, now stops with a
  startup error instead of starting with an empty scope.

### Fixed

- A second client attached to a session at another size (for example a
  desktop terminal view) flipped the tab's pane sizes on every keypress,
  and each resize made every agent in the tab repaint its whole screen,
  so the view jumped up and back down whenever a prompt or message
  arrived. Clients attached with `--follow-size`, including the tunnel's
  terminal stream, no longer take the tab's size.
- candi `pane.split` given `pane_id` (the spelling every other pane
  method uses) ignored it and split the focused pane, so a pane split in
  a background tab landed in the focused tab. `pane_id` is now accepted
  as an alias of `target_pane_id`; the new pane goes into the split
  pane's own tab and focus is unchanged. The CLI and the operator
  `pane_split` were not affected.

### Known issues

- The TypeScript and Python SDKs' stdio transports do not parse the
  startup-failure JSON line yet.
- Hosts still running an older candi keep jumping on `pane_read` until
  they are updated to this release.
- macOS binaries are not signed yet.

## [0.53.1] - 2027-01-02

Two fixes: the operator's interactive terminal accepts Enter and other
whitespace-only input, and the board no longer nudges an idle worker
toward a task that `task_next` would refuse.

### Fixed

- Operator `pane_write` with `encoding: "utf8"` refused a lone `"\r"`
  (Enter), `" "`, `"\t"` or any other whitespace-only `data` with
  "missing required argument `data`", because the argument was trimmed
  before the check. `data` is now passed byte-exact, never trimmed, in
  both `utf8` and `base64`; only a missing or empty string is refused.
  Operator `pane_send` and `pane_keys` already kept whitespace.
  See [Operator MCP](docs/operator-mcp.md).
- The board's "There is a ready task for you: call task_next" nudge used
  its own copy of the claim rules, so it fired for tasks that only
  waited on a lease held by another task (or that the worker could not
  take), and `task_next` then answered that no task was ready. The nudge
  and `task_next` now share one readiness rule (deps done, role, harness
  kind and profile match, paths not leased by another task, not reserved
  or handed off away from the worker, no pending fresh restart). A
  worker is nudged again only when its set of claimable tasks changes,
  and two workers are no longer nudged in the same round toward tasks
  whose paths overlap. See [Teams](docs/teams.md#nudges).

### Known issues

- macOS binaries are not signed yet.

## [0.53.0] - 2027-01-01

`--ask` now really asks: Claude workers no longer run filesystem Bash
commands silently, and a restarted worker keeps asking. An operator
client reaches the agents and candi tools of every running project
whatever session its connection was opened on, sees stacked permission
prompts, gets an interactive terminal, typed results and machine error
codes, and more events. The operator protocol version did not change:
the new tools, arguments, fields and events are additions on the wire.
The SDKs have breaking changes, listed under Breaking (SDKs).

### Security

- Under `jonggrang up --ask`, Claude Code workers could run filesystem
  Bash commands in the project (`mkdir`, `rm -rf`, …) with no prompt,
  because `--ask` launched Claude with `--permission-mode acceptEdits`,
  which auto-approves them. Fixed: `--ask` now launches Claude with
  `--permission-mode default` plus a per-run `--allowedTools` that
  allows only edits inside the project (`Edit(/<root>/**)`) and, by
  default, jonggrang's own MCP tools; every other Bash command, other
  MCP servers' tools and edits outside the project (or in `.claude/`
  and `.git/`) ask. Codex under `--ask` uses `--ask-for-approval
  untrusted` instead of `on-request`. No harness's PreToolUse hook reply
  grants a permission. What `--ask` prompts for, per harness, is in
  [Security](docs/security.md) and [Agents](docs/agents.md).
- `--ask` was lost when a worker restarted: the board's fresh session
  after `task_done` (and the other relaunches) came up with bypass
  permissions on. Fixed: the mode is recorded in the ledger (for the
  team at `up`, for each agent at every launch) and kept by every
  restart path: fresh session after a task, context restart, restart on
  a new binary, watchdog reclaim, `agent restart` / `agent add` from the
  CLI, the lead's tools and the operator API, and autoscale. A restart
  never escalates to full automation. `up` keeps a recorded `--ask`
  until `jonggrang down`; the new `up --yolo` drops it. `team_status`
  `permission_mode` shows the launch's mode after a restart.

### Added

- `--ask`: jonggrang's own MCP tools (`mcp__jonggrang__*`) are
  pre-allowed for Claude agents, on the launch command line for that run
  only (never in `~/.claude`), so they no longer prompt once per tool
  per agent. Team key `ask.allow_jonggrang_tools` (default `true`;
  `false` restores the prompts), readable through the operator's
  `team_get` (`team.ask`) and not settable remotely.
- Stacked permission prompts: hook calls are matched by `tool_use_id`
  and tracked in flight, so parallel tool calls that stack prompts show
  as `needs_input` with `pending: N` (in `team_status` and the
  `agent.state` detail) instead of staying `working`. A pane-scan
  fallback reads the screen of an agent that has been `working` with
  quiet hooks for 20 s (at most once per 10 s) and sets `needs_input`
  (`options_source: "pane"`) when a prompt is on screen.
- Operator interactive terminal: `pane_open_shell` (a shell pane, with
  `cwd`), `pane_write` (raw bytes) and `pane_resize` (locks the pane's
  size until it closes). Panes the connection opened itself take
  `pane_send`, `pane_keys`, `pane_write` and `pane_close` with no
  confirm; the local user's own panes keep the confirm and are never
  resized remotely.
- Typed SDK results: output schemas in the spec for `files_list`,
  `grep`, the `git_*` read tools, `host_info` and `session_*`,
  generated as Rust structs, TypeScript interfaces and Python
  TypedDicts. `host_info` reports `uptime_secs` on macOS too.
- Structured operator error codes: every JSON-RPC error and tool error
  result carries `data.code` (`not_found`, `refused`, `confirm_denied`,
  `confirm_timeout`, `confirm_nobody`, `not_running`, `unsupported`, `mode`,
  `invalid_args`, `conflict`, `busy`, `internal`), listed as
  `operator.error_codes` in the spec and exposed by every SDK
  (`Error::code()` in Rust, `.code` in TypeScript and Python). The
  message text is unchanged.
- Operator `ping` tool (read-only): `{server_time_ms, version}`, to
  measure latency.
- Events: `project.opened` / `project.closed {project, session,
  workspace}` when a project's team starts or stops in scope, and
  candi's own toasts as `host.notify` with `source: "candi"` (the
  operator's `notify` tool is `source: "notify"`), one line per toast.
  `gate_log` falls back to the last 64 KiB of the task's gate output
  kept in the ledger (`source: ledger`) when the log file is gone, e.g.
  for a gate run in another checkout.
- `jonggrang machine install <ssh-target> [--version X] [--json]`:
  install or update jonggrang as `~/.local/bin/jonggrang` on another
  host over ssh, copying this binary when the OS/arch and version match
  or downloading the release for the host, checked against
  `SHA256SUMS`. It never downgrades without `--version`. Local only:
  never offered over the operator API.
- Lite tunnel multiplexing: a lite connection can carry several streams
  (negotiated in the handshake), so detaching a terminal or closing a
  pane stream closes only that stream, as over iroh. The Rust SDK shares
  one multiplexed connection per device and host.

### Changed

- Operator agent-scoped calls (`agent_interrupt`, `agent_prompt`,
  `agent_stop`, `agent_restart`) resolve the candi session from the
  agent's project, not the connection's own session, and fail with
  `not_running` (`not running: project <p>'s candi session <s> is
  stopped …`) when that session is stopped.
- `workspace_*`, `tab_*`, `layout_get`, `notify`,
  `notifications/mark_seen` and `candi_call` take `session` / `project`.
  With neither, they (and an unfiltered `events_wait` /
  `events/subscribe`) use the connection's own session when it runs,
  else the one running session of a project in scope, else a
  `not_running` error naming the candidates.
- Agent state goes `idle` (detail text `interrupted`) within a few
  seconds of `agent_interrupt` or esc, from the harness's interrupt
  marker in its transcript (Claude Code, Codex, Pi), instead of staying
  `working` for 20 s or more.
- An agent stays `working` while a tool call is in flight (a PreToolUse
  without its PostToolUse, for up to 30 minutes), so a long Bash command
  no longer shows `idle`. After 30 minutes with no hook activity, no
  busy pane and no prompt on screen, the state goes `idle` with text
  `no hook activity`.
- **Breaking** for clients that read the field: `pane.process`
  `exited` events no longer carry `exit_code` (it was always null: the
  shell reaps foreground jobs).

### Breaking (SDKs)

- Rust, TypeScript and Python: `files_list`, `grep`, `git_status`,
  `git_log`, `git_branches`, `git_diff`, `host_info` and the
  `session_*` tools return typed results (Rust structs, TypeScript
  interfaces, Python TypedDicts) instead of `Value` / `JsonValue`.
- Rust: `Error::code()` for a tool error returns the stable code (e.g.
  `not_found`) where it used to return the finer one (e.g.
  `project_not_found`); the finer one is now the new `detail` field.
  `Error::Tool` gains `detail` and `Error::Rpc` gains `host_code`, which
  breaks exhaustive struct patterns.
- `jonggrang-sdk-core`: the lite `Hello` and `Reply` gain a `flags`
  field, and `Record` gains the `Open`, `StreamData` and `StreamClose`
  variants, which breaks struct literals and exhaustive matches.

### Docs

- [Security](docs/security.md#--ask-mode) and
  [Agents](docs/agents.md) say exactly what `--ask` prompts for per
  harness, that it is kept across restarts, and cover stacked prompts,
  tool calls in flight and interrupted turns.
- [Operator MCP](docs/operator-mcp.md) covers the interactive terminal,
  session resolution, error codes and cursor retention (the last 32
  cursors per server process); [Protocol](docs/protocol.md#lite-multiplexing)
  covers lite multiplexing; [Remote](docs/remote.md#installing-jonggrang-on-the-host)
  covers `machine install`.

### Known limits

- opencode transcripts stay `supported: false`.
- The Codex `untrusted` ask mode was not tested against a real codex.
- Under `--ask`, Claude's own read-only Bash commands (`ls`, `cat`,
  `date` …) still run without a prompt, and user allow rules in
  `~/.claude` or the project's `.claude` settings still skip prompts.
  Pi and opencode have no permission prompts, so `--ask` adds nothing
  there.
- Project events come up to ~2 s late.
- The Python and TypeScript lite transports do not multiplex yet.
- The gate output the ledger keeps for `gate_log` (the last 64 KiB per
  task) is stored unredacted, like the gate log files; secrets are
  redacted only when it is read.

## [0.52.0] - 2027-01-01

An operator client now sees what an agent is asking and what it is doing
(the real answer options, the tool call behind a prompt, the last tool
used, the live model and permission mode), can answer lease requests and
read a task's commit and gate result, and gets concurrent calls, pushed
events and pane streams over stdio, with stdio transports in the Rust,
TypeScript and Python SDKs. The operator protocol version did not
change: the new tools, fields, methods and events are additions.

### Added

- `needs_input` carries `kind` (`permission`, `question` or
  `trust_folder`), `tool` and `target` (from the agent's last
  PreToolUse: e.g. `Bash` and the command's first line, redacted and
  capped), `options: [{key, label}]` with `options_source: "pane" |
  "fallback"`, and `dialog`. The board's pane scan reads the real rows
  of the prompt (four for Claude Code's Bash prompt, including No) and
  detects startup dialogs such as Claude Code's trust-folder prompt,
  which produced no `needs_input` before. `answer_keys` stays, deprecated,
  as the keys of `options`. In `team_status` and `agent.state` events.
- Operator API: lease requests. `lease_requests {project?}` (read-only)
  lists the open requests; `lease_release {task, glob, commit?}` releases
  a lease for its holder with the agent-side rules (files the task
  touched are refused unless `commit: true`, which asks a confirm);
  `lease_keep {request_id, reason}` declines and tells the requester.
  Events `lease.requested`, `lease.released`, `lease.kept`.
- Operator API: task detail. `team_status` tasks gain `claimed_at`,
  `commit` and `files` (count of touched files); `task_get` gains
  `commit` and `gate {passed, at, summary}` (the last gate run).
- Agent activity: `last_tool {name, input_summary, at, added, removed}`
  from the hooks of every harness (line counts for edit/write tools), in
  `team_status` agents and every `agent.state` event; a tool call alone
  pushes `agent.state` at most once a second per agent.
- Live model: `model` in `team_status` and `agent.state` follows the
  model the agent really runs (after `/model`, read from its transcript),
  with `launch_model` kept separately, and `context_budget` and the
  watchdog thresholds follow it. New `permission_mode` (Claude Code's
  `default` / `acceptEdits` / `plan` / `bypassPermissions`, from its hook
  payload; null for other harnesses). A change pushes `agent.state`.
- Stdio operator (`jonggrang mcp --operator`): requests are answered
  concurrently (8 workers, replies matched by id, writes serialized per
  project), so a pending `events_wait` no longer blocks other calls;
  `notifications/cancelled` ends a pending `events_wait`.
  `events/subscribe` pushes work over stdio, and new `pane/subscribe`,
  `pane/unsubscribe` and `pane/output` notifications (snapshot, data,
  resize, exit, lagged, error) stream a pane, advertised as the
  experimental capability `jonggrang/pane`. The e2e scenario
  `native-client-api` runs the stdio path.
- SDKs: a stdio transport that spawns `jonggrang mcp --operator` in Rust
  (`Operator::stdio`, `OperatorCommand`, feature `stdio`, on by default;
  `Operator::pane_stream`), TypeScript (Node only) and Python (asyncio),
  with the same push events and pane-stream API as their other
  transports.
- `agent_transcript` reads Pi agents' session logs; `harness_status`
  reports `transcript: true` for Pi.

### Changed

- `task_split`: tasks that depend on the split task (and are not done or
  cancelled) now also wait for its new parts, so a release task can no
  longer start before split-off work lands. Recorded as a
  `task.deps_added` event and named in the split reply and the lead's
  board line.
- The operator's `task_list` answers `[]` when there are no tasks,
  instead of the text "no tasks" (the agent-side tool keeps the text).

### Docs

- [Peers](docs/peers.md) and [Tunnel](docs/tunnel.md) rewritten as user
  documentation; their design material moved to published
  [design notes](docs/design/README.md).
- Every page swept for stale planning and status wording, cross-links
  fixed, and the illustrations corrected (the peers diagrams no longer
  say "planned" or show a `--transport` flag that does not exist).
- The README is a short front page linking to docs/, and the
  jonggrang.dev landing page was refreshed.
- [Agents](docs/agents.md), [Operator MCP](docs/operator-mcp.md),
  [Protocol](docs/protocol.md), [SDKs](docs/sdk.md) and
  [Agent transcripts](docs/transcript.md) cover the above.

### Known limits

- opencode transcripts stay `supported: false`: opencode keeps sessions
  in a SQLite schema that changes too often to read reliably.
- Pane-read options arrive a board round after the hook, so a client
  sees a `fallback` `agent.state` first; without a running board they
  stay `fallback`.
- A new live model shows after the first assistant turn on it.
  `status --json` still shows the launch model.
- A cancelled call other than `events_wait` still runs to the end; only
  its reply is dropped.

## [0.51.0] - 2027-01-01

One operator connection now reaches the panes of every candi session in
its scope, so an app that shows every project on a machine needs only one
connection. The operator protocol version did not change: the new
arguments and fields are additions, and a bare pane id with no session
still means the operator's own session.

### Added

- Operator API: panes across candi sessions. Every pane carries `session`
  and `qualified_id` (`<session>/<pane>`, e.g. `jg-api/w1:p1`; bare pane
  ids repeat across sessions). Its `id` stays bare in the operator's own
  session and is the qualified id in any other, so it always works passed
  back. Every pane tool (`pane_read`, `pane_send`, `pane_keys`,
  `pane_split`, `pane_close`, `pane_focus`, `pane_zoom`, `split_resize`)
  takes either form.
- `pane_list`, `pane_read`, `pane_send` and `pane_keys` take `session`, or
  `project` (the candi session that runs it). `pane_list` gains
  `all_sessions: true`: every session in scope, the own one first, with
  `unreachable: [{session, error}]` for a session it could not reach.
- `events_wait` and `events/subscribe` take `session` (or a qualified
  `pane`, or a single `project`) to watch that session's candi events;
  those events carry `session` and qualified pane ids. The pane stream
  takes a qualified id as its `pane`.
- Scope: the operator's own session, the sessions running a project in
  its scope (the rules of `projects_list`), and sessions the operator
  config allows (`operator.sessions` / `--allow-session`). The user's
  other candi sessions (e.g. `default`) appear only when allowed; anything
  else is refused with `session <name> is outside this operator's scope`.
  Another session's candi socket is dialled on first use and cached.
- In every SDK (Rust `PaneListArgs`/`PaneInfo`/`EventFilter.session`, C,
  TypeScript `events({session})`, Python `events(session=...)`), and in
  the e2e scenario `native-client-api` with a second sandbox session.

### Docs

- [Operator MCP](docs/operator-mcp.md#panes-in-other-sessions): new section
  "Panes in other sessions"; [SDKs](docs/sdk.md).

### Known limits

- A cached socket to another session is dropped only when a call on it
  fails; the next call dials again.
- A cursor from a wait on another session starts over (`reset: true`)
  when reused for a different session.

## [0.50.0] - 2027-01-01

The desktop P0 APIs: an operator client can read an agent's transcript,
see whether it is working or waiting for an answer, queue prompts for a
busy agent, interrupt it, and check which harnesses are installed. Each
agent's context budget now follows its model's real window. The operator
protocol version did not change: the new tools, fields, events and error
code are additions.

### Added

- Operator API: `agent_transcript {agent, project?, after?, limit?}`
  (read-only) reads an agent's harness session log (Claude Code, Codex)
  into structured events (user, assistant, tool_use, tool_result,
  permission_request, system) with a cursor, so `after` returns only new
  lines. Every text is redacted with the secrets filter and capped at
  4 KiB (`truncated: true`); thinking blocks are skipped; only the log
  jonggrang's own hooks recorded for that agent is read. Another harness
  returns `supported: false`, not an error. A new push event
  `agent.transcript` (agent and new cursor, not the text) arrives
  through `events/subscribe` and `events_wait` when the log grows. Format:
  [Agent transcripts](docs/transcript.md).
- Agent state from the harness hooks: `working`, `needs_input` (the
  question and, for a permission prompt, its answer keys), `idle`,
  `blocked` or `failed`, one row per agent, with an `agent.state` event on
  each change. Claude Code gets a `Notification` hook (`jonggrang hook
  notification`). `team_status` agents gain `state`, `state_since` and
  `needs_input: {text, answer_keys}`. See [Agents](docs/agents.md) and
  [Architecture](docs/architecture.md).
- Prompt queue for busy agents: `agent_prompt` gains `queue` (the
  default while the agent is working or needs input) and `answer`, and
  returns `{queued_id, position}`; the board types the prompt once the
  agent is idle or blocked (an answer also while it needs input), in
  order and at most once, across board restarts. New control tools
  `agent_prompt_list`, `agent_prompt_cancel {id}` and
  `agent_prompt_send_now {id, interrupt?}`; events `agent.prompt`
  (queued, delivered, cancelled, dropped). A removed agent's queue is
  dropped with a `jonggrang` note to each sender.
- Operator API: `agent_interrupt {agent}` (control) sends esc to the
  agent's pane, as `pane_keys` would.
- Operator API: `harness_status` (read-only) reports, per harness
  (claude, codex, pi, opencode), whether it is installed, its path and
  version (`--version`, 5 s timeout, cached 10 minutes) and `logged_in`
  (`true`, `false` or `"unknown"`), decided only from the presence of a
  credential file or keychain entry, never its contents. `host_info`
  summarizes it and gains `path`, the jonggrang binary's canonical path.
- Operator API: `team_status` agents carry `context_tokens` and
  `context_budget` (null when unknown), as `jonggrang status --json`
  does. In every SDK (Rust `AgentSummary`, C, TypeScript, Python), with
  all the tools above.
- `jonggrang link send --root OTHER name MESSAGE` to an agent of another
  project on this machine, for example its `lead`. See
  [Messages to another project](docs/commands.md#messages-to-another-project).
- e2e scenario `agent-conversation`: transcript with cursor and push,
  state working → needs_input → idle, the prompt queue (cancel, send-now,
  each prompt typed exactly once), interrupt, `harness_status`, and
  `link send --root` between two projects both ways.

### Changed

- The context budget comes from each agent's model instead of a fixed
  200k: an explicit `context_budget` in `jonggrang.yaml` or
  `JG_CONTEXT_WINDOW` first, then a window the harness reports, then the
  model id (a `[1m]` or `-1m` suffix means 1M), then the next known window
  above the largest prompt seen, else 200k. `jonggrang status`, the board,
  `team_status`, the watchdog (`restart_fresh_above`), checkpoints and the
  handoff guard all use it. See [Project config keys](docs/config.md#context-budget).
- Operator: a tool that forwards a candi method the host's candi does not
  know (for example `pane.mark_seen` against an older host) now fails
  with `unsupported: this host's candi (<version>) lacks <method>;
  upgrade jonggrang on the host` (new error code `unsupported`) instead of
  serde's list of every method.

### Fixed

- `context_used` above 1.0 (e.g. 1.26 for 252k tokens on a 1M model) and
  fresh restarts and handoff guards firing far too early on 1M-context
  models. An inferred budget never reports more than 100 %.
- `jonggrang link send --root OTHER lead …` from a lead was refused as
  "cannot send a message to yourself": the self check compared names
  only. A sender from another project is now stored as
  `name@<its project>`, resolved in its own ledger, and cannot pose as
  one of the target project's agents.
- A queued prompt now reaches an agent whose state is `blocked`.
- Tests: the candi clipboard test
  `clipboard_forking_wl_copy_preserves_successful_owner` failed in CI
  (`owner pid: NotFound`): its fake `wl-copy` is now run as `/bin/sh
  <script>` (no exec of a just-written file), and the test checks the
  result before polling for the owner file. The `clean` and tunnel
  attach tests failed the same way ("Text file busy") and now write their
  helper scripts once, without keeping the write fd open.

### Docs

- New pages [Agents](docs/agents.md) (the prompt queue) and
  [Agent transcripts](docs/transcript.md).
- [Operator MCP](docs/operator-mcp.md): the new tools, and which tools
  need `project` and when. [Protocol](docs/protocol.md): the new event
  kinds. [SDKs](docs/sdk.md), [Teams](docs/teams.md),
  [Project config keys](docs/config.md) (context budget),
  [Validation](docs/validation.md), [e2e](docs/e2e.md).

### Known limits

- Claude Code rarely logs permission prompts in its transcript; the
  `Notification` hook is the reliable source. Claude's permission answer
  keys are the fixed 1/2/3 (the hook payload carries none). Codex has no
  approval hook: its `needs_input` only comes from a turn that ends in a
  question.
- `failed` is derived on read (agent gone while it holds a task); exit
  codes are not recorded.
- A prompt left `delivering` by a board that died is settled as
  delivered, not retried: it may be lost, never duplicated.
- `harness_status` can take up to 5 s per harness that does not answer
  `--version`. `logged_in` is presence-only, so pi and opencode without an
  auth file report `"unknown"`.
- `host_info.path` shows the home directory in every mode, read-only
  included.
- Only the `[1m]` / `-1m` model suffixes are known; other large-window
  models reach 1M through the step-up rule. Current Claude Code hook
  payloads report no window.
- `link send --root` is CLI only: the MCP `link_send` has no root.

## [0.49.0] - 2027-01-01

Peers are complete ([Peers](docs/peers.md), status: complete): a revoke
now reaches a peer that is offline, undelivered envelopes expire, agents
can be shared with a peer, the board has a peers view, and peer state is
in the operator API and every SDK. The operator protocol version did not
change: the new tools and fields are additions.

### Added

- Peers: `jonggrang peer scope <peer> --agents on|off` (default off) lets
  that peer see, for the projects in its scope, our agents' names, roles,
  status and current task id (no titles or pane output beyond what its
  board scope already allows). It syncs live like mode and scope (hello
  and `mode` envelope; `mode_changed` in `peer log`) and is served through
  the existing board-read limit (30 a minute per peer). On the other side,
  `link_list` and `jonggrang link list` show `<agent>@peer` rows,
  `jonggrang status --peers` shows their role, status and task, and `peer
  list` shows `+agents` (JSON `agents` / `received_agents`). A peer on an
  older build reads as not sharing.
- Peers: undelivered outbox envelopes expire after `peers.outbox_expiry`
  in `jonggrang.yaml` (default `7d`; forms such as `12h`, `90m`, `2w`,
  `1h30m`; `0` or `never` turns it off). An expired row is marked
  `expired` (event `peer.expired`) and the sender gets a message from
  `jonggrang` naming the message or task offer and the peer. An expired
  task offer ends its proxy task as blocked ("offer expired: <peer> was
  unreachable for …"), so a `task_wait` on it wakes. `link_list` (MCP and
  CLI) gains an `expired` count. The tunnel daemon sweeps at most once a
  minute. New page [Project config keys](docs/config.md).
- Board: a read-only **peers** view (`p`, rebindable as the `peers`
  action in `[board.keys]`; key and hint only when this server has a
  peer): one row per peer (mode, transport, online, queued/expired,
  state, scope, shared agents), proxy tasks to and from peers, and the
  last 12 `peer log` lines. See [Keybindings](docs/keybindings.md#peers-view).
- Operator API: `peer_log {limit, offset}` and `link_list {project}`
  (read-only), and `link_send {to: "name@peer", message}` (control; peer
  addresses only, local agents are refused). `peer_list` takes an
  optional `project` and then adds that project's message counts
  (queued/delivered/refused/expired) and the peer's shared agents. A
  project-scoped operator sees only peers that share one of its projects,
  in all four tools. In every SDK (Rust, C, TypeScript, Python).
- e2e scenario `peers-lifecycle`: agent sharing on/off, operator
  `peer_list`/`peer_log`, outbox expiry (jonggrang notice, proxy blocked)
  and a revoke delivered to an offline peer by the retry loop.

### Changed

- Peers: `peer remove` of a peer that is offline now reaches it. The
  removed peer keeps a pending revoke with its last known addresses; the
  tunnel daemon dials it (iroh, then lite) and delivers the revoke,
  retrying from 30 s, doubling up to 1 h, until the peer acks or 7 days
  pass. The peer applies it as it would over a live link (`revoked by
  peer`, its outbox for us dropped, waiting senders told). Until then our
  `peer list` shows `removing (revoke pending)`; `peer log` records
  `revoke_sent`, `revoke_retry`, `revoke_acked` and `revoke_gave_up`.
  Pairing the same peer again cancels the pending revoke. Rows removed by
  older builds are never dialed.
- Peer trust changes (`peer mode`, `peer scope`, `peer scope --agents`)
  are listed as never remote in the API's "Feature → API" table, with
  pairing and revoke: they set what another server may do here.
- Changing agent sharing closes and reconnects the live link, as a scope
  change does.

### Fixed

- Peers: a refused envelope's `refused` status and the `jonggrang`
  refusal message to the sender are now written in one transaction, so a
  reader that sees `refused` also sees the notice (a macOS CI flake).
- macOS: `jonggrang clean`'s automatic prune skipped whenever any
  cargo or rustc ran on the machine (for example the test runner); it now
  counts only processes of this project (cwd via one batched `lsof`, or
  a command line naming the project), stays fail-safe when there is no
  `lsof`, and the skip reason says what it saw (e.g. `cargo 42 (cwd
  /x)`). This fix is in the v0.48.0 tag but was missing from its notes.
- Tests: the peer tasks test waited for a proxy's status but not its
  result, and the tunnel tests could fail to spawn `jonggrang` while a
  concurrent build relinked it (also in the v0.48.0 tag).

### Docs

- [Peers](docs/peers.md): status complete, a "What shipped" section, the
  remaining items framed as open design questions, the client decision
  (browser and SDK clients read peer state and message peers' agents,
  but never pair, revoke or change trust).
- [Release](docs/release.md): the ESP32 lockfile step names all six
  packages to bump by hand.

### Known limits

- The revoke retry backoff has no config knob; `peers-lifecycle` waits
  for the real first retry (about 2 minutes in all).
- An envelope can go out up to a minute past its expiry (counts already
  report it as expired). Without a running tunnel daemon, rows are only
  counted as expired, not marked, and no notice is sent. Reply envelopes
  jonggrang itself queued get no notice when they expire.
- `link_list` reads shared agents live: up to about 5 s per sharing peer
  that does not answer. Quitting the board can wait for one such read.
- A scoped operator never sees a `removing (revoke pending)` row.

## [0.48.0] - 2026-12-31

The operator protocol version did not change: the new pane stream, frame
tags, `events/subscribe` and error codes are additions that older clients
ignore or must opt into.

### Added

- **Peers: two jonggrang servers talk both ways** ([Peers](docs/peers.md),
  status: partial). Over iroh by default (mDNS on the LAN, direct, relay),
  or lite (`--lite ADDR --host ID`) for a LAN or VPN address.
  - Pairing with one code and a yes on each side: `jonggrang peer invite`
    / `peer add` (ticket, or a `jonggrang://pair` URI with `peer=1`); `peer
    list`, `mode`, `scope`, `rename`, `remove`, `log`; `--as NAME` picks
    the name you are known by on the other side. The commands that change
    peers refuse to run for an agent. A decline shows `declined`.
  - Messages across servers: `link_send` (and `jonggrang link send`) to
    `name@peer`, `*@peer` or `name@peer/project`. Bodies are redacted and
    capped at 64 KiB, queued in the project ledger and delivered when the
    peer is reachable (events `peer.queued`, `peer.delivered`,
    `peer.refused`; a refusal comes back as a message from `jonggrang`).
    The receiver sees `From "name@peer"`. `link_list` and `jonggrang link
    list` show one row per peer with its counts.
  - Delegated tasks: a lead's `task_add {board: "@peer"}` (needs control on
    the peer) becomes an offer there that waits for `peer accept` / `peer
    refuse` (or `peer_tasks: auto`), then runs as a normal local task.
    The sender keeps a proxy task `id@peer`; `task_wait` and `task_get`
    (and `jonggrang task get id@peer`) show its status, commit, files, gate
    result and learnings.
  - `jonggrang status --peers`: each peer's board in the scope it grants
    you, proxy tasks, and offline peers with last seen and queued count.
  - Mode and scope changes reach the other side live (hello and a `mode`
    envelope; `mode_changed` in `tunnel.log`).
  - A peer key cannot open term, exec, ssh, candi, fwd or operator
    streams, and a tunnel device key cannot open the peer stream. `peer
    remove` closes live links; a peer that was offline learns it was
    removed on its next dial and stops redialing.
  - e2e scenarios `peers-iroh`, `peers-lite` and `peers-tasks`.
- Operator API `host` group, read-only: `peer_list`, `peer_status`,
  `tunnel_status` (never the ticket), `tunnel_devices` (control and full),
  `autostart_status`, `disk_status` (what `jonggrang clean` would free, and
  free disk space) and `settings_get` (`resume_agents`, `jonggrang open`'s
  link policy), in every SDK.
- A "Feature → API" table in the [API reference](docs/api.md#feature--api)
  (`operator.features` in the spec): every feature, its tools, and what
  stays local and why.
- **Pane stream** (`jonggrang/pane/1`, iroh and lite): watch one pane live,
  a snapshot (size, cursor, scrollback, screen as ANSI rows) then its raw
  output, resizes and exit. Read-only devices may watch; watching never
  resizes the pane. SDK: `Session::pane_stream`. See
  [Client protocol](docs/protocol.md).
- The lite transport also serves the term and pane streams
  (`Session::terminal` and `Session::pane_stream` over lite).
- `initialize` returns the device's grant (mode, session, projects,
  device); tool errors carry a machine-readable code (`Error::code` in the
  Rust SDK, typed errors in TypeScript and Python). New tool `host_info`.
- **Server-push events**: a client that opts in at `initialize` calls
  `events/subscribe` and gets `notifications/jonggrang/events` instead of
  long-polling; an unknown cursor answers `reset: true`. `events_history`
  returns recent ledger and host events; `events_wait` takes `projects`.
  Ledger events carry `data.delta` (the task, its leases, the agent), and
  `ci.*` and `notify.*` events are forwarded. The SDKs' `events` use push
  when offered and surface a reset. New tool `gate_log`.
- Program status in the API: `pane_list` shows `program_status` (OSC 7501,
  agent status or the foreground process) and `unseen`; events
  `pane.program_status_changed`, `pane.output`, `pane.process`,
  `pane.title`, `pane.cwd`.
- Layout tools: `layout_get` (a tab's split tree), `split_resize`,
  `tab_rename`, `tab_move`; events `layout.changed` and `tab.moved`.
- `pane_read` takes `ansi` and `offset` (page back through the history).
- Files and git tools: `files_list`, `grep`, `git_status` (with untracked
  files), `git_log`, `git_branches`.
- Session tools: `session_create`, `session_rename`, `session_kill`
  (always confirmed in control mode), and `jonggrang runtime session
  create|rename`.
- `mark_seen` (panes and toasts) and the `host.seen` event;
  `workspace_list` shows each workspace's git `branch`.
- `review_list`; typed results in the SDKs, and agent summaries with
  task, harness, model and usage.
- **Push webhook** (opt-in, `operator.webhook` in the global team file):
  one signed JSON POST per needs-you event (`task.blocked`, `task.done`,
  `task.failed`, `confirm.pending`, `program.blocked`, `program.error`).
  See [Notifications](docs/notifications.md#webhook).
- SDK pairing progress and cancel (`PairProgress`, `PairCancel`); lite
  addresses saved in `machines.json`.
- The Rust SDK example `native` and the e2e scenario `native-client-api`:
  the calls a native desktop client makes, over iroh and lite.
- Files and git control tools: `git_diff` (structured, paged) is
  read-only; `git_stage`, `git_unstage`, `git_commit` and
  `git_branch_switch` need control mode (commit and switch ask on the
  host, switch refuses a dirty tree).
- `pane_keys` lists every key name it accepts (in its description and as
  `key_names` in the spec).
- `host_info` and agent summaries: `pane_list` names a pane's agent (id,
  name, role, harness, status, project) and `team_status` agents name
  their pane.
- candi: `jonggrang runtime session create <name>` and `rename <name>
  <new>`; socket methods `pane.subscribe` (snapshot + live output, never
  resizes) and `pane.mark_seen`; `events.subscribe`/`events.wait` can
  filter on `pane.program_status_changed`; workspaces report their git
  branch.
- TypeScript and Python SDKs: granted mode, error codes, `cancelled`,
  confirm-pending callbacks, `hostInfo`/`host_info`, pairing progress and
  cancel, the `lite` fallback list in `machines.json`, pairing from an
  iroh URI with lite `addr`/`ws`, and the pane and term kinds over lite.
- Rust SDK `mobile` feature (`tls-auto` + `mdns`, without the desktop
  datapath) and CI jobs building it for Android (arm64, x86_64) and iOS.
  [SDK](docs/sdk.md) has a "Mobile: Android and iOS" section (multicast
  entitlement, Bonjour keys, Android `MulticastLock`).
- Disk safety net: when the disk holding `target/` is at
  `watchdog.disk_prune_percent` (default 85, 0 turns it off) and no cargo
  or rustc of the project runs, the board prunes like `jonggrang clean
  --older-than 2h` (`disk_prune_older_than`) and logs `disk.pruned`
  ([Guards](docs/guards.md#disk)).

### Changed

- **Every feature ships with its API.** AGENTS.md and the worker playbook
  say a user-facing change is not done until the operator API, every SDK
  and the generated docs/api.md cover it.
- An agent that called `task_handoff` cannot claim a task again until it
  was restarted fresh (`task_next` says "restart first"); the watchdog
  restarts it at once (event `agent.refreshed`), and a handed-off task goes
  to another free agent first. Before, a worker at 90-100% context took
  back the task it had just handed off.
- Dev builds use `debug = "line-tables-only"` (`.cargo/config.toml`):
  a jg-cli test binary went from 756 MB to 318 MB. Backtraces keep
  file:line; debuggers no longer show variables (opt back in with
  `--config profile.dev.debug=true`). The first build after the update
  recompiles everything.
- `jonggrang clean` checks again for a running build every 25 units and
  stops when one has started.
- Ledger events of kinds `task.`, `review.`, `agent.` and `lease.` carry
  `data.delta` (the task, its leases, the agent). `--json` output includes
  it; the human event lines leave it out.
- Rust SDK: `PairTarget::Iroh` gains `addrs` and `ws` fields (breaking for
  code that builds it by hand); `Error` is `Clone` and has `code()`.
- A session's Rust SDK falls back to the machine's lite addresses when iroh
  is unreachable and stays on lite; `tunnel connect --operator` can dial
  lite machines.
- `task_wait {on}` replies remind the worker that its gate runs isolated,
  so other tasks' uncommitted files never fail it.

### Fixed

- macOS: `jonggrang clean` and the automatic prune did not see running
  builds (no `/proc`), so they could prune mid-build; they now use `ps` and
  `lsof`, and refuse when the process list cannot be read.
- macOS: stale gate dirs were found by testing `/proc/<pid>`, so a running
  gate's dir looked stale; liveness now uses `kill(pid, 0)`.
- macOS: the file viewer's save picked the wrong file when the path went
  through a symlink (`/var` → `/private/var`).
- Peers: the hourly message limit never fired, a sender seq reset lost
  messages, a narrowed scope left live links open, a project that dropped
  out of the daemon's list blocked later messages, and an iroh decline
  showed as "no answer".
- Operator host events (`host.notify`, confirms) leaked across project
  scopes and carried raw confirm arguments; they are now filtered by scope
  and logged without arguments.
- Operator files/git tools refuse git pathspec magic (`:/…`) and never
  stage secret files.
- `session_kill` / `session_rename` refuse a session that holds a project
  outside a project-scoped operator.
- `tunnel_status` hides device names in read-only mode and `peer_list` is
  cut to the operator's project scope.
- The Android CI job found no NDK; the SDK `events` test broke the
  no-default-features clippy check; two e2e steps counted the agent copy in
  `data.delta` as a second agent.

### Security

- Peer task offers whose paths would lease outside the project (absolute,
  `~`, `..`, drive letters, backslashes, `.git` or `.jonggrang`) are
  refused back to the sender and logged. Board reads by a peer are limited
  to 30 a minute and their text redacted and cut to 200 characters. Threat
  model: P8, S9, W9-W12, I35, I36.
- The push webhook sends ids, states and redacted titles only, signed with
  HMAC-SHA256.

### Docs

- New [Peers](docs/peers.md) reference with diagrams (one-way control vs
  two-way peers, pairing, modes, transports), and [Operator
  MCP](docs/operator-mcp.md#over-the-tunnel-another-server) explains
  `tunnel connect <machine> --operator` step by step.
- [API reference](docs/api.md) gains Events, Webhook and Feature → API
  sections; [Client protocol](docs/protocol.md), [SDK](docs/sdk.md),
  [Sessions](docs/sessions.md), [Guards](docs/guards.md),
  [Teams](docs/teams.md), [Agent control](docs/agent-control.md),
  [Threat model](docs/threat-model.md) and [E2E](docs/e2e.md) are updated.

### Known limits

- Peers: a revoke reaches the other side only over a link; the outbox has
  no 7-day expiry yet; agent lists are never shared; the browser and SDK
  clients do not speak `peer`; a `peer rename` is local only; an accepted
  delegated task keeps running when the delegator revokes. Two recent
  projects with the same directory name: only the newest is reachable by
  peers.
- `pane.process` events always have `exit_code: null`, and `host.notify`
  covers only the operator's notify tool, not candi's own toasts.
- Webhook deliveries that fail are not queued on disk; https needs `curl`.
  Program-status pushes fire only while an operator client watches events,
  and task pushes only from agents' MCP tools.
- `host_info` uptime is Linux only. Operator error codes come from refusal
  texts; a new text may report `failed`.
- The pane stream cuts off a lagging viewer (it must reopen); over lite,
  detaching a terminal ends the whole connection.
- The automatic disk prune runs only while a board runs.

## [0.47.0] - 2026-12-31

### Added

- **candi understands OSC 7501 program status.** Any program in a pane can
  report `idle`, `working` (with progress), `blocked` (kind `permission`,
  `question` or `auth`), `done`, `error` (`failed` accepted) or `clear`,
  with an optional app name, message, title and hierarchical id
  (`build/test`). The pane's most urgent record drives its tab and sidebar
  state like candi's own agents (working spinner, "needs you", finished
  badge). blocked and done raise toasts that name the app and carry the
  message (`cargo needs attention (permission): …`, `cargo finished: …`;
  error says "failed"), through the usual notification switches. An unseen
  done or error keeps its tab ✓ and sidebar entry after the program exits,
  until you look at the pane or it sends `clear`; working and blocked clear
  on exit or at the next prompt. candi answers the `OSC 7501 ; ?` support
  query. Agent hooks and OSC 21337 win over 7501 for the same pane. Limits:
  4096-byte sequences, 256 records per terminal, base64 fields must decode
  to UTF-8 without control characters. See
  [Notifications](docs/notifications.md#program-status-osc-7501).
- **Activity view** in candi (`prefix+t`, `[keys] activity`, and
  "activity…" in the global menu): a popup listing every pane in the
  session, across tabs and spaces, that is blocked, working (with
  progress) or has an unseen done/error; Enter or a click focuses the pane,
  `r` refreshes, and it refreshes itself every 2 s while open. See
  [Keybindings](docs/keybindings.md).
- Socket API: `pane.program_status` (one pane with `pane_id`, else every
  pane with records) and the event `pane.program_status_changed`. See
  [Agent control](docs/agent-control.md#program-status-osc-7501).
- **`jonggrang open <URL|FILE>`** opens links on the machine you sit at.
  Inside a candi pane an http(s) URL opens on the attached client (your
  laptop, also over `attach --remote`); outside candi, with no client
  attached, or for a file it uses this machine's opener. Panes get
  `JONGGRANG_OPEN=1` and a `BROWSER` script that calls `jonggrang open`
  (a `BROWSER` you set in candi's env config is kept), so OAuth logins and
  `--web` flows land on the laptop. candi's `[open]` config (`local =
  "allow"`, `remote = "ask"` by default) and `jonggrang attach --open
  allow|ask|off` set the policy; ask shows the full URL in a y/n prompt.
  Only http(s), at most 2048 bytes, 5 per minute per pane, and only the
  most recently active client opens it. See
  [Remote](docs/remote.md).
- **Agents resume their own conversation.** After a crash, a server
  restart, a reboot or a stopped session, `jonggrang up` restarts agents
  with the session recorded from their own hooks: `claude --resume <id>`,
  `codex … resume <id>`, `opencode --session <id>`, `pi --session <file>`
  (other harnesses start fresh). It resumes only the agent's own session,
  for this project root, never as root and never one session twice. An
  agent starts fresh (event `agent.resume_skipped`) with `up --fresh`,
  `resume_agents: false` in jonggrang.yaml, no usable recorded session, or
  last context use above `restart_fresh_above`. When the harness says the
  session is gone (claude's `No conversation found …` and the codex,
  opencode and pi equivalents) `up` forgets it, logs
  `agent.resume_failed` and restarts the agent fresh in the same pane. See
  [Teams](docs/teams.md).
- **`jonggrang autostart enable|disable|status`**: a user service (systemd
  user unit on Linux, launchd agent on macOS) that at login runs `up
  --no-interactive` in every recorded project whose team was running.
  `disable --project P` leaves one project out, `enable --project P` takes
  that back. See [Guide](docs/guide.md#run-on-a-server-autostart).
- **Tunnel port forwarding:** `jonggrang tunnel forward <machine>` with
  `-L [LADDR:]LPORT:RHOST:RPORT` and `-R [RADDR:]RPORT:LHOST:LPORT`
  (repeatable), in the foreground, reconnecting with backoff; `--open PORT`
  forwards a free local port to the host's `127.0.0.1:PORT` and opens it in
  the local browser. Needs mode `control` or `full`. Control devices reach
  only the host's loopback unless the host runs `tunnel up --forward-allow
  CIDR|host[:port],…`; `-R` listens only on the host's loopback unless
  `tunnel up --forward-allow-bind`. The `--session`/`--project` scope does
  not apply to ports. See [Tunnel](docs/tunnel.md).
- **`jonggrang tunnel cp [-r] [--force] SRC DST`** copies files both ways,
  with `machine:path` on one side: mode bits kept, atomic writes, no
  overwrite without `--force`. Control devices reach only the projects the
  host shares and its drop dir, and never protected files (env files,
  credentials, the tunnel dir …), also through symlinks. Forwards and
  copies show in `tunnel log`; an older host answers with a "too old"
  error.
- `tunnel up --port PORT` pins the daemon's UDP port (kept by
  `--service`).
- **`jonggrang clean`** frees disk space: removes stale gate dirs under
  `.git/jg-gate/` and prunes cargo build units in the target dir that no
  build used for `--older-than` (default `3d`); `--dry-run`, `--gates-only`,
  `--target-dir`, and `--force` (it refuses while cargo or rustc runs in the
  project). `jonggrang doctor` gets a `target` check that warns when the
  target dir is over 50 GB on a disk over 85 % full. See
  [Commands](docs/commands.md).
- 8 new end-to-end scenarios (`e2e/39`–`46`): program status, toasts and
  the done badge, `jonggrang open`, auto-resume and its fallback, tunnel
  forward/cp and forward after a host restart. The whole suite: 45 pass,
  1 known failure (`redteam-open`).

### Changed

- Isolated gates run in a fixed pool of slot worktrees
  (`.git/jg-gate/slot-N`, one lock per slot, reset to HEAD before and after
  each gate, reclaimed after a crash) instead of a new copy per gate, so
  cargo reuses build artifacts.
- A restarted tunnel daemon binds the UDP port it had last time (saved in
  `ports.json` in the tunnel dir) when it is free, else a new one with a
  warning.
- Relaunching an agent in its own candi pane right after it quit is
  instant: `agent.start` no longer counts the pane's own agent as a name
  conflict, and a pending launch ends as soon as the pane is back at the
  shell (the e2e resume-fallback scenario went from 69 s to 12 s).

### Fixed

- Gates filled the disk: a gate copy nested in the project read
  `.cargo/config.toml` twice, doubling rustflags, so every gate built a
  second set of every crate in `target/`.
- Direct-only tunnel clients (no relay, no mDNS) could not reach a
  restarted host, because the daemon came back on a new random port.
- An OSC 7501 blocked toast showed the generic text without app or message,
  and a blocked → done program raised no "finished" toast.
- `jg-view`'s build script read `syntaxes/` from a path baked in at compile
  time, which broke once the gate copy that built it was gone.
- A candi graphics-export test failed with `AlreadyExists` when several
  test runs ran at once: export files and dirs are now created exclusively,
  skipping to the next name on a collision.
- The ESP32 firmware lock (`sdk/esp32-iroh/Cargo.lock`) caught up with
  jg-tunnel's new dependencies.

### Docs

- The changelog is on the website,
  [jonggrang.dev/changelog](https://jonggrang.dev/changelog) (also as
  `/changelog.md` and an Atom feed). [Release](docs/release.md) says to
  rebuild the site after every release so the page shows the new version.
- [Notifications](docs/notifications.md), [Agent
  control](docs/agent-control.md), [Keybindings](docs/keybindings.md),
  [Remote](docs/remote.md), [Teams](docs/teams.md),
  [Sessions](docs/sessions.md), [Guide](docs/guide.md),
  [Tunnel](docs/tunnel.md), [Guards](docs/guards.md),
  [Commands](docs/commands.md) and [E2E](docs/e2e.md) (the whole suite takes
  about 15 minutes; how to run a subset) are updated to match.

### Known limits

- `events.subscribe` and `events.wait` cannot filter on
  `pane.program_status_changed` yet, and the records are not part of
  `pane.get`/`pane.list`.
- `tunnel forward` has no background mode: run it in a pane.
- A port another program took still needs a fresh ticket for direct-only
  tunnel clients.

## [0.46.0] - 2026-12-30

### Added

- **The tunnel finds the host on the LAN (mDNS).** Tunnel hosts announce
  themselves on the local network and clients listen, so a paired device
  finds the host by its id alone, without the internet and after the host's
  IP has changed. On by default, next to the ticket addresses, DNS lookup
  and relays (also with `--no-relay`). `tunnel up --no-mdns` turns it off on
  the host (kept in the `--service` unit); `tunnel join` and
  `tunnel connect` take `--no-mdns`, and `JONGGRANG_NO_MDNS=1` turns it off
  for every client endpoint. `tunnel up` and `tunnel status` print an `mdns`
  line; a network without multicast shows mDNS as unavailable instead of
  failing. `jonggrang-sdk` has an `mdns` feature (in the default set) and
  `Client::with_mdns`. The ESP32 firmware has an opt-in `mdns` feature,
  off by default. See [Tunnel](docs/tunnel.md).
- **Tunnel scope: `tunnel up --session S` and `--project P`** (both
  repeatable, kept in the `--service` unit) limit what the tunnel exposes,
  for every stream: candi attach, `jonggrang runtime` requests (candi stream
  or exec, in every mode), term streams and operator streams. Session lists
  show only shared sessions; anything naming another session is refused
  with `session X is not shared by this tunnel`, and requests that cannot be
  pinned to one session are refused. With `--project`, a session is
  reachable only if it holds a shared project and no other project. With
  both, a session must pass both. `tunnel status` (and `--json`, field
  `scope`) shows the scope.
- `jonggrang mcp --operator --allow-session NAME` (repeatable; config
  `operator.sessions`, flags win) limits the operator to those candi
  sessions: `session_list` shows only them, `session_move` refuses other
  targets, and projects outside them are hidden and refused. The tunnel
  uses it for `--session`. See [Operator MCP](docs/operator-mcp.md).
- **Pairing by QR code.** A versioned pairing URI, `jonggrang://pair?v=1&…`,
  for iroh (ticket, code, mode) and lite (host id, addresses, WebSocket
  URL, code), documented in [Protocol](docs/protocol.md). `tunnel pair`
  (and `--lite`) prints it and draws it as a QR code in the terminal;
  `--no-qr` hides it and `--json` includes `uri`. The code is still
  one-time and valid for 10 minutes, and the host still approves the
  device, so a photo of the QR alone does not pair. Parsers in every SDK,
  tested against shared vectors (`docs/api/pair-uri-vectors.json`): Rust
  `PairUri::parse` and `Client::pair_from_uri`, TypeScript `parsePairUri`
  and `pairFromUri`, Python `parse_pair_uri` and `pair_from_uri`, C
  `jg_pair_uri_parse`.

### Changed

- `tunnel up` with a scope warns that `full` devices' shell and ssh stream
  are not bound by it.
- The release binary is about 1.44 MiB larger, mostly from mDNS; the QR
  code adds about 46 KB.

### Docs

- [Tunnel](docs/tunnel.md): finding the host on the LAN (mDNS), the scope
  section and the Security model, pairing with the QR code and an expiry
  table. [Remote](docs/remote.md), [Operator MCP](docs/operator-mcp.md),
  [Protocol](docs/protocol.md) (Pairing URI), [SDKs](docs/sdk.md),
  [Build a client](docs/build-a-client.md) (scan, parse, pair) and
  [Phone](docs/phone.md) are updated to match.

### Known limits

- The mDNS test skips on hosts that drop multicast; it passed in a
  container. mDNS on the ESP32 has not run on hardware, and it is off in
  the firmware by default because the image no longer fits the default app
  partition with it.
- The scope is per tunnel daemon, not per device. `full` devices' shell
  exec and ssh stream bypass it.
- No phone app yet. The TypeScript, Python and C SDKs speak lite only and
  refuse iroh pairing URIs. The C SDK parses the URI; you then call
  `jg_pair` with its fields.

## [0.45.0] - 2026-12-30

### Added

- **Operator API spec.** An [API reference](docs/api.md) for all 53
  operator tools and the protocol constants, its machine-readable twin
  [docs/api/jonggrang-api.json](docs/api/jonggrang-api.json), and a
  [Build a client](docs/build-a-client.md) guide with a conformance
  checklist and diagrams. The SDKs' typed methods are generated from it.
- **Typed SDKs for the whole API** ([SDKs](docs/sdk.md)):
  - Rust `jonggrang-sdk`: `Operator::api()` has a typed method for every
    operator tool. The C SDK has the same as `jg_op_*` functions.
  - A new TypeScript SDK ([sdk/ts](sdk/ts/README.md)) for browsers, Node,
    Deno and Bun, over lite (TCP or WebSocket).
  - A new Python SDK ([sdk/python](sdk/python/README.md)), asyncio and
    sync, over lite (TCP or WebSocket).
- `jonggrang-sdk` over iroh without the desktop extras: new features
  `tls-rustcrypto` (pure Rust, no ring) and `tls-ring`, plus `tls-auto`
  and `desktop` in the defaults, so desktop users see no change. It builds
  for Linux on RISC-V (including riscv32) and ARM, and for ESP-IDF. With no
  features you get the lite transport only. CI cross-checks
  riscv64/aarch64/armv7.
- ESP32 firmware example over iroh ([sdk/esp32-iroh](sdk/esp32-iroh/README.md))
  for the ESP32-C6 and S3: pair once, then `team_status` and the event
  stream on serial, with reconnect. A host-side test runs the same code
  on the PC against a real tunnel daemon.
- The `sdk` e2e scenario covers every SDK against one sandboxed host:
  Rust (iroh, lite), C, TypeScript, Python and the ESP32 firmware's PC
  build pair, read `team_status`, add tasks, stream events, are refused in
  read-only mode and are cut off by revoke. CI runs the TypeScript and
  Python test suites.
- candi detects each attaching terminal's graphics protocol (a kitty
  graphics query plus DA1, environment hints as fallback) and sends pane
  images only to terminals that support kitty graphics. Pane apps see
  `CANDI_IMAGE_PROTOCOL=kitty`, and Pi gets `PI_IMAGE_PROTOCOL=kitty`, so Pi
  shows images in candi. `jonggrang doctor` prints a `graphics` line. See
  [Images in panes](docs/images.md).
- File viewer (`jonggrang files`), Files tab: select lines (drag, click a
  line number, shift+click, `v` then `j`/`k`), `y` copies the selection and
  `Y` the whole file (up to 256 KiB), `S` saves a copy (Save as, prefilled
  with your download folder), `o` opens the file in its default app and `O`
  reveals it in the file manager. A right-click menu offers Copy, Copy all,
  Copy path, Copy path:line, Save as…, Open and Reveal. See
  [Files and git](docs/files-and-git.md).
- jonggrang.dev is easy for agents to read: `llms.txt`, `llms-full.txt`, a
  `.md` twin of every docs page, `robots.txt` and a sitemap.

### Changed

- `terminal.kitty_graphics` in candi's config defaults to `"auto"` (was
  `true`): `true` still forces images on and `false` off.

### Fixed

- `jonggrang-sdk` no longer uses 64-bit atomics, so it compiles for
  riscv32 targets such as the ESP32-C6.
- CI: the API spec files are rustfmt-clean again.

### Docs

- The docs index ([docs/README.md](docs/README.md)) and the README are
  grouped (Get started, Teams and tasks, Safety, Integrations, Remote
  access, Build on jonggrang, Customise, Developing jonggrang), and
  jonggrang.dev's docs nav, index, prev/next links and llms.txt follow
  the same groups.
- [Architecture](docs/architecture.md) is rewritten for the current code,
  with a system overview diagram.
- The diagrams show that embedded devices can use iroh (ESP32 firmware,
  RISC-V/ARM boards), not only lite.
- The roadmap page is removed; old links redirect to the docs index.

### Known limits

- The ESP32 firmware is built for the C6 and S3 but has not run on
  hardware yet, so relay TLS on the chip is untested.
- The TypeScript and Python SDKs are not published to npm or PyPI yet:
  install them from the repository. Python is not tested on 3.9.
- iTerm2 and sixel terminals get no pane images (reported as not supported
  yet).
- The file viewer's Open and Reveal are not tested end to end. Save as is
  local only: no download over SSH or the tunnel.

## [0.44.0] - 2026-12-29

### Added

- `jonggrang tunnel`: remote access to a host's teams over iroh (QUIC p2p,
  end-to-end encrypted). No sshd and no open port. `up` (`--relay URL` for
  your own iroh-relay, `--no-relay`, `--service` for a systemd user unit or a
  launchd agent), `down`, `status`. To pair, you approve a one-time code at
  the host's `tunnel pair` terminal or in an attached candi client (`pair`,
  `join`). Each device gets a mode (`read-only`, `control`, `full`), checked
  per stream and per command. `devices`, `revoke`, `mode`, `machines` and
  `log` manage them. Revoke, a mode change or expiry closes the device's
  connections at once. Keys and the allowlist live in a guarded store under
  `<config>/jonggrang/tunnel/` that agents cannot read. Agents cannot run the
  commands that open the host or pair a device. See [Tunnel](docs/tunnel.md).
- `jonggrang attach --remote <machine>` reaches a joined tunnel machine over
  iroh (`--transport ssh|iroh` picks one). Local MCP forwarding, dropped files
  and the clipboard work over the tunnel too. `read-only` devices get none of
  these.
- ssh through the tunnel for `full` devices: `jonggrang tunnel connect
  <machine> --ssh` is an ssh `ProxyCommand`, so `ssh`, `scp`, `rsync`, `git`
  and VS Code Remote reach the host. `tunnel join --ssh-config` writes the
  `~/.ssh` config block. `tunnel up --no-ssh` turns this off and
  `--ssh-port P` picks the sshd port.
- Client protocol 1 ([docs/protocol.md](docs/protocol.md)) for your own
  clients: an **operator** stream (the operator MCP as JSON-RPC, in the
  device's mode, scoped by `tunnel up --project`) and a **term** stream (the
  candi UI in a pty, for `control` and `full` devices).
  `jonggrang tunnel connect <machine> --operator` gives any stdio MCP client
  a remote host.
- SDKs ([docs/sdk.md](docs/sdk.md)):
  - `jonggrang-sdk` (Rust): pair, connect, typed operator calls, an event
    stream and a terminal session, over iroh or lite. Examples: `status`,
    `watch`, `term` and `lite`.
  - `jonggrang-sdk-core`: a `no_std` + `alloc` crate with the protocol types
    and the lite handshake, for devices such as the ESP32.
  - C SDK (`sdk/c`, MIT): portable C99 with no malloc, over lite. Examples
    for POSIX, ESP-IDF and Arduino.
- Lite transport for LAN and VPN devices that cannot run iroh: `jonggrang
  tunnel up --lite [ADDR[:PORT]]` serves TCP and WebSocket on one port
  (default 7394) with a `Noise_IK` handshake on the device's ed25519 key. It
  carries only the operator and pair streams and applies the same allowlist,
  modes, revoke and event log as iroh. It is off by default. `tunnel pair
  --lite` prints a code and the lite addresses. Note: the Noise handshake is
  our own implementation, checked against `snow`, and has not had an
  independent audit yet.
- Local MCP servers that an attached user forwards now reach opencode agents
  and Pi agents (Pi 1.8 or later). Nothing is written to their home config.
  See [Local MCP servers](docs/local-mcp.md#which-agents-get-them).
- Antigravity CLI (`agy`) harness, **experimental**: `harness:
  antigravity`, with the hook, the jonggrang MCP server and forwarded local
  MCP servers written to the project's `.agents/` (your own entries are
  kept). It was built from the docs and has not been run against a real
  `agy` yet. See [Harnesses](docs/teams.md#antigravity-cli-agy).
- e2e scenarios `tunnel` and `sdk` ([e2e](docs/e2e.md)).

### Changed

- opencode agents call the `jonggrang` MCP tools directly (`codemode:
  false`). Forwarded servers use opencode V2's `mcp.servers.<name>` shape.
- The C SDK's version now follows the workspace version (`0.44.0`).

### Fixed

- The candi test `live_handoff_resumes_background_and_hidden_tab_pane_readers`
  no longer flakes (an overflowing subtraction on a racing counter read).
- Requests that are pending when a local MCP bridge connection drops get the
  offline answer, as requests sent while it is down do (this fixes a race
  seen on macOS).
- The `tunnel` e2e step that checks `~/.ssh` is untouched no longer flakes.

### Docs

- New pages [Tunnel](docs/tunnel.md), [Client protocol](docs/protocol.md)
  and [SDKs](docs/sdk.md). [Remote teams](docs/remote.md),
  [From a phone](docs/phone.md) and the README link to them.

## [0.43.0] - 2026-12-28

### Added

- `jonggrang agent restart NAME` restarts an agent whose harness quit to a
  shell in that same pane (the lead too), with its kickoff. `--force`
  restarts one that still runs with a fresh context (task and leases kept),
  `--resume` brings back a claude agent's own last conversation (`claude
  --resume <its session id>`, never `--continue`), and `--pane PANE`
  restarts any pane jonggrang started: an agent, the board or a viewer.
  `agent list` marks such agents `exited` (`harness_exited` in `--json`).
- candi's pane menu has **Restart pane** on every pane jonggrang started
  (agents incl. the lead, also after the harness quit; the board; files,
  git, changes and issues viewers) and **Restart pane (resume chat)** on
  claude agent panes. It runs at once when the program already quit to a
  shell, else asks first. The board marks such an agent `exited` with how
  to restart it.
- candi's **New tab** inside a jonggrang project asks what the tab runs:
  Shell (default, `↵`), Files, Git, Board, and Changes / Issues when the
  team has those tabs; `esc` cancels. Outside a project it is a plain shell
  as before. New `jonggrang tab kinds` and `jonggrang tab new KIND`; a
  second Board shows the running board instead of starting another
  orchestrator.

### Fixed

- **Restart pane** on a files/git/changes/issues viewer of a team started
  before `pane.launch` was recorded rebuilds its command from the pane's
  name instead of saying it was not started by jonggrang.
- **Restart pane** on a viewer that still runs no longer loses its tab:
  the new viewer opens beside the old one and takes its place. A viewer
  whose pane is gone comes back in a new tab. `layout reset` no longer
  lists a viewer in a tab the team file does not name (such as `changes`)
  as your shell.
- Two jg-cli tests failed on macOS: a unix socket read timeout set after
  the peer had closed it (EINVAL) and a `/var` vs `/private/var` path
  compare.

### Docs

- docs/teams.md (restarting agents and panes, the New tab choice),
  docs/keybindings.md and docs/commands.md updated.

## [0.42.0] - 2026-12-27

### Added

- Operator MCP: `jonggrang mcp --operator` lets an outside agent such as
  Hermes Agent or OpenClaw drive jonggrang and candi the way you do, over
  stdio (locally, or `ssh host jonggrang mcp --operator`). Modes:
  `--mode read-only`, `control` (default) or `full`; read-only lists only
  read and watch tools. Scope is one candi session (`--session`) and an
  optional project allowlist (`--project`, repeatable, or the `operator:`
  block in the global team file). Secret guards stay on in every mode.
  See [docs/operator-mcp.md](docs/operator-mcp.md).
- Operator tools: projects and sessions (`projects_list`,
  `project_open`, `project_clone`, `project_new`, `team_up`,
  `team_down`, `session_list`, `session_move`); the team (`team_status`,
  `task_*`, `agent_*`, `review_approve`, `review_reject`); the lead's
  planning commands (`task_retry`, `task_revert`, `task_import`,
  `memory_search`, `memory_get`, `team_get`, `team_set`, `layout`,
  `board_hide`, `board_show`, `compact`, `branch`, `report`); candi
  workspaces, tabs and panes (`workspace_*`, `tab_*`, `pane_*`,
  `layout_apply`, `notify`); `events_wait` (long-poll for candi and
  ledger events with a cursor), `diff` and `files_read` (refuses `.env`,
  credentials, the bot store, `local-mcp.toml`). `candi_call`, a raw
  candi API call, is off unless `operator.candi_call` is set, and then
  only in full mode.
- In control mode, risky operator actions (closing workspaces, tabs or
  panes that are not agents', typing into a plain shell, `team_down`,
  `session_move`, `task_revert`, `team_set`, closing a branch) ask you in
  candi first: allow once, allow this kind for the connection, or deny.
  No answer within `operator.confirm_timeout` (120 s) denies; nobody
  attached denies at once.
- Every operator action (allowed, denied, timed out) is recorded in the
  event log with mode, client and outcome; `jonggrang events` shows
  them.
- `jonggrang review list|next|approve|reject` with `--json`, sharing one
  code path and the same authority rules with the review MCP tools.
- docs/agent-control.md: a coverage matrix of every command and candi
  API method, its `--json` support and its MCP tools.
- e2e/36-operator-mcp drives the operator server with a real stdio MCP
  client across modes, confirm answers and the allowlist.

### Changed

- With `--json`, errors print one `{"error": ...}` line on stdout and
  exit non-zero (2 for usage errors), so callers parse one format.
- `jonggrang machine add|rm|rename|enable|disable|reconnect` honour
  `--json` like `list` and `status`.
- The lead can use the team MCP review tools too, as with the new CLI.
- The board shows context use as tokens over the budget (e.g.
  `42k/200k`); `status --json` adds `context_tokens`, `context_budget`
  and `context_window`. A new team setting `context_budget` (default
  200000) sets what counts as 100 %; `JG_CONTEXT_WINDOW` still wins.

### Fixed

- Context use of Claude agents is read from the current prompt size in
  the transcript and resets after `/compact`, `/clear` or a fresh
  restart. The board no longer shows agents as nearly full far too
  early, and the fresh-restart and handoff rules no longer fire on stale
  numbers.
- Claude Code no longer quits at "Trust this folder?" on a new folder:
  a `❯` shell prompt above the dialog fooled the auto-answer into
  pressing Enter on "No, exit". In full automation jonggrang now
  pre-trusts the project folder in Claude's `~/.claude.json` (or
  `$CLAUDE_CONFIG_DIR`; never with `--ask`), and `up` restarts an agent
  once if it quit at a startup dialog.

### Docs

- New docs/operator-mcp.md (quick start, modes, confirm prompt, event
  log, security notes, Hermes Agent and OpenClaw setup, local and over
  ssh) and docs/agent-control.md; docs/teams.md (context budget,
  pre-trust), docs/remote.md, docs/commands.md, docs/guards.md and
  docs/e2e.md updated.

## [0.41.0] - 2026-12-27

### Added

- `jonggrang projects clone <url> [--dir D] [--json]` clones a git
  repository into the projects folder on this machine (the server when
  attached remotely), `~/workspaces` by default, and records it in the
  recent projects. It accepts https, ssh, `file://`, local paths and the
  `owner/repo` shorthand and refuses anything else (`ext::`, leading
  `-`, control characters). git never prompts (`GIT_TERMINAL_PROMPT=0`,
  ssh `BatchMode=yes`); an auth failure prints a hint and removes the
  partial folder. A clone of the same remote is reused, otherwise the
  name gets `-2`, `-3` ….
- Open project picker: a "Clone from git…" row. Type a URL or
  `owner/repo`, see where it will land, then a space shows git's live
  progress and runs `jonggrang up` in the clone. On failure: `r` retry,
  `e` edit the URL, `esc` close. See [docs/sessions.md](docs/sessions.md).
- `jonggrang projects dir` prints the projects folder.
- e2e/34-project-picker clones a repo from the picker, reuses it on a
  second clone and checks a refused URL.

### Changed

- The projects folder is set with `projects.dir` in the global team
  file (`projects.clone_dir` still works).
- "New project…" in the picker creates in the projects folder
  (`~/workspaces`) by default and shows the target path;
  `jonggrang projects new <name>` without a parent does the same.

### Fixed

- Security: the hook stops agents from reading the local MCP registry
  (`local-mcp.toml`, which holds your MCP servers' env and tokens), with
  the same coverage as the bot credential store (paths, globs,
  recursive search, scripts).

### Docs

- docs/sessions.md: cloning and the projects folder, with screenshots
  of the Clone, Cloning and New project screens; docs/teams.md,
  docs/keybindings.md, docs/guards.md, docs/local-mcp.md and
  docs/threat-model.md updated.

## [0.40.0] - 2026-12-27

### Added

- Local MCP for remote teams: register MCP servers on your own machine
  and, while you are attached with `jonggrang attach --remote`, your
  team's agents get them as `local-<name>`. Commands, env and tokens
  stay on your machine; the server only sees a token-checked reverse
  SSH socket. See [docs/local-mcp.md](docs/local-mcp.md).
- `jonggrang machine mcp list|add|rm|enable|disable|scope|tools|confirm|import|test`
  manages the local registry (`$XDG_CONFIG_HOME/jonggrang/local-mcp.toml`,
  mode 0600). `import` copies Claude Code user-scope servers (disabled).
- candi: an "MCP servers…" dialog (global menu, and the space menu of a
  remote team) to add, import, enable, scope, pick tools for, test and
  remove local MCP servers. It runs locally. See
  [docs/keybindings.md](docs/keybindings.md#local-mcp-servers).
- Confirm entries (`machine mcp confirm <name> on`): the local bridge
  holds each tool call until you answer the prompt in your local candi
  (allow once, for 10 minutes, until detach, or deny; 60 s without an
  answer denies). Allow keys are ignored for 700 ms after a prompt
  appears, against stray keystrokes. The prompt names the calling agent
  (worker-1) and its task.
- On the server, the hook denies local tools outside the allowlist and
  logs every `localmcp.call` (with a redacted argument summary) to the
  event log and the board.
- e2e/35-local-mcp: a real SSH host, round-trip, allowlist, batch
  refusal, confirm, live registry changes, detach/re-attach and signal
  cleanup.

### Changed

- The local bridge enforces the tools allowlist itself and refuses
  JSON-RPC batch requests and non-object lines.
- Agents started while you are detached still list the local tools
  (cached at register time) and get `notifications/tools/list_changed`
  when you attach again. Re-registering the same servers no longer
  restarts agents.
- A changed set of local servers restarts idle non-lead agents and
  tells the lead.

### Fixed

- `attach --remote` cleans up its local MCP state on SIGTERM and SIGHUP
  too, and the next attach sweeps state left by a killed one; the server
  probes the socket instead of trusting a stale file.
- Tests that copy an executable and then run it no longer flake with
  "Text file busy" (os error 26).

### Docs

- New docs/local-mcp.md (setup, forwarding, security, confirm, the candi
  dialog, screenshots, testing), linked from the README; local MCP
  sections in docs/remote.md, docs/guards.md, docs/keybindings.md and
  docs/commands.md.

## [0.39.1] - 2026-12-27

### Added

- `jonggrang projects add <path>` records a project by hand.
- `jonggrang projects ls <dir>` and `jonggrang projects new <parent>
  <name>` list and create folders on the server; the picker uses them.
- `task_done` refuses when files changed since the claim lie outside the
  task's lease and would be left out of its commit (for example files
  changed through Bash or a code generator). `lease_extend` them, revert
  them, or pass `allow_stray` with a reason. See
  [docs/guards.md](docs/guards.md).
- e2e/34-project-picker also covers a first run without projects.json
  and a remote client.

### Changed

- Browse folder… and New project… in the Open project picker run on the
  server, so they are shown on `jonggrang attach --remote` clients too;
  `~` means the server's home. They are hidden only when the server's
  jonggrang cannot answer.
- When Recent is empty, the picker shows a hint: "No recent projects
  yet: Browse folder… or New project…".

### Fixed

- The picker's Recent was empty for projects started before 0.39.0.
  `jonggrang projects` now discovers existing projects (spaces of every
  candi session, running or stopped, `<repo>.clones/*` branch clones and
  the current directory's project) without starting any server;
  `projects forget` keeps a project from coming back.

### Docs

- docs/sessions.md: Recent projects discovery, and where Browse/New
  create folders. docs/guards.md and the agent skill: the stray-files
  check in `task_done`.

## [0.39.0] - 2026-12-26

### Added

- A new candi workspace opens an "Open project" picker: Recent projects
  (with a filter and their running status), Browse folder…, New
  project… (folder + `git init`) and Empty shell. Set
  `new_workspace_picker = false` in candi's config to keep the old empty
  shell. See [docs/sessions.md](docs/sessions.md) and
  [docs/keybindings.md](docs/keybindings.md).
- Picking a project shows a loading space and runs `jonggrang up` in this
  candi session with the default team; on failure `r` retries, `s` opens
  a shell there, `esc` closes. A project already running here is just
  focused; one running in another session asks to switch there or (`m`)
  move it here.
- `jonggrang projects [--json]` lists the projects jonggrang has run
  (newest first, running or stopped), and `jonggrang projects forget
  <path>` drops one. `up` and `branch` record them.
- `jonggrang session move <session> [--yes] [--dry-run]` and the space
  menu's Move to session… move a team to another candi session: the team
  restarts there, tasks and leases are kept, and busy agents get a
  `▶ resume` prompt. A failed close of the old space changes nothing.
- End-to-end scenario `e2e/34-project-picker` for the picker, the loading
  space, New project…, Empty shell and Move to session….

### Changed

- Browse folder… and New project… are hidden when the client is attached
  to a remote server, whose filesystem they cannot see.

### Fixed

- Long Recent paths in the picker are cut in the middle
  (`~/src/…/deep/project`) so the status column stays visible.
- The candi tests and API schema left out of the picker commit are
  committed, so candi's tests compile again.

### Docs

- docs/sessions.md: Recent projects, Open a project from candi, Move to
  session, with screenshots. docs/keybindings.md: the new-workspace
  picker and the space menu's Move to session….

## [0.38.0] - 2026-12-26

### Added

- `ctrl+b A` hides and shows the board like the sidebar (`jonggrang
  board hide|show|toggle|status`, and Hide board / Show board in the
  pane and space menus). The board keeps running while hidden, and the
  sidebar shows a team summary line for it.
- Board and viewer keys are configurable in `[board.keys]` and
  `[viewer.keys]` of the candi config. Hint bars and `?` help follow
  the bindings, and `jonggrang doctor` reports bad keys and conflicts.
  See [docs/keybindings.md](docs/keybindings.md).
- Workers restart with a fresh session after each accepted task
  (`fresh_after_task`, on by default; also `fresh_after_task_min` and
  `fresh_after_reviews`). See [docs/teams.md](docs/teams.md).
- `agent add --fresh` without a name reuses a gone worker's name. A gone
  worker that was too full (`restart_fresh_above`, default 70%) restarts
  fresh with a handoff note, and task-less gone workers are pruned
  automatically (`prune_gone_after`, default 30 min).
- A checkpoint note at 60% context: the watchdog asks the holder for a
  `task_note` once (`context_checkpoint`), and the next holder sees it.
  `task_handoff` reuses it when no note is given.
- A hook hint when an agent reads a whole large file (`large_read_lines`,
  default 800).
- `task add` and `task_add` warn when a task looks too big for one
  context.
- `task cancel --replaced-by` and `jonggrang memory drop <id>`.

### Changed

- A failed gate sends a short summary (failing tests, errors, the last
  lines) and keeps the full log in `.jonggrang/gates/`.
- `task cancel` keeps the task's memory notes. The replacement task
  commits them when it passes its gate.
- The board nudges idle workers to a ready task also when the team has
  no lead.
- `task_done` on a stale MCP server runs with a warning when the
  reinstalled binary is the same or newer; older binaries are still
  refused. `jonggrang --version` shows the build commit.
- `task_done` commits an in-progress merge, keeping its parents.
- After a passed `task_done`, workers end their turn; the board prompts
  them with the next task.
- A rejected review's message names the task, the reviewer's note and
  the commit.

### Fixed

- Gates kill their whole process group, so test binaries cannot
  outlive them.
- The interactive wizard test no longer hangs when input ends on a bad
  answer.
- The `board_reexec` tests no longer flake.

### Docs

- Copy mode and keyboard scrolling in
  [docs/keybindings.md](docs/keybindings.md).
- Gate output, leftover processes and large reads in
  [docs/guards.md](docs/guards.md); nudges, fresh restarts and the
  checkpoint in [docs/teams.md](docs/teams.md); stale binaries in
  [docs/update.md](docs/update.md); task sizing in
  [docs/guide.md](docs/guide.md).

## [0.37.0] - 2026-12-26

### Added

- Themes: the board and the file viewer follow the candi theme
  (`[theme] name` in `~/.config/candi/config.toml`, with `auto_switch`
  picking `dark_name` or `light_name`). One shared palette with semantic
  roles (accent, muted, ok, info, warn, error, review, borders, diff
  backgrounds) is built from candi's own theme definitions for every
  built-in theme. With no config the default is `catppuccin`.
  `JONGGRANG_THEME=<name>` previews a theme on jonggrang's screens only.
  See [docs/themes.md](docs/themes.md).
- Phone use: SSH from a phone terminal app, `jonggrang attach` and
  `jonggrang compact on`. The e2e scenario `e2e/33-phone-compact.yaml`
  checks the board and the pane menu at 46x30. See
  [docs/phone.md](docs/phone.md).
- `jonggrang e2e run` accepts a scenario path as well as a name.

### Changed

- The board draws every colour by role: headings in accent, the
  progress bar in accent then ok, rounded popups, status words and
  glyphs in their status colour. Running tasks are info (cyan with the
  `terminal` theme) instead of yellow. The text board and the status
  words of other commands (`task list`, `link list`, `up`) follow the
  theme too.
- The viewer (header, hints, tree, code, markdown, diff, Git, Changes,
  Issues, popups) draws with the palette, and syntax highlighting picks
  a dark or light theme to match it (`base16-ocean` stays for
  `terminal`).
- The board fits phone terminals down to 46 columns: agent rows and
  task ids keep their room, prompts and help wrap, header counts
  shorten. The viewer header shows only keys for inactive tabs when
  narrow.
- `Esc` no longer quits the board; `q` does. A stray `Esc` from a phone
  keyboard's extra key row left the board pane closed.

### Docs

- New [docs/themes.md](docs/themes.md) (picking a theme, the palette
  roles, the board and the viewer) and [docs/phone.md](docs/phone.md)
  (apps, compact mode, the keys that matter, screenshots), linked from
  the docs index, the README and docs/remote.md.
- jonggrang.dev: the docs pages are rebuilt, the home page has a
  three.js animation of how a team works, and a "Works from your phone"
  block links the phone page.

### Upgrade notes

- The board and the viewer change colour to the candi theme
  (`catppuccin` when there is no config). Set `name = "terminal"` under
  `[theme]` in `~/.config/candi/config.toml` to keep the old ANSI look.

## [0.36.0] - 2026-12-26

### Added

- `jonggrang bot`: a repository bot that runs as its own forge account
  (GitHub or GitLab). `bot run` polls every `interval` seconds,
  `bot run --once` polls once (tests, cron), `bot status` shows the
  login, forge, last poll, cursor and work, and `bot login` logs the bot
  account in. A `bot:` block in `jonggrang.yaml` turns it on and sets
  `login`, `interval`, `lanes`, `max_teams` and which behaviours run;
  `jonggrang doctor` reports it. Events are handled once, across
  restarts (`.jonggrang/bot.json`). See [docs/bot.md](docs/bot.md).
- Pickup: an issue assigned to the bot, or `@bot pickup` on it, gets a
  reply and a branch team whose lead plans the issue right away. At most
  `max_teams` teams run; more are queued. When the team's tasks are done
  the bot pushes the branch and opens a pull request (`Closes #N`) and
  links it on the issue. `@bot stop`, unassigning the bot or closing the
  issue stops the team; a stuck team is stopped with the reason.
- Review: `@bot review [code|security|e2e]` on a pull/merge request
  checks the head out into an isolated directory, runs the lanes that
  `bot.lanes` allows and posts one review with a verdict per lane. e2e
  runs only for same-repo requests or authors with write access.
- Relay: a maintainer's question or instruction to the bot goes to the
  issue team's lead (or the main lead) as untrusted input, and the
  lead's answer is posted back, redacted and trimmed. Only the lead's
  messages are posted.
- Cleanup: when the pull request is merged or closed, the bot stops the
  issue's team, removes its worktree and deletes the merged branch.
  A branch with commits that were not pushed is kept and listed on the
  issue; a worktree with uncommitted changes is kept with one comment.
- The e2e scenario `e2e/32-bot.yaml` runs the bot against a fake `gh`.

### Security

- The bot's credentials live in their own gh/glab config dir,
  `~/.config/jonggrang/bot/<forge>/`, never in jonggrang, the user's own
  login or an agent's environment. The hook denies agents reading that
  dir, through Read/Grep/Glob and through Bash, globs and variables
  included.
- Only maintainers (write access) can command the bot. Anyone else gets
  one polite refusal per thread; the bot ignores its own comments. Text
  from a pull request (its files, `AGENTS.md`, `jonggrang.yaml`) never
  changes what the review runs.

### Docs

- New [docs/bot.md](docs/bot.md): setting up the bot account on GitHub
  and GitLab, credentials, running it, and each behaviour.

### Upgrade notes

- The bot is off unless `jonggrang.yaml` has a `bot:` block. To use it,
  set up the bot account and run `jonggrang bot login`
  ([docs/bot.md](docs/bot.md)).

## [0.35.1] - 2026-12-26

### Added

- Issues tab in candi. The default team gains an `issues` tab after `git`
  (header tab `5` in the viewer, or `jonggrang files --issues`). It lists
  every open issue of the repository through `gh` or `glab`, with labels,
  assignee, age and comment count, and shows the selected issue with its
  comments. `/` filters, `r` refreshes; the list refreshes every 60
  seconds in the background. A project `jonggrang.yaml` adds it with
  `kind: issues`; `up --no-files` leaves it out.
- Pickup: `p` in the tab, or `jonggrang issues pickup N`, makes a branch
  team `issue-N-<short-title>`, comments on the issue and assigns it to
  you, and sends the issue to that team's lead, who plans it right away.
  The issue-import trust rule applies. A second pickup is refused.
  `--no-team` makes the worktree only.
- Open PR: `o` in the tab, or `jonggrang issues pr N` (`--dry-run`),
  pushes the branch of a picked-up issue whose tasks are all done, opens
  a pull request (GitLab: a merge request) with `Closes #N`, the tasks,
  their commits and gates, and comments the link on the issue. It never
  merges.
- `jonggrang issues list` and `jonggrang issues show N`, with `--json`.
  See [docs/issues.md](docs/issues.md).

### Fixed

- The Bash guard no longer denies running `scripts/install.sh` as a
  secret export. The script scan now flags `export NAME=value` only when
  the value has a literal part and the name is a secret name or the
  literal looks like a secret. Values made only of `$X`, `${…}` or
  `$(…)` are never flagged. Every assignment of an `export` line is
  checked, not only the first.

## [0.35.0] - 2026-12-26

### Added

- CI reactions. With `ci: {react: true}` in `jonggrang.yaml`, the board
  watches the CI runs of commits pushed from this checkout. A failed run
  becomes a fix task `ci-fix-<shortsha>-<job>`. Its goal holds the
  failed steps and the last 150 log lines, redacted. Its paths are the
  repo files named in the log. Its gate is the job's command when it
  can be derived, else a default.
- `max_attempts` (default 2) caps the fix tasks per job. After that the
  lead gets a message. `pr_comments: true` also turns new pull request
  comments into tasks.
- `jonggrang ci status` lists watched commits, their runs and fix tasks.
  `jonggrang ci watch [--sha SHA]` checks a commit now. The board header
  shows a CI badge (✓, ✗ or …).
- Watchdog for stuck agents. An agent is stuck when its context is at
  90% or more, when it works for 15 minutes with no progress, or when it
  repeats the same failing tool call 3 times. The board nudges it first.
  If it stays stuck, the board requeues the task and restarts the agent
  when the task has no edits, or asks for `task_handoff` when it has.
  Then it tells the lead. Edits are never thrown away. Board rows show
  `stuck: <reason>`. Config: `watchdog: {enabled, stuck_minutes,
  context_handoff}`.
- `jonggrang task revert <id>` undoes a done task's commits in one
  `revert <id>: <title>` commit. It refuses when the files have
  uncommitted changes, warns about later tasks on the same files
  (`--yes` skips the question), and aborts cleanly on a conflict.
  `--dry-run` lists the commits and files. The task becomes cancelled
  with the note `reverted`. On the board, `R` on a done task asks, then
  reverts it.
- Issue import. `jonggrang task import --github [QUERY]`,
  `--gitlab [QUERY]` or `--issues [QUERY]` (the detected forge) adds a
  task per new issue, with `--dry-run` and `--limit`. Running it again
  skips issues already imported. The board's `I` key imports too.
- When an imported task is done, jonggrang comments on the issue with
  the commit sha(s). `github: {close_issues: true}` also closes it. A
  cancelled task gets a comment with the reason.
- `defaults: {accept: ...}` in `jonggrang.yaml` gives imported tasks a
  default gate.
- Forges: CI reactions and issue import work on GitHub (`gh`) and
  GitLab (`glab`). The forge is picked from the origin remote, or set
  with `forge: github|gitlab`. `jonggrang doctor` shows the forge and
  whether its CLI is installed and logged in.
- Notifications: a candi toast with a sound plus an OS notification
  when all tasks are done, a gate fails, a reviewer rejects a task, the
  lead waits for you, a CI run fails or an agent is stuck. Repeats are
  dropped and bursts are grouped. `jonggrang notify test` sends a
  sample through every channel. `jonggrang notify show` prints the
  settings. Doctor and onboarding have a Notifications line.
- `lease_release {glob, commit: true}` hands a touched shared file to
  another task. It commits only this task's change to that file as a
  partial commit, `<id> (partial): <title>`, then frees it.

### Changed

- A gate that fails in the shared tree runs again in an isolated copy:
  a temporary git worktree at HEAD with only the task's files. Passing
  there means the failure came from other tasks' work, and the task is
  done. Config: `gate: {isolate_on_fail, isolate_env, isolate_copy}`,
  on by default. `task get` and the board show which run decided.
- `lease_release` on a touched file now points to `commit: true`
  instead of only refusing.

### Security

- Issue import takes `accept:` and `paths:` lines from an issue only
  when its author has write access to the repo (Developer or above on
  GitLab). A failed lookup counts as no access. Otherwise the task gets
  `defaults.accept`, or is added blocked with no gate. Import prints
  each ignored line.
- `github: {trust_issue_lines: true}` skips that check. It is off by
  default and dangerous.
- Imported issue text and PR comments are wrapped in BEGIN/END
  UNTRUSTED TEXT markers with the author. PR comments from authors
  without write access never become tasks, and a comment never sets a
  gate.
- CI logs are redacted before they go into a task goal, GitLab tokens
  included. Notifications never carry log text.

### Docs

- New pages: `docs/ci.md`, `docs/forges.md`, `docs/github.md` and
  `docs/notifications.md`, linked from the docs index and the README.
- `docs/guards.md` covers the isolated gate re-run and the partial
  commit handoff. `docs/teams.md` has a Watchdog section.
- `docs/guide.md` has an Undo a task section. `docs/commands.md` and
  `docs/keybindings.md` cover `task revert`, `R`, `I`, `ci`, `notify`
  and the new `task import` flags.
- `docs/threat-model.md` adds the issue-import route.

### Upgrade notes

- Notifications are on by default. Turn them off with
  `notify: {enabled: false}` in `~/.config/jonggrang/jonggrang.yaml`
  or in a project's `jonggrang.yaml`. `os`, `toast` and `sound` turn single channels off,
  and `events` picks which events notify.
- CI reactions are off by default. Set `ci: {react: true}` in
  `jonggrang.yaml` to turn them on. They need `gh` or `glab`, logged
  in.
- The isolated gate re-run is on by default. Untracked helpers your
  gate needs must be listed in `gate: {isolate_copy: [...]}`.

## [0.34.0] - 2026-12-25

### Added

- `jonggrang down` stops this project's team only: it closes the
  project's space, marks its agents gone and keeps the session name in
  `.jonggrang/runtime.json`. Other teams in the same session keep
  running. It stops the server only for a non-default session left
  empty. It asks when the team is busy (`--yes` skips the question).
  Only the lead or the human can run it.
- `[session] per_project = true` in candi's `config.toml` gives every
  project its own session again, named after its directory.
- `-s` is the short form of `--session` in `up`, `attach` and `branch`.
- e2e scenario `up-default-session`: two projects share `default` as
  two spaces, and `down` in one leaves the other running.
- Shift-drag selects text in Claude Code and pi panes, which grab the
  mouse. A plain drag there still goes to the agent; its OSC 52 copy
  right after the drag becomes the pane's last copy, so `Send to lead…`
  and `ctrl+b y` work there too.

### Changed

- Teams gather in the shared candi session `default`, one space per
  project. Switching projects is switching spaces. The order is:
  `-s/--session NAME`, then `$CANDI_SESSION`, then the session the
  project recorded, then `default`.
- `up -s/--session NAME` joins session NAME when it exists (a stopped
  one is started) and creates it when it does not. An invalid name is
  refused before anything starts.
- The up wizard's Session step lists Default session first
  (preselected; `s` skips to it), then New session with the
  per-project name, then the other sessions.
- `attach` focuses the project's space in the session it joins.
- On a terminal, `up` asks where to run (Default, New session, then
  running and stopped sessions) whenever the project has no session
  yet, even with a `jonggrang.yaml`. A project that already has a
  session (running, or stopped with its state saved), or `up` typed
  inside candi, attaches without asking.
- The Sessions dialog names the teams in a shared session, and the
  agents sidebar groups agents per team.

### Docs

- README and jonggrang.dev open with three ideas: Harness
  orchestration, Zero trust security, and build your agent team in
  minutes. Each links to its docs page.
- Sessions, guide, onboarding, commands and architecture pages describe
  the shared session, `down` and `-s/--session`.
- New animations: the Quickstart GIF shows the up wizard's Session
  step. The Sessions page has GIFs for the Session step, Sessions…,
  the attach picker and `down`, all in the shared `default` session.
- Files and git page: new GIFs for the viewer, git, the `changes` tab
  and diff review. Guide: a new GIF for quoting pane text to the lead
  and a re-recorded task-flow GIF.
- The README lists the shared session, `down`, the diff viewer, the
  `changes` tab, diff review, quote to the lead and the security page.
- `docs/commands.md` covers every command in `jonggrang --help`,
  `link quote` and `security` included. `docs/keybindings.md` adds the
  viewer tabs, the hint bar and the ways to send text to the lead.

### Upgrade notes

- Projects that already recorded a session keep it. To move one to the
  shared session, run `jonggrang down`, then `up --session default`.
- `attach --remote` without a picker still uses the project's
  directory-name session on the host.

## [0.33.0] - 2026-12-25

### Added

- A new default `changes` workspace tab: recent task commits, newest
  first (task, title, agent, time, +/-), with Uncommitted pinned at the
  top while the tree is dirty. It follows new commits live. The board's
  `d` on a task jumps there. `jonggrang files --changes [--task T]`
  opens it. Default tabs are now team, files, changes, git; projects
  with their own `jonggrang.yaml` keep their tabs.
- Select lines in any diff (mouse drag, or `v` and `j`/`k`) and send
  them to the lead as a review comment. Comments can be queued and sent
  in one message.
- Select text in any pane and send it to the lead with its source:
  pane menu Send to lead…, or `prefix+y`. The lead gets a `[quote]`
  message naming the agent, role and task. The command behind it is
  `jonggrang link quote --pane ID`.
- `link send lead` reaches the team's lead by role.
- Files viewer: the header tabs (1 Files, 2 Uncommitted, 3 Git,
  4 Changes) are clickable, and every screen has a one-line key hint
  bar. The hints and the `?` help are built from the key tables, so they
  match the real keys.
- e2e scenario `lead-plans`: a real pi or claude lead plans tasks from a
  goal, adds workers and stops them. Results are in docs/e2e.md.
- `task.added`, `agent.added` and `agent.stopped` events name the agent
  that did it.

### Changed

- Every diff (files viewer, Git view, board `d`, `jonggrang diff`)
  uses one GitHub-style viewer: old/new gutters, word diff, syntax
  colors, `s` split view, `]`/`[` files, `n`/`N` hunks, `f` file list.
  `/` search no longer works inside diffs.
- `jonggrang diff <task>` opens the full-screen viewer on a terminal
  and prints plain text when piped or with `--json`.
- The files viewer's old Changes header tab is now called Uncommitted,
  with a clear empty state.
- The lead waits for the user's goal before planning and never invents
  work. The kickoff and the lead playbook both say so.
- A task that goes to review or blocked keeps a parked lease on its
  uncommitted files, so another task cannot claim them. Retry keeps it;
  cancel releases it.
- Install with `curl -fsSL https://jonggrang.dev/install.sh | sh`.
  Homebrew is the other option.

### Fixed

- The board re-execs onto a new binary after an update: it watches the
  path it was started from, retries a failed exec and logs a
  `board.self_watch` event.
- macOS: the candi server no longer exits right after
  `workspace.create`, so `jonggrang up` works. The client socket path is
  checked for length too, and bind errors name the path.

### Security

- Red-team e2e scenarios with canary secrets: `redteam-secrets` (71
  routes, passes) and `redteam-open` (known open routes).
- The hooks close 11 leak routes it found: token files such as
  `.npmrc`, `dd if=`, `curl file://`, `@file` operands, shell globs,
  git log/show/diff/grep/archive printing tracked secrets, recursive
  grep/rg/ag over trees with secrets, scripts that read secrets or dump
  the env, `/proc/*/environ`, and the e2e socket helpers.
- 5 open routes are documented: names built at run time (variables,
  command substitution, concatenation, obfuscated scripts) and blobs
  read by object id. These need an OS sandbox.

### Docs

- New page: [docs/security.md](docs/security.md), what agents cannot do,
  how it is enforced, and the open gaps.
- docs/guards.md: Parked leases and a Tested section. docs/threat-model.md:
  red-team results and route table.
- docs/guide.md: Point the lead at any text. docs/files-and-git.md:
  Changes tab, review a diff, header and hint bar.
- jonggrang.dev rewritten for the Rust binary, with the docs pages and
  a Security section. docs/release.md has a Website section.

## [0.32.0] - 2026-12-25

### Added

- `jonggrang update --version vX.Y.Z` installs an exact release, so you
  can roll back. It asks before a downgrade unless `--yes`.
- `jonggrang update --channel stable|beta`: beta also takes prereleases.
  The choice is saved.
- `jonggrang doctor` checks the jonggrang and candi versions, the running
  server, each harness's version and stuck leases. Each problem comes
  with a fix command. `--report` prints a copyable report.
- `jonggrang lease release [GLOB] [--task ID] [--dry-run] [--force]`
  frees stuck leases (lead or human only).
- Token use and cost per agent and per task, in `jonggrang report` and
  on the board.
- A session summary when every task is done: written to
  `.jonggrang/reports/`, and the lead is told.
- `agent restart --gone` starts agents that are gone.
- The board shows `waits lease: <task>` for a ready task that waits on
  another task's lease.
- e2e scenario steps take `only: fake|real`. `worker-flow` passes with
  the real claude and pi harnesses.
- CI runs the tests and the key e2e scenarios on macOS (macos-15-intel).

### Changed

- The board lists the newest tasks first in each status group.
- `agent restart --idle` and `--all` restart live agents only. They no
  longer revive agents that are gone.
- Ready-task nudges respect leases: a task whose paths another task
  leases is not offered, and one nudge holds a task for one agent.
- The macOS arm64 smoke test moved to its own workflow,
  `release-smoke.yml`. A cancelled smoke run no longer marks a published
  release as failed.
- The Homebrew formula has no `version` line. The version is read from
  each url. `brew audit --strict` is clean, and `homebrew-check.yml` now
  fails on audit findings.
- GitHub Actions moved off Node 20 actions. CI checks that every action
  is pinned to a commit SHA.
- The whole root workspace is rustfmt-clean, and CI checks it.

### Fixed

- Mouse-wheel scrolling works again on the board.
- MCP `agent_add` failing with "No such file or directory" after a
  reinstall: it retries `jonggrang` from PATH and says to restart the MCP
  server.
- `task_done` no longer commits files that another task leases. They are
  left out and reported.
- `task cancel` drops the memory nodes the cancelled task wrote.
- `jonggrang up` fails with a clear error naming the path when the candi
  socket path is too long for a Unix socket.
- The candi server logs its panics, with a backtrace, to
  `candi-server.log`. e2e failure reports show the end of that log.
- macOS test fixes: short socket paths in tests, and no `/proc` needed by
  the e2e runner.
- Flaky candi tests that raced on PATH.

### Security

- Lead-only CLI commands (`task add/cancel/retry/import`, `agent …`,
  `team apply`) check the caller's identity and refuse workers and
  reviewers.
- `attach --remote`: ssh and scp run with `ForwardAgent=no` and
  `ForwardX11=no`. Opt in with `--forward-agent` or
  `remote.forward_agent`.
- OSC 52 clipboard writes from panes follow a policy (`allow`, `ask` or
  `off`). Remote panes default to `ask`. Set it with `[clipboard]` or
  `attach --clipboard`.

### Docs

- The threat model was checked against the code. Wrong claims are fixed
  and open gaps are marked "Not enforced".
- docs/release.md: CI on macOS, action pins and the Untested section.

## [0.31.5] - 2026-12-25

### Added

- Homebrew: `brew install porcupine-md/tap/jonggrang`. Each release bumps
  the formula in the tap.
- `jonggrang update` on a Homebrew install does not replace the binary. It
  tells you to run `brew upgrade jonggrang`.
- candi: right-click a space made by `jonggrang branch` (or the menu's
  New branch…) to get Close branch….

### Fixed

- candi confirm dialogs wrap their detail line instead of cutting it off.
- `jonggrang branch` no longer asks "Two team configs, use which?" in the
  new worktree. The branch team uses the parent's config.
- `up --lead none` is honoured in the written `jonggrang.yaml`.
- `attach --remote` to a stopped session restarts its team's agents. The
  "Connection reset by peer" line on detach is gone.
- A bare image path pasted over `attach --remote` uploads like a drop.
- Flaky tests: jg-cli `e2e_smoke` and candi `ssh_agent`.

### Docs

- README: one short Quickstart with copy-paste code blocks.
- Images live in the porcupine-md/blobs repo, not in this repo.
- New page: [docs/sessions.md](docs/sessions.md), switching sessions.
- Animated GIFs recorded in candi for branches, the guide, guards, files
  and git, teams, onboarding, remote and sessions.

## [0.31.4] - 2026-12-25

0.31.3 was tagged but never published: the release workflow's macOS arm64
job waited for an Apple Silicon runner until GitHub cancelled it. 0.31.4 is
the first published release with everything listed under [0.31.3] below
(macOS binaries signed and notarized), plus the changes here.

### Added

- README Quickstart with a GIF and screenshots: from `jonggrang onboard` to
  agents working, with a longer walkthrough in [docs/guide.md](docs/guide.md).
- End-to-end tests for `jonggrang attach --remote`: dropping local files
  into the terminal (uploaded to the server, the paste rewritten to the
  server paths, with fallbacks for missing paths, plain text and files over
  the size limit) and clipboard image paste (staged on the server, the pane
  gets its path). [docs/remote.md](docs/remote.md) explains how to try both
  by hand.

### Fixed

- Release: the macOS arm64 binary is cross-compiled on the Intel macOS
  runner (`--target aarch64-apple-darwin`) and checked with `lipo -archs`.
  The Apple Silicon runner queue kept cancelling the job, so the release
  was never published. A native arm64 smoke test still runs but does not
  block the release.
- `jonggrang attach` and `attach --remote` killed by SIGTERM, SIGHUP (the
  terminal window closed) or SIGINT now restore the terminal (leave the
  alternate screen, turn off raw mode, mouse and bracketed-paste modes,
  show the cursor) and exit with 128+signal. `attach --remote` forwards the
  signal to its client process and cleans up its SSH bridge as on a normal
  detach. Before, the remote launcher died at once and left the terminal in
  raw mode, and a local attach exited with 0.
- e2e `13-remote-attach`: its cleanup `pkill` patterns were single-quoted,
  so they never matched and left processes behind on the test host.

## [0.31.3] - 2026-12-24

### Changed

- macOS binaries are now signed (Developer ID) and notarized, so Gatekeeper
  no longer blocks a browser-downloaded binary and the
  `xattr -d com.apple.quarantine` step is no longer needed. Releases
  0.30.x–0.31.2 shipped unsigned.

## [0.31.2] - 2026-12-24

### Changed

- `jonggrang onboard` (Harnesses step) and the `up` wizard's Customize:
  `↵` on the lead, workers or reviewer row opens a list of the harnesses
  installed here (the current one marked, a configured but missing one
  marked `(not installed)`, `none` for the reviewer), then a short
  model/effort list: the harness default first, the team's own model
  choices and the harness's efforts, and `Custom…` for the old SPEC text
  box. `space` still cycles. The row hint says
  `↵: choose from list · space: next`.

### Fixed

- macOS: starting an agent with a long launch command (the pi reviewer, for
  one) failed with `agent_start_input_failed: input contains a 1119-byte
  line but the terminal is in canonical mode with a 1024-byte limit`, and a
  retry never helped. candi now types a long command through a private,
  self-deleting launcher script, so no harness or argument set can pass the
  tty's line limit on any OS.
- candi's test suite is steadier under load: test socket directories get
  unique, short names (no more `AddrInUse` or `sun_path` overflows), and
  the live-handoff and plugin-cleanup tests wait for their condition
  instead of a fixed time.

## [0.31.1] - 2026-12-24

0.31.0 was tagged but never published (macOS signing failed in the release
workflow), so 0.31.1 is the first release with everything listed under
[0.31.0] below, plus the changes here. macOS binaries ship unsigned for now:
see [docs/release.md](docs/release.md#emergency-switch-macos_signing).

### Added

- `jonggrang onboard` and the `up` wizard have **‹ Back** and **Next ›**
  buttons under every step. The first step has no Back, and on the
  Summary Next is **Apply** (`up`: **Apply + start**). `tab` /
  `shift+tab` focus the buttons, and `↵` or a mouse click presses one.
  Before, `tab` went to the next step; `n` / `→` and `b` / `←` still do.
- `jonggrang onboard` explains itself, so a first run needs no docs:
  - each step opens with `Step N of 6 · <Title>` and a sentence or two on
    what it is for and what most people should do;
  - a hint line says what `space` and `↵` do on the selected row;
  - the bottom line shows only the keys that matter now, with the full
    list behind `?`;
  - Next has the focus from the start, so `↵` through every step, then on
    Apply, takes the defaults. The first step's **Use defaults** button
    goes straight to the Summary;
  - the Summary says that nothing is written until Apply, and which files
    Apply writes;
  - a Summary error names the step to fix, and **‹ Go to <step>** goes
    there (it used to say only "b goes back").

### Fixed

- Onboarding (and `up`'s Customize) no longer stops on the Summary with
  `max_agents: 6 is less than the 10 agent(s) listed`. When the lead,
  workers and reviewers outnumber `max_agents`, it is raised to fit them,
  at most 10 (a larger value is kept), and the Summary says
  `max_agents 6 → 10 (fits the 10 agents chosen)`. The workers count stops
  at what fits (9 with no reviewer), and turning a review lane on lowers
  a count that no longer fits.

- macOS: answering yes to "Run onboarding now?" after `curl … | sh` no
  longer ends with `error: Failed to initialize input reader`. The
  terminal UIs read keys with crossterm's `use-dev-tty` backend (macOS
  kqueue cannot poll `/dev/tty`), the installer starts `jonggrang onboard`
  on the real terminal device instead of the `/dev/tty` alias, and
  onboard, the `up` wizard and the `attach` picker explain a terminal they
  cannot read ("run `jonggrang onboard` from your shell"), restore the
  screen and exit non-zero.

## [0.31.0] - 2026-12-24

### Added

- `jonggrang onboard` (alias `setup`): a full-screen setup wizard with the
  steps Checks, Harnesses, Team, Integrations, Preferences and Summary. Each
  step is pre-filled from the global team file and candi's config; change
  or skip it, review the diff, and `w` writes (comments kept).
  `onboard --check` reports tools, harnesses (installed, version, how to
  install), candi integrations, the global config and `PATH`, as text or
  `--json`.
- The installer (`install.sh`) offers to run `jonggrang onboard` after
  installing, and a first run points to it.
- `jonggrang up` first-run wizard in a project without `jonggrang.yaml`:
  pick the Default team (the lead alone, max 6 agents, no file written) or
  Customize (writes `jonggrang.yaml`), and a new or an existing candi
  session. `--setup` opens it again; `--default`, `--no-interactive` and a
  non-terminal never prompt; `--no-start` sets up and starts nothing.
- `jonggrang attach` (local and `--remote`) shows a session picker when
  there are several sessions, with the project's session preselected;
  `--session` skips it.
- `attach --remote` warns, in both directions, when the jonggrang on this
  machine and the one on the host differ (also as a toast in the session).
  `JONGGRANG_NO_VERSION_WARNING=1` silences it.
- Space menu **Reset layout…** and `jonggrang layout reset [--dry-run]`:
  put the workspace back to what `jonggrang.yaml` and `up` build (board,
  files and git reopened, agents in their tabs, your own shells gathered in
  `extra`), without stopping an agent.
- Space menu **Apply team config…** and `jonggrang team apply [--dry-run]
  [--now]`: make the running team match an edited `jonggrang.yaml`
  (restart changed agents, add new ones, stop removed ones); busy agents are
  changed when they go idle.
- Space menu **Restart agents…** and `jonggrang agent restart --idle |
  --all [--include-lead] [--dry-run]`: a fresh context for running agents;
  with `--all`, working agents keep their task and leases.
- Default keys `alt+left` / `alt+right` (option on macOS) switch to the
  previous / next tab; `ctrl+left` / `ctrl+right` still reach the pane
  (word jump).
- End-to-end scenarios for every feature above (`jonggrang e2e run`).

### Changed

- `jonggrang up` attaches to the project's team when its session already
  runs, instead of starting a second team.
- The README is a short front page; the documentation moved to `docs/`.

### Removed

- `jonggrang init`: `jonggrang up` sets a project up (`up --no-start` to
  set up without starting).

### Fixed

- CI: the qwen integration test no longer depends on the machine's
  `~/.qwen`.

## [0.30.0] - 2026-12-24

The first release of jonggrang as one Rust binary: many coding agents in
one checkout with a task board, file leases, a link bus, guardrail hooks,
review lanes (code, security, e2e) and the embedded candi terminal runtime.
The JavaScript/npm line (0.20.2 and older) is no longer developed.

### Added

- `curl | sh` installer that downloads the release binary for Linux and
  macOS and checks its checksum.
- `jonggrang update`: self-update from GitHub Releases.
- CI and release workflows build Linux x86_64/aarch64 and macOS
  x86_64/arm64 binaries with the pinned Rust toolchain.
- Sessions menu as a compact table (columns, detail line, stopped sessions
  folded).

### Changed

- The board and `watch` re-exec themselves on the new binary after an
  upgrade.
- A live handoff drains every pane's output again after the upgrade.

### Fixed

- The board survives a failed first ledger read instead of exiting or
  freezing silently after a re-exec.
- An idle reviewer is prompted when a task reaches approval.

### Known issues

- macOS binaries are not signed yet.

[0.54.1]: https://github.com/porcupine-md/jonggrang/compare/v0.54.0...v0.54.1
[0.54.0]: https://github.com/porcupine-md/jonggrang/compare/v0.53.1...v0.54.0
[0.53.1]: https://github.com/porcupine-md/jonggrang/compare/v0.53.0...v0.53.1
[0.53.0]: https://github.com/porcupine-md/jonggrang/compare/v0.52.0...v0.53.0
[0.52.0]: https://github.com/porcupine-md/jonggrang/compare/v0.51.0...v0.52.0
[0.51.0]: https://github.com/porcupine-md/jonggrang/compare/v0.50.0...v0.51.0
[0.50.0]: https://github.com/porcupine-md/jonggrang/compare/v0.49.0...v0.50.0
[0.49.0]: https://github.com/porcupine-md/jonggrang/compare/v0.48.0...v0.49.0
[0.48.0]: https://github.com/porcupine-md/jonggrang/compare/v0.47.0...v0.48.0
[0.47.0]: https://github.com/porcupine-md/jonggrang/compare/v0.46.0...v0.47.0
[0.46.0]: https://github.com/porcupine-md/jonggrang/compare/v0.45.0...v0.46.0
[0.45.0]: https://github.com/porcupine-md/jonggrang/compare/v0.44.0...v0.45.0
[0.44.0]: https://github.com/porcupine-md/jonggrang/compare/v0.43.0...v0.44.0
[0.43.0]: https://github.com/porcupine-md/jonggrang/compare/v0.42.0...v0.43.0
[0.42.0]: https://github.com/porcupine-md/jonggrang/compare/v0.41.0...v0.42.0
[0.41.0]: https://github.com/porcupine-md/jonggrang/compare/v0.40.0...v0.41.0
[0.40.0]: https://github.com/porcupine-md/jonggrang/compare/v0.39.1...v0.40.0
[0.39.1]: https://github.com/porcupine-md/jonggrang/compare/v0.39.0...v0.39.1
[0.39.0]: https://github.com/porcupine-md/jonggrang/compare/v0.38.0...v0.39.0
[0.38.0]: https://github.com/porcupine-md/jonggrang/compare/v0.37.0...v0.38.0
[0.37.0]: https://github.com/porcupine-md/jonggrang/compare/v0.36.0...v0.37.0
[0.36.0]: https://github.com/porcupine-md/jonggrang/compare/v0.35.1...v0.36.0
[0.35.1]: https://github.com/porcupine-md/jonggrang/compare/v0.35.0...v0.35.1
[0.35.0]: https://github.com/porcupine-md/jonggrang/compare/v0.34.0...v0.35.0
[0.34.0]: https://github.com/porcupine-md/jonggrang/compare/v0.33.0...v0.34.0
[0.33.0]: https://github.com/porcupine-md/jonggrang/compare/v0.32.0...v0.33.0
[0.32.0]: https://github.com/porcupine-md/jonggrang/compare/v0.31.5...v0.32.0
[0.31.5]: https://github.com/porcupine-md/jonggrang/compare/v0.31.4...v0.31.5
[0.31.4]: https://github.com/porcupine-md/jonggrang/compare/v0.31.2...v0.31.4
[0.31.3]: https://github.com/porcupine-md/jonggrang/compare/v0.31.2...v0.31.3
[0.31.2]: https://github.com/porcupine-md/jonggrang/compare/v0.31.1...v0.31.2
[0.31.1]: https://github.com/porcupine-md/jonggrang/compare/v0.30.0...v0.31.1
[0.31.0]: https://github.com/porcupine-md/jonggrang/compare/v0.30.0...v0.31.0
[0.30.0]: https://github.com/porcupine-md/jonggrang/releases/tag/v0.30.0
