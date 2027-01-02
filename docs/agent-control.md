# Agent control: what an agent can read and drive

This page lists every way jonggrang can be read and driven by a program.
It covers every `jonggrang` command and every candi socket API method, and
says for each one how an agent reaches it:

- **`--json`**: the CLI prints machine-readable output with stable fields.
- **Team MCP**: a tool of `jonggrang mcp`, the server every team agent gets
  (crates/jg-mcp). Tool names are given without the `mcp__jonggrang__`
  prefix.
- **Operator MCP**: the tool of the operator MCP server
  ([operator-mcp.md](operator-mcp.md)), which drives jonggrang from outside
  a team (projects, sessions, whole teams, the candi session, files and
  git, peers and the tunnel). Its tools, with their modes, parameters
  and results, are listed in the [API reference](api.md#tools); the
  [Feature → API](api.md#feature--api) table maps each feature to them.
- **Not exposed**: left out on purpose, with the reason.

`jonggrang <command> --help` is the contract. When this page and `--help`
disagree, trust `--help`.

## The `--json` contract

- `--json` is a global flag: `jonggrang --json task list` and
  `jonggrang task list --json` are the same.
- A command prints one JSON document on stdout: an object or an array,
  pretty-printed. `events` and `watch` print NDJSON instead (one event
  object per line), because they stream.
- **Errors** print one line, `{"error": "..."}`, on stdout, and exit
  non-zero. Exit 1 is a failed command (for example `not found: task t9`).
  Exit 2 is a usage error from argument parsing (an unknown subcommand, a
  missing argument). Without `--json`, errors print `error: ...` on stderr
  as before.
- `--help` and `--version` print text even with `--json`. They are not
  errors.
- Some commands print a state document and still exit non-zero: `doctor`
  when a check fails, `projects forget` when nothing was recorded, `update
  --check` with exit 10 when a release exists, and `issues list` / `issues
  show` when the forge CLI fails (their object then carries an `error`
  field next to the normal ones).
- Colour is always off with `--json`.

## Commands

Legend: ✓ yes, — no.

### Board, tasks and leases

| Command | `--json` | Team MCP | Operator MCP | Notes |
|---|---|---|---|---|
| `status` | ✓ | — | `team_status` | `--watch` is a loop for people |
| `task list` | ✓ | `task_list` | `task_list` | |
| `task get` | ✓ | `task_get` | `task_get` | |
| `task add` | ✓ | `task_add` (lead) | `task_add` | |
| `task import` | ✓ | — | `task_import` | a plan file inside the project; forge issues only by CLI |
| `task next` | ✓ | `task_next` | — | an agent's own loop; refused after a handoff or at the context limit until restarted fresh ([guards](guards.md#restart-fresh-before-claiming-again)) |
| `task current` | ✓ | `task_current` | — | an agent's own loop |
| `task done` | ✓ | `task_done` | — | an agent's own loop |
| `task block` | ✓ | `task_block` | — | an agent's own loop |
| `task wait` | ✓ | `task_wait` | — | an agent's own loop |
| `task retry` | ✓ | — | `task_retry` | |
| `task cancel` | ✓ | `task_cancel` (lead) | `task_cancel` | |
| `task revert` | ✓ | — | `task_revert` | confirm in control mode |
| `task handoff` | ✓ | `task_handoff` | — | an agent's own task; releases its leases |
| (none) | | `task_split`, `task_note` | — | MCP only: an agent's own task |
| `lease list` | ✓ | `lease_list` | — | |
| `lease release` | ✓ | `lease_release` | — | |
| (none) | | `lease_extend`, `lease_request`, `lease_requests` | — | MCP only: an agent's own leases |
| `diff` | ✓ | — | `diff` | on a terminal without `--json` it opens the diff viewer |
| `report` | ✓ | — | `report` | `--html FILE` writes a page |
| `events` | NDJSON | — | `events_wait` (candi and ledger events, one cursor), `events_history` (the last n) | `--follow` streams |
| (none) | | — | `gate_log` | the end of a task's newest gate log |

### Agents and review

`agent` is hidden from `jonggrang --help` (it is for scripts and tests) but
works: `jonggrang agent --help`.

| Command | `--json` | Team MCP | Operator MCP | Notes |
|---|---|---|---|---|
| `agent list` | ✓ | `link_list` | `team_status` | |
| `agent register` | ✓ | — | — | done by `up` and the harness launch |
| `agent add` | ✓ | `agent_add` (lead) | `agent_add` | |
| `agent stop` | ✓ | `agent_stop` (lead) | `agent_stop` | |
| `agent restart` | ✓ | `agent_restart` (lead) | `agent_restart` | |
| `agent forget` / `agent prune` | ✓ | `agent_forget` (lead) | — | |
| `agent hide` / `agent show` | ✓ | `agent_hide`, `agent_show` (lead) | — | |
| `agent place` | ✓ | `agent_place` (lead) | — | |
| `agent rename` | ✓ | `agent_rename` (lead) | — | |
| `pane prompt` | ✓ | `agent_prompt` (lead) | `agent_prompt` | |
| `review list` | ✓ | — | `review_list` | tasks awaiting approval with their lanes and reviewers |
| `review next` | ✓ | `review_next` (reviewer, lead) | — | a reviewer claims a lane; the lead claims nothing |
| `review approve` | ✓ | `review_approve` (reviewer, lead) | `review_approve` | one code path: `jg_mcp::tools_review` |
| `review reject` | ✓ | `review_reject` (reviewer, lead) | `review_reject` | |
| (none) | | `heartbeat` | — | an agent reports its context use |
| (none) | | — | `agent_prompt_list`, `agent_prompt_cancel`, `agent_prompt_send_now` | the prompt queue of busy agents |
| (none) | | — | `agent_interrupt` | presses esc in an agent's pane |
| (none) | | — | `agent_transcript` | one page of an agent's session log ([transcript](transcript.md)) |

### Messages and memory

| Command | `--json` | Team MCP | Operator MCP | Notes |
|---|---|---|---|---|
| `link send` | ✓ | `link_send` | `link_send` | the operator sends only to `name@peer`; local agents through `agent_prompt` |
| `link inbox` | ✓ | `link_inbox` | — | |
| `link list` | ✓ | `link_list` | `link_list`, `team_status` | |
| `link quote` | ✓ | — | — | the "Send to lead…" pane menu entry runs it |
| `memory list` / `show` / `search` | ✓ | `mem_search`, `mem_get` | `memory_search`, `memory_get` | |
| `memory add` | ✓ | `mem_add` | — | |
| `memory drop` | ✓ | — | — | |
| `memory doctor` | ✓ | — | — | |

### Teams, sessions and layout

| Command | `--json` | Team MCP | Operator MCP | Notes |
|---|---|---|---|---|
| `up` | ✓ | — | `team_up` | `--dry-run --json` prints the plan |
| `down` | ✓ | — | `team_down` | asks first on a terminal; `--yes` |
| `session move` | ✓ | — | `session_move` | |
| `runtime session …` | candi's own | — | `session_list`, `session_create`, `session_rename`, `session_kill` | `session_kill` is a confirm action |
| `branch` / `branch list` / `branch close` | ✓ | — | `branch` | `close` is a confirm action |
| `team show` / `team set` / `team apply` | ✓ | — | `team_get`, `team_set` | `team set` is a confirm action; `team apply` by CLI |
| `layout <tab> [preset]` | ✓ | — | `layout`, `layout_apply`, `layout_get` | `split_resize` resizes one split |
| `layout apply` / `layout reset` | ✓ | — | `layout_apply` | |
| `compact on` / `off` / `status` | ✓ | — | `compact` | |
| `board hide` / `show` / `toggle` / `status` | ✓ | — | `board_hide`, `board_show` | |
| `projects list` | ✓ | — | `projects_list` | |
| `projects add` / `forget` / `dir` / `ls` | ✓ | — | `projects_list` (`ls`, `dir`) | |
| `projects new` | ✓ | — | `project_new` | |
| `projects clone` | ✓ | — | `project_clone` | |
| `attach` | — | — | `project_open` | interactive: takes over the terminal. Equivalent: `up` then `projects list` / `session_list` |

### Panes (the team's own candi space)

| Command | `--json` | Team MCP | Operator MCP | Notes |
|---|---|---|---|---|
| `pane list` | ✓ | `pane_list` | `pane_list` | |
| `pane read` | ✓ | `pane_read` | `pane_read` | |
| `pane wait` | ✓ | `pane_wait_output` | `events_wait` | |
| `pane send` | ✓ | `pane_send` | `pane_send` | workers only into their own panes |
| `pane keys` | ✓ | `pane_keys` | `pane_keys` | workers only into their own panes |
| `pane split` | ✓ | `pane_split` (lead) | `pane_split` | |
| `pane close` | ✓ | `pane_close` (lead) | `pane_close` | |
| `pane move` | ✓ | `pane_move` (lead) | — | |
| `pane focus` | ✓ | `pane_focus` (lead) | `pane_focus` | |
| `pane run` | ✓ | `pane_run` (lead) | — | |
| `pane tab-create` / `tab-close` / `tab-rename` | ✓ | `tab_create`, `tab_close`, `tab_rename` (lead) | `tab_create`, `tab_close`, `tab_rename`, `tab_move` | |

### Setup, checks and integrations

| Command | `--json` | Team MCP | Operator MCP | Notes |
|---|---|---|---|---|
| `onboard` (alias `setup`) | ✓ with `--print` / `--yes` | — | — | the wizard is interactive; `--print` / `--yes` are its equivalent |
| `doctor` | ✓ | — | `host_info` (host, version, harnesses) | `--report` prints a text block for bug reports |
| `clean` | ✓ | — | `disk_status` (`clean --dry-run`) | the operator only reads what `clean` would remove |
| `autostart enable` / `disable` / `status` | ✓ | — | `autostart_status` | |
| `harness list` | ✓ | — | `harness_status` | |
| `notify show` / `notify test` | ✓ | — | `notify` (candi toast), `notifications`, `mark_seen` | |
| `security install` / `packet` / `gate` / `audit` | ✓ | — | — | the review lane runs them |
| `ci status` / `ci watch` | ✓ | — | — | |
| `issues list` / `show` / `pickup` / `pr` | ✓ | — | — | |
| `bot run` / `status` / `login` | ✓ (`login` runs gh/glab interactively) | — | — | |
| `update` | ✓ | — | — | replaces the binary: not for agents |
| `skill` | ✓ | — | — | |
| `e2e list` / `run` / `review` | ✓ | — | — | |
| `machine list` / `status` | ✓ | — | — | |
| `machine add` / `rm` / `rename` / `enable` / `disable` / `reconnect` | ✓ | — | — | `reconnect` needs a terminal; `add` asks on a terminal before it installs candi remotely |
| `machine mcp …` | ✓ | — | — | |
| `tunnel status` / `devices` | ✓ | — | `tunnel_status`, `tunnel_devices` | pairing, revoke and mode changes are never remote |
| `tunnel up` / `down` / `pair` / `join` / `revoke` / `mode` / … | ✓ | — | — | |
| `peer list` / `log` | ✓ | — | `peer_list`, `peer_log` | |
| `status --peers` | ✓ | — | `peer_status` | each peer's board as seen from a project |
| `peer invite` / `add` / `remove` / `mode` / `scope` / `rename` / `offers` / `accept` / `refuse` | ✓ | — | — | pairing, revoking and trust decisions stay with the user ([Peers: Security](peers.md#security)) |

### Exempt: interactive screens and protocol commands

| Command | Why | Non-interactive equivalent |
|---|---|---|
| `board` (no action) | full-screen TUI | `status --json`, `task list --json`, `events`, `watch --json` |
| `watch` | orchestrator loop | `--json` prints NDJSON events; `status --json` for a snapshot |
| `files` | full-screen viewer | `diff --json`, the operator's `files_list`, `files_read`, `grep` |
| `git` | full-screen git UI | `git` itself; the operator's `git_status`, `git_log`, `git_branches`, `git_diff`, `git_stage`, `git_unstage`, `git_commit`, `git_branch_switch` |
| `onboard` without flags | full-screen wizard | `onboard --print --json`, `team set`, `team show --json` |
| `attach` | takes over the terminal | `projects list --json`, `runtime session list --json` |
| `hook` | the hook protocol (harness JSON in, decision out) | none needed |
| `mcp` | the MCP server itself (JSON-RPC over stdio) | none needed |
| `runtime …` | candi's own CLI, passed through untouched | candi's own `--json` flags (`runtime session list --json`, `runtime api …`) |

## candi socket API

The candi socket API methods come from `candi/src/api/schema.rs`. "jonggrang
uses" names the command or tool that calls the method today. Any method can
be called by hand with `jonggrang runtime api …`. The operator MCP's
`candi_call` (config `candi_call: true`, full mode) is the generic escape
hatch for the methods with no tool of their own. The **Not exposed** column
lists the methods that tool refuses.

### Server, session and client

| Method | jonggrang uses | Operator MCP | Not exposed (why) |
|---|---|---|---|
| `ping` | runtime health checks | `candi_call` | |
| `server.stop` | `down` (per-project session left empty) | — | dangerous: stops every team in the session |
| `server.live_handoff` | — | — | dangerous: server binary swap |
| `server.reload_config` | — | `candi_call` | |
| `server.ssh_agent.register` | — | — | secrets: SSH agent forwarding |
| `server.agent_manifests` / `server.reload_agent_manifests` | — | `candi_call` | |
| `notification.show` | `notify` (toast) | `notify` | |
| `command.invoke` | — | `candi_call` | |
| `client.window_title.set` / `client.window_title.clear` | — | — | client UI only |
| `client_shell.surface.set` | — | — | client UI only |
| `session.snapshot` | — | `candi_call` | |
| `session.list` | the candi session picker | `session_list` | |
| `session.stop` | — | `team_down` | |
| `session.delete` | — | — | dangerous: destroys a session and its panes |
| `session.job.result` | `e2e run` | `candi_call` | |

### Workspaces and worktrees

| Method | jonggrang uses | Operator MCP | Not exposed (why) |
|---|---|---|---|
| `workspace.create` | `up` | `team_up` | |
| `workspace.list` | `up`, `down`, `projects list` | `workspace_list` | |
| `workspace.get` | `files`, `pane` | `workspace_list` | |
| `workspace.focus` | `up`, `attach` | `workspace_focus` | |
| `workspace.rename` / `workspace.move` / `workspace.move_block` | — | `candi_call` | |
| `workspace.report_metadata` | `up`, `files` | — | written by jonggrang only |
| `workspace.close` | `down`, `session move` | `workspace_close` | |
| `worktree.list` / `worktree.create` / `worktree.open` / `worktree.remove` | — (`branch` makes its own worktrees) | `candi_call` | |

A workspace's info (`workspace.list`, `workspace.get`) carries `branch`:
the git branch of its repo, absent outside a repo or on a detached HEAD.

### Tabs

| Method | jonggrang uses | Team MCP | Operator MCP |
|---|---|---|---|
| `tab.create` | `up`, `pane tab-create` | `tab_create` | `tab_create` |
| `tab.list` | `layout`, `files`, `pane` | (`pane_list`) | `tab_list` |
| `tab.get` | — | — | `tab_list` |
| `tab.focus` | `files`, `pane focus` | — | `tab_focus` |
| `tab.rename` | `pane tab-rename`, `agent rename`, `up` | `tab_rename` | `candi_call` |
| `tab.move` | `layout apply` | — | `layout_apply` |
| `tab.close` | `pane tab-close`, `layout reset` | `tab_close` | `tab_close` |

### Agents (candi's view of agent panes)

| Method | jonggrang uses | Team MCP | Operator MCP |
|---|---|---|---|
| `agent.list` / `agent.get` | the runtime client (crates/jg-runtime) | — | `team_status` |
| `agent.read` | — | (`pane_read`) | `pane_read` |
| `agent.explain` | — | — | `candi_call` |
| `agent.send_keys` | — | (`pane_keys`) | `pane_keys` |
| `agent.rename` | `agent rename` | `agent_rename` | `candi_call` |
| `agent.view.set` / `agent.view.clear` | — | — | `candi_call` |
| `agent.focus` | — | — | `pane_focus` |
| `agent.start` | the runtime client (crates/jg-runtime) | — | `agent_add` |
| `agent.prompt` | `pane prompt` | `agent_prompt` | `agent_prompt` |
| `agent.wait` | — | — | `events_wait` |

### Panes and layout

| Method | jonggrang uses | Team MCP | Operator MCP | Not exposed (why) |
|---|---|---|---|---|
| `pane.list` / `pane.get` / `pane.current` | `pane list` | `pane_list` | `pane_list` | |
| `pane.read` | `pane read` | `pane_read` | `pane_read` | |
| `pane.wait_for_output` | `pane wait` | `pane_wait_output` | `events_wait` | |
| `pane.subscribe` | — | — | — | a stream, not a call: a viewer of one pane (below) |
| `pane.send_text` | `pane send` | `pane_send` | `pane_send` | |
| `pane.send_keys` | `pane keys` | `pane_keys` | `pane_keys` | |
| `pane.write` | — | — | `pane_write` | |
| `pane.set_size` | — | — | `pane_resize` | |
| `pane.send_input` | `pane send`, the board (message delivery), `files` | — | `pane_send` | |
| `pane.split` | `pane split`, `pane run`, `up` | `pane_split`, `pane_run` | `pane_split` | |
| `pane.close` | `pane close`, `agent stop` | `pane_close` | `pane_close` | |
| `pane.move` | `pane move`, `agent hide` / `show`, `compact` | `pane_move` | `candi_call` | |
| `pane.focus` | `pane focus` | `pane_focus` | `pane_focus` | |
| `pane.zoom` | — | — | `pane_zoom` | |
| `pane.swap` / `pane.resize` / `pane.neighbor` / `pane.edges` / `pane.focus_direction` | — | — | `candi_call` | |
| `pane.layout` / `layout.export` / `layout.apply` / `layout.set_split_ratio` | `board hide` / `show` (`layout.export`) | — | `layout_apply` | |
| `pane.process_info` | the board and `watch` | — | `candi_call` | |
| `pane.rename` | `agent rename` | — | `candi_call` | |
| `pane.scroll` / `pane.clear` / `pane.selection.read` / `pane.copy_motion` / `pane.copy_search` / `pane.edit_scrollback` | — | — | `candi_call` | |
| `pane.input.set` | — | — | — | client UI only |
| `pane.link.activate` / `pane.link.resolve` | — | — | — | opens links on the user's machine |
| `pane.report_agent` / `pane.report_agent_session` / `pane.report_metadata` | harness integrations, `files` (`pane.report_metadata`) | — | — | written by harness hooks only: a forged report would impersonate an agent |
| `pane.clear_agent_authority` / `pane.release_agent` | — | — | — | identity: changes which agent owns a pane |
| `popup.close` | — | — | `candi_call` | |

### Events, integrations, plugins and jonggrang

| Method | jonggrang uses | Operator MCP | Not exposed (why) |
|---|---|---|---|
| `events.subscribe` | — | — | a stream, not a call: `events_wait` covers it |
| `events.wait` | — | `events_wait` | |
| `integration.list` | — | `candi_call` | |
| `integration.install` / `integration.uninstall` | — | — | writes harness config on the user's machine |
| `plugin.list` / `plugin.action.list` / `plugin.log.list` | — | `candi_call` | |
| `plugin.link` / `plugin.unlink` / `plugin.enable` / `plugin.disable` | — | — | installs or removes code that runs in candi |
| `plugin.action.invoke` | — | — | runs plugin code |
| `plugin.pane.open` / `plugin.pane.focus` / `plugin.pane.close` | — | `candi_call` | |
| `jonggrang.exec` / `jonggrang.exec.result` | the candi pickers (Sessions…, New project…) | — | dangerous: runs a jonggrang command as the user; the operator MCP calls jonggrang directly |
| `jonggrang.root` | the candi pickers | `candi_call` | |
| `pane.program_status` | — | `candi_call` | |
| `pane.mark_seen` | — | `mark_seen` | |

### Watching one pane (`pane.subscribe`)

`{"method":"pane.subscribe","params":{"pane_id":"…","scrollback_lines":1000}}`
answers with a snapshot (`result.subscribe`: `cols`, `rows`,
`alternate_screen`, `cursor` {x, y, visible, shape}, `scrollback` and
`screen` as ANSI rows separated by `\n`, `title`). The connection then stays
open, one JSON line per event: `{"event":"data","b64":…}` (raw PTY bytes,
ANSI included, starting exactly where the snapshot ends),
`{"event":"resize","cols":…,"rows":…}`, `{"event":"lagged"}` (the viewer fell
behind and was cut off: subscribe again) or `{"event":"exit"}` (the pane is
gone). A viewer never resizes the pane; send input with `pane.send_*`.

### Pane sizes, several clients and harness repaints

A tab has one size, set by one attached client: the one that last typed,
focused, resized or navigated there. When two clients of different sizes
view the same tab, activity in each one resizes the panes in turn. Each
resize sends SIGWINCH to every program in the tab, and agent harnesses
answer it by redrawing their whole screen:

| Harness | Redraw after a resize |
|---|---|
| pi (default full-screen UI) | alternate screen (`ESC[?1049h`); the frame is repainted inside synchronized output: `ESC[?2026h ESC[2J` … frame … `ESC[?2026l` |
| Claude Code (full-screen UI) | the same: `ESC[?1049h`, then `ESC[?2026h ESC[2J` … frame … `ESC[?2026l` |
| Claude Code (main screen, `CLAUDE_CODE_NO_FLICKER=0`) | cursor-up over its live region (about a screen of rows) and reprints it |

A view that shows these redraws as they arrive appears to jump up and back
down whenever a prompt is typed in the other client. Prompt delivery itself
(`agent.prompt`, the board's queued prompts, link nudges) does not cause a
redraw, and candi keeps the scroll position of a pane stable on output.

To show a team without resizing it:

- Attach the second view with `jonggrang attach --follow-size`
  ([A second view](sessions.md#a-second-view-follow-size)). The tunnel's term
  stream does this.
- Draw single panes from `pane.subscribe` (or the tunnel's pane stream): it
  never resizes, and its `resize` event reports the size the pane got.
- Treat `ESC[?2026h` … `ESC[?2026l` as one frame: present the screen only
  when the synchronized update ends (with a timeout), so a clear and its
  reprint are never shown apart.

### Reading history never scrolls an agent

A full-screen harness (pi, Claude Code) keeps its history inside its own
alternate screen, so candi has no scrollback for it. `pane.read` and
`agent.read` return only what candi holds: for such an agent, a `recent`
read of more lines than the screen gives the screen.

candi can also collect that history by scrolling the agent: it sends
mouse-wheel events to the idle harness, reads each screen, then scrolls it
back. Every viewer sees this as the pane scrolling up and back down, and the
harness repaints dozens of frames. Reads do this only when they ask for it
with `"scroll_history": true` (CLI: `jonggrang runtime pane read
--scroll-history`, `agent read --scroll-history`). Operator tools
(`pane_read`, the pane stream) and jonggrang itself never ask for it, so a
connected app that polls `pane_read` leaves the TUI and the agents still.

### Program status (OSC 7501)

Programs in a pane can report their status with OSC 7501
([notifications.md](notifications.md#program-status-osc-7501)). candi keeps
the records per pane and exposes them read-only:

- `pane.program_status` with `{"pane_id": "..."}` returns that pane's
  records; without `pane_id` it returns every pane in the session that has
  records. Result: `{"panes": [{pane_id, workspace_id, tab_id, records}]}`.
- Each record: `id` (`""` is the root, children look like `build/test`),
  `state` (`idle`, `working`, `blocked`, `done`, `error`), and when present
  `kind` (blocked: `permission`, `question`, `auth`), `app`, `progress`
  (working, 0 to 100), `message`, `title` (decoded text), plus `seen` (false
  for a done/error record nobody has looked at) and `updated_at_ms`.
- The event `pane.program_status_changed` (`{pane_id, workspace_id,
  records}`) is emitted whenever a pane's records change (a report, a clear,
  a prompt or the program exiting). Records the UI marks seen (the pane
  became visible) send no event.
- `pane.mark_seen` with `{"pane_id": "..."}` counts the pane as looked at,
  as focusing it would: a finished-unseen agent status (`done`) becomes
  `idle` and its unseen done/error records become seen. It answers the
  pane's `pane.get` info and emits `pane.agent_status_changed` and
  `pane.program_status_changed` for what changed.

Subscribe to it with `events.subscribe` (`{"type":
"pane.program_status_changed"}`, optionally with `pane_id`) or wait for one
pane with `events.wait` (`{"match_event": {"event":
"pane_program_status_changed", "pane_id": "…"}}`). The records are not part
of `pane.get` / `pane.list` yet; the operator's `pane_list` carries each
pane's `program_status`.

## Known limits

1. **`runtime …` ignores jonggrang's `--json`.** It is candi's CLI and is
   routed before jonggrang parses anything; candi's own `--json` flags work.
2. **`events` and `watch` stream NDJSON, not one document.** Readers must
   parse line by line. `events --since N` without `--follow` ends, so a
   caller can poll; the operator's `events_wait` long-polls candi's events
   and the ledgers' events behind one cursor.
3. **Partial output before an error.** A command that printed part of its
   output and then failed prints its `{"error": …}` line after it, so stdout
   holds two JSON documents. Rare (commands build their document before
   printing), but a strict parser should read the last line on a non-zero
   exit.

### Notes on coverage

- **The lead's planning commands have operator tools.** `task_retry`,
  `task_revert`, `task_import`, `memory_search`, `memory_get`, `team_get`,
  `team_set`, `layout`, `board_hide`, `board_show`, `compact`, `branch` and
  `report` each return the matching command's `--json` document
  ([operator-mcp.md](operator-mcp.md#tools)). The team MCP still has none
  of them (a team's lead reaches them through Bash); `memory drop` and
  `team apply` stay CLI only.
- **`events_wait` carries the ledger's events.** `task.*`, `review.*`,
  `agent.*`, `lease.*` and `operator.*` events of the projects in scope come
  with candi's, behind one cursor.
- **Operator MCP confirm prompt.** Control mode's confirm actions ask the
  user in candi ([Confirm](operator-mcp.md#confirm)) instead of being
  refused.

- **Review has a CLI.** `jonggrang review list|next|approve|reject`, all
  with `--json`, shares one code path (`jg_mcp::tools_review`) with the
  team MCP's `review_*` tools and the operator MCP's `review_approve` /
  `review_reject`: reviewers act in their lane; the lead, the human at the
  terminal and the operator act on the whole task. See
  [Review from the command line](guards.md#review-from-the-command-line).
- **`machine add` / `rm` / `rename` / `enable` / `disable` / `reconnect`
  honour `--json`.** candi's machine commands print one JSON document on
  success (`add`: `{id, label, target, session, enabled}`; `rename`:
  `{id, label}`; `rm`: `{id, removed}`; `enable` / `disable`: `{id,
  enabled}`; `reconnect`: `{id, label, status}`) and `{"error": "..."}` on
  stdout with a non-zero exit on failure. `remote::machine_args` passes the
  global `--json` to every machine subcommand.
