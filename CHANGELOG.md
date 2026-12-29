# Changelog

All notable changes to jonggrang are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions
follow [Semantic Versioning](https://semver.org/). How a release is cut:
[docs/release.md](docs/release.md).

## [Unreleased]

### Added

- e2e scenario `sdk` (`e2e/38-sdk.yaml`): the SDKs against a real
  `tunnel up --no-relay --lite 127.0.0.1:<port>` in the sandbox. The
  `jonggrang-sdk` examples pair over iroh and lite with approval, run
  `status`, `watch` and `term`. The C SDK's POSIX example, built into the
  sandbox, reads the board and approves a task that waits in approval,
  and the event log records that device. A read-only device is refused a
  write over both transports, revoke cuts a live watch (iroh) and a
  long-poll (lite), and `tunnel down` leaves nothing behind
  ([e2e](docs/e2e.md)).
- Lite transport in the Rust SDK (`jonggrang-sdk`): `Client::pair_lite`,
  `Client::connect_lite` and `LiteAddr` (TCP or WebSocket); `Client::connect`
  dials a `Machine` with `transport: "lite"`, and `Operator` works over either
  transport; example `lite` (pair, then `team_status`)
  ([SDKs: Lite transport](docs/sdk.md#lite-transport)).
- C SDK for embedded clients (`sdk/c`, MIT): portable C99, no malloc, the lite
  handshake on Monocypher behind a crypto interface, pairing and operator
  calls with a minimal JSON writer and reader; examples for POSIX, ESP-IDF and
  Arduino; handshake vectors shared with `jonggrang-sdk-core`
  ([SDKs: C SDK](docs/sdk.md#c-sdk-esp32-and-posix)).
- Lite transport on the tunnel daemon
  ([docs/tunnel.md](docs/tunnel.md#lite-devices)): `jonggrang tunnel up
  --lite [ADDR[:PORT]]` serves embedded devices on the LAN or a VPN over
  TCP and WebSocket (same port, default 7394, path `/jonggrang-lite/1`)
  with the `Noise_IK` handshake of `jonggrang-sdk-core`. Only the operator
  and pair streams; same allowlist, modes, expiry, revoke, rate limits
  and event log as iroh; replayed handshakes are dropped. Off by default,
  bare `--lite` binds LAN/VPN addresses only and a public bind warns.
  `jonggrang tunnel pair --lite` prints a code, the host id and the lite
  addresses instead of a ticket. `tunnel status` shows the lite addresses
  and each connection's transport. A device key is one identity on both
  transports: paired over iroh, it connects over lite too, and back.

- `jonggrang-sdk-core` ([docs/sdk.md](docs/sdk.md#core-crate-no_std)),
  the first embedded SDK step: a `no_std` + `alloc` crate with the
  protocol's stream kinds, frames, pairing and term messages, operator
  JSON-RPC types, and the lite transport's handshake
  (`Noise_IK_25519_ChaChaPoly_SHA256` on the ed25519 device key, specified
  in [docs/protocol.md](docs/protocol.md#lite-transport-embedded-clients))
  for devices such as the ESP32 that cannot run iroh. `jonggrang-sdk` and
  the tunnel daemon now share these types (no behaviour change over iroh).
  CI builds it for `thumbv7em-none-eabihf`.

- Rust SDK `jonggrang-sdk` ([docs/sdk.md](docs/sdk.md)), the second SDK
  step: a publishable crate that pairs a device (`Client::pair`), connects
  (`Client::connect`), calls the operator tools as typed methods (board,
  tasks, reviews, candi panes, diff, files) or raw (`call`), streams
  events, and opens the candi UI as a terminal (`Session::terminal`), with
  typed errors (not paired, revoked, mode too low, version mismatch).
  `FileStore` shares the device key and machines of `jonggrang tunnel
  join`. Examples: `status`, `watch`, `term`.

- Client protocol 1 ([docs/protocol.md](docs/protocol.md)), the first SDK
  step: the tunnel daemon serves two new stream kinds for your own
  clients. **operator** (`jonggrang/operator/1`) is the operator MCP as
  JSON-RPC lines, one server per stream, in the device's tunnel mode and
  scoped by the new `tunnel up --project`; calls are logged with the
  device. **term** (`jonggrang/term/1`) runs `jonggrang attach` in a pty,
  with resize and exit frames (control or full only).
  `jonggrang tunnel connect <machine> --operator` gives any stdio MCP
  client a remote host.

- `jonggrang tunnel` is done (step 6 of 6): remote access to a host's teams
  over iroh with no sshd and no open port. New e2e scenario `tunnel`
  (`jonggrang e2e run tunnel`, about 10 s, relays off, all on one machine
  in the sandbox): pair and join with approval at the host terminal,
  driving the host session over iroh as a `control` device, `attach
  --remote` with local MCP, mode enforcement (`control`, `full`,
  `read-only`), the ssh stream to a stand-in sshd, revoke closing a live
  attach, and `tunnel down` leaving nothing behind. [Tunnel](docs/tunnel.md)
  is now the user page (quick start, commands, security model, relays
  with a self-hosted iroh-relay, user service, troubleshooting), linked
  from the README, [Remote teams](docs/remote.md) and
  [From a phone](docs/phone.md); the roadmap lists it as M11.

- Side channels of `attach --remote` over the tunnel (step 5 of 6): local
  MCP forwarding (`jonggrang machine mcp`) now works for a joined tunnel
  machine: `mcp-forward` runs as an exec request and the reverse socket is
  a new fwd stream (host socket 0600 in a 0700 dir inside the local MCP
  runtime dir, removed on detach; the token check and allowlist stay in
  the local bridge). Dropped files go through daemon requests
  (`jonggrang-drop dir|put`), no host shell, so `control` devices may drop
  files. Pasted images and the clipboard ride candi's protocol as before.
  `read-only` devices get none of these. See
  [Tunnel](docs/tunnel.md#side-channels-over-the-tunnel).

- ssh through the tunnel (step 4 of 6): the host's ssh stream is now on by
  default for devices with mode `full` (`tunnel up --no-ssh` turns it off,
  `--ssh-port P` picks the sshd port; the old `--ssh` flag is accepted and
  does nothing). New `jonggrang tunnel connect <machine> --ssh`, an ssh
  `ProxyCommand`, so `ssh`, `scp`, `rsync`, `git` and VS Code Remote reach
  the host without an open port. `tunnel join` prints the `~/.ssh/config`
  block; `--ssh-config` writes it to `~/.ssh/jonggrang.conf` and, after
  asking on a terminal, adds one `Include` line to `~/.ssh/config`.
  `attach --remote <machine> --transport ssh` for a joined machine goes
  through it. See [Tunnel](docs/tunnel.md#ssh-through-the-tunnel).

- `jonggrang attach --remote <machine>` over the tunnel (step 3 of 6): a
  machine joined with `tunnel join` is reached over iroh, no sshd on the
  host; `--transport ssh|iroh` overrides. The session picker, version
  check, signals and detach work as over ssh; nothing is seeded on the
  host, a version mismatch is reported. New `jonggrang tunnel ssh-shim`,
  the ssh-compatible program candi runs for such a machine (only the ssh
  options candi uses; a plain `jonggrang …` command runs as argv, so a
  `control` device may attach). Errors name the cause: daemon not running,
  device not paired or revoked, mode too low, relay unreachable. See
  [Tunnel](docs/tunnel.md#attach-over-the-tunnel).

- `jonggrang tunnel` (in progress, step 2 of 6): a daemon on iroh (QUIC
  p2p, end-to-end encrypted, relay fallback) for remote access without
  sshd. `up [--relay URL]… [--no-relay] [--ssh] [--service]` (systemd user
  unit `jonggrang-tunnel.service` or launchd agent `dev.jonggrang.tunnel`),
  `down`, `status`; pairing with a ticket and a one-time code that you
  approve at the `tunnel pair` terminal or in an attached candi client
  (`pair`, `join`); `devices`, `revoke`, `mode`, `machines`, `log`. Devices
  get a mode (`read-only`, `control`, `full`) checked per stream and per
  command; revoke, a mode change or expiry closes their connections at
  once. Keys, the allowlist and saved hosts live in
  `<config>/jonggrang/tunnel/`, a guarded credential store agents cannot
  read; the commands that open the host or pair refuse to run for an
  agent. Attach over the tunnel comes in a later step. See
  [Tunnel](docs/tunnel.md).
- opencode agents get the local MCP servers an attached user forwards
  (`local-<name>`), as claude and codex agents do: a per-launch
  `OPENCODE_CONFIG_CONTENT` overlay, nothing written to disk, in
  opencode V2's `mcp.servers.<name>` shape with Code Mode off. The hook's
  allowlist and `localmcp.call` events understand opencode's
  `local-<name>_<tool>` tool names. See
  [Local MCP servers](docs/local-mcp.md#which-agents-get-them).
- Pi agents get the forwarded local MCP servers too (Pi 1.8 or later):
  jonggrang's Pi extension registers each `local-<name>` for the session
  (`pi.registerMcpServer`) from a per-launch `JG_PI_LOCAL_MCP` pane
  variable, so neither `~/.pi/agent/mcp.json` nor the project's
  `.pi/mcp.json` is written. The hook's allowlist and `localmcp.call`
  events understand Pi's `mcp__local_<name>__<tool>` tool names. See
  [Local MCP servers](docs/local-mcp.md#which-agents-get-them).
- The Antigravity CLI (`agy`) is a supported harness (`harness:
  antigravity`). It loads hooks and MCP servers only from `~/.gemini/config/`
  or the workspace, so each launch writes jonggrang's entries into the
  project's `.agents/hooks.json` (hook entry `jonggrang`) and
  `.agents/mcp_config.json` (servers `jonggrang` and the forwarded
  `local-<name>`), keeping your own entries; `~/.gemini` is never touched.
  Agents start with `--dangerously-skip-permissions` (not with `--ask`) and
  take `--model` / `--effort`. Built from the docs, not yet run with the
  real CLI. See [Harnesses](docs/teams.md#antigravity-cli-agy) and
  [Local MCP servers](docs/local-mcp.md#which-agents-get-them).

### Fixed

- opencode agents call the `jonggrang` MCP server's tools directly
  (`jonggrang_<tool>`): its entry now sets `codemode: false`, so opencode
  V2's default Code Mode no longer wraps them in generated code that the
  hooks and the skill's tool names do not see. Checked with opencode 2.6.7,
  which loads both `jonggrang` and the forwarded `local-<name>` servers
  from `mcp.servers`.

### Changed

- `jonggrang_sdk::Session::ticket()` returns `Option<&Ticket>` (`None` over
  the lite transport).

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
