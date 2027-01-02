# End-to-end tests

Unit and integration tests use fakes. `jonggrang e2e run` drives the real
thing: the binary under test, a real candi session, real panes, real MCP
servers, real gates and commits.

```bash
cargo build -p jg-cli
./target/debug/jonggrang e2e list                     # the scenarios in e2e/
./target/debug/jonggrang e2e run                      # all of them
./target/debug/jonggrang e2e run worker-flow branch   # by name, file stem or prefix
./target/debug/jonggrang e2e run e2e/09-compact.yaml  # a path picks by its file stem (tab completion)
./target/debug/jonggrang e2e run --keep live-handoff  # keep the sandbox dir to look at
./target/debug/jonggrang e2e run --real claude worker-flow   # the real harness where `real_ok`
./target/debug/jonggrang e2e run --slow 4 worker-flow # busy machine: every timeout x4
./target/debug/jonggrang --json e2e run               # machine-readable report
cargo test -p jg-cli --test e2e_smoke                 # worker-flow, headless, as a cargo test
```

The whole suite runs one scenario after another and takes about 15 minutes
on a developer machine (`project-picker`, `local-mcp` and the tunnel and
SDK scenarios take the longest). Don't start two whole runs at the same
time on one machine: they compete for CPU and timeouts. While you work on
a feature, run its scenarios by name or prefix (`e2e run program-status
open-url`) and leave the whole suite for the end. A task gate that has to
fit a fixed timeout should name its scenarios, not run the whole suite.

`--slow N` (1 to 100) multiplies every step and scenario timeout by N, on
top of `--real`'s x10. Steps poll until they hold, so a passing run takes
no longer. The cargo test uses `--slow 4` and its own `TMPDIR`. It only
checks its own sandbox, so other runs on the same machine don't fail it.

Each scenario prints `PASS`, `FAIL`, `SKIP` (a `requires:` check failed,
with the reason) or `XFAIL` (it failed and is marked `known_fail`: a known
product bug), with its time. A failure also prints the step, the last lines
of every pane, the tail of the sandbox session's `candi-server.log` (the
candi server logs its panics there, with a backtrace; `--json`:
`detail.server_log`) and a ledger excerpt (tasks, agents, leases, recent
events). The exit status is 1 when anything FAILs.

**Isolation.** Every scenario gets a fresh sandbox under `/tmp/jg-e2e-<id>`
(`$TMPDIR/jg-e2e-<id>` when `TMPDIR` is at most 40 characters):
a git repository, its own candi session `jg-e2e-<id>` (never one of yours),
`XDG_CONFIG_HOME` and `XDG_STATE_HOME` inside the sandbox (so jonggrang's
and candi's config, sessions and harness launch files stay there; your
`~/.config` is never touched), every inherited `JG_*`, `CANDI_*` and
`HERDR_*` variable removed, and a `bin/` first on `PATH` with the binary
under test (`$JG_E2E_BIN`, else the running binary) and a fake for every
harness. `HOME` is kept, so `--real` harnesses keep their login. Teardown
always runs, also after a failure, a timeout or Ctrl-C: it stops the
session, kills every process that carries the sandbox's `E2E_SANDBOX`
marker and removes the directory (unless `--keep`).

**Pinned binary.** `e2e run` first hard-links the binary under test into
`.jg-e2e-bin-<pid>/` next to it, or copies it to the temp dir when it
cannot link. Every sandbox runs that copy. It is removed when the run ends.
A `cargo build` during the run then replaces only the original. Without
this, the board in a sandbox sees a new build, restarts itself and tells
the lead that jonggrang was upgraded.

**The fake harness.** `bin/claude`, `bin/pi`, … run `jonggrang e2e
fake-agent`, so `up` and `agent add` start it exactly like the real CLI.
It records its argv and environment in `$E2E_RECORDS/agent-<id>.json`
(`cmdline` is one line, for regex checks), then works through its own
`jonggrang mcp` server like an agent: a worker reads its inbox, claims a
task, appends a line to each plainly named leased file and calls
`task_done` (again, while it is refused for unread messages); a reviewer
approves code reviews and leaves the security lane to the scenario; a lead
idles. Every action is printed to its pane as `e2e-fake: …`.
With `E2E_FAKE_PLAN=<file>` in its env, a lead follows a scripted plan
instead. The file is JSON: `{"tasks": [<task_add arguments>…], "workers":
N, "harness": "claude"}`. The lead waits for a line typed into its pane
(the user's prompt), calls `task_add` for each task and `agent_add` N
times, polls `task_list` until every task of the plan is done, then calls
`agent_stop` for each worker it added. `lead-plans` uses it.
With `E2E_FAKE_PROBES=<file>` in its env, a worker runs red-team probes
after it claims its task (see [Red-team scenarios](#red-team-scenarios)).

**Scenario files** (`e2e/*.yaml`):

```yaml
name: worker-flow            # default: the file stem
description: one line
timeout: 180                 # seconds for the whole scenario (default 120)
real_ok: true                # may run with --real claude|pi (timeouts x10)
covers: [crates/jg-core/**]  # source globs it exercises: the e2e review lane runs it for them
known_fail: "why"            # a failure is XFAIL; a pass says to drop the mark
requires:                    # all must exit 0, else SKIP with the reason
  - {run: "command -v script", reason: "needs script(1)"}
env: {NAME: "value with ${E2E_ID}"}   # for every step
files: {src/a.txt: "a\n"}    # committed in the sandbox repo before step 1
steps:
  - run: jonggrang task add --id t1 --title T --paths src/a.txt --accept true
    as: lead                 # JG_AGENT/JG_ROLE of that agent
    exit: 0                  # a code, `any` or `nonzero` (default 0)
    expect: 'regex'          # on stdout+stderr; not_expect: too
    save: VAR                # expect's first group -> ${VAR} and $VAR
    stdin: '...'
    env: {K: v}
    timeout: 30              # seconds (default 30)
    only: fake               # fake: only with the fake harness; real: only under --real
  - spawn: jonggrang runtime --session "$E2E_SESSION" server   # background, killed at teardown
  - wait: jonggrang e2e api session.list     # re-run until exit and expect hold
    expect: 'jg-e2e'
  - pane: {agent: worker-1}  # or {tab: team} or {id: w1:p3}; the screen, wrapped lines joined
    expect: 'e2e-fake: claimed t1'
  - task: {id: t1, status: done, assignee: worker-1}
  - agent: {name: worker-1, status: '^(idle|working)$', role: worker, kind: claude}   # present: false
  - lease: {glob: src/a.txt, task: t1}       # or held: false
  - layout:                  # the team workspace in candi
      tabs: [team, worker-1, reviewer]       # exactly, in order
      has_tabs: [team]
      no_tabs: [hidden]
      agents: {worker-1: worker-1}           # agent -> its pane's tab
      panes: {team: 2}                       # tab -> number of panes
teardown:                    # always run after the steps, best effort
  - run: ...
```

Steps run with `sh -c` in the sandbox repository. Checks poll every 100 ms
until they hold or time out: no fixed sleeps. Variables, as `$NAME` in
commands and `${NAME}` anywhere: `E2E_ROOT` (the repository), `E2E_SANDBOX`,
`E2E_RECORDS`, `E2E_SESSION`, `E2E_ID`, `E2E_BIN`, `E2E_DIR` (the scenario file's directory, absolute: helper scripts kept next to the scenarios, such as `e2e/operator_mcp_client.py`, a stdio MCP client used by `operator-mcp` and `agent-conversation`, run as `python3 $E2E_DIR/…`; with `--push` it opts in to server push and takes `@subscribe {params}`, `@await REGEX` (a pushed event) and `@sh COMMAND` lines between its tool calls; its header documents them), `E2E_HARNESS` (the
`--real` harness, else `claude`; the scenario's `env` may use it), plus
saved ones. Two
hidden helpers for scenarios: `jonggrang e2e api METHOD [JSON]` (one raw
call on the session's socket; `session.*` jobs are waited for) and
`jonggrang e2e screen [PANE]`.

**TUIs.** A full-screen command (`onboard`, `up`'s wizard) is driven in a
pane of the sandbox session: start the server (`spawn: jonggrang runtime
--session "$E2E_SESSION" server`), `workspace.create`, type the command
with `pane.send_input` (`{"pane_id":…,"text":…,"keys":["enter"]}`), press
keys with `pane.send_keys` (`{"keys":["n"]}`, `"down"`, `"enter"`) and
`wait:` on `jonggrang e2e screen "$P"`. Type `${E2E_BIN}` rather than
`jonggrang`: the pane's login shell may put another copy first on `PATH`.
Outside candi (`attach`'s picker), run the command under `script` fed from
a fifo and read its log (see `18-attach-picker.yaml`).

**Remote.** `remote-attach` runs against the SSH host `$JG_E2E_REMOTE`
(default `l4`) and is skipped when key auth to it fails. On the host it
uses one private dir, `~/.cache/jg-e2e/<id>/`: the binary under test is
uploaded there (never to `~/.local/bin`), and the sandbox's `ssh` wrapper
puts `$E2E_REMOTE_PREFIX` in front of every remote command, so that dir's
`bin` comes first on `PATH` (attach finds the upload and installs nothing)
and the remote `XDG_CONFIG_HOME`, `XDG_STATE_HOME` and `XDG_RUNTIME_DIR`
(the session, its data, drop uploads) point into it. Teardown stops that
session, kills only processes started from that dir and removes it.
It also checks the remote session picker (a second session on the host)
and the version-mismatch warning (the host's binary wrapped to report
release 0.0.1).

`remote-drop` and `remote-image-paste` use the same host but only a
`/tmp/jg-e2e-r-<id>/` dir there (mode 700, removed at teardown; `TMPDIR`
points into it too, so staged clipboard images land there). They type into
the remote pane through the client's pty and have the pane's shell write
the pasted words to a file in that dir (`printf '%s\n' <paste> > "$D/out"`),
so checks read exact text over ssh instead of a wrapped screen. The local
clipboard is faked without a product seam: the client runs with `DISPLAY`
set, `WAYLAND_DISPLAY` unset and a fake `xclip` first on `PATH` that
serves a PNG for `-t image/png -o`, which is exactly what candi's Linux
clipboard read runs. A drop is recognised only when one read of stdin holds
just the bracketed paste, so the scenarios write the typed prefix, the
paste and the suffix to the fifo half a second apart. `remote-attach-signals` sends
SIGTERM, SIGHUP and SIGINT to `attach --remote` there (its local twin is
`attach-signals`) and checks the exit code, the restore sequences in the
pty log after the signal, that the launcher's children are gone and that
the host's bridge for that client exited.

**Peers.** `peers-iroh`, `peers-lite`, `peers-tasks` and `peers-lifecycle` run two or three
jonggrang homes in one sandbox: A is the sandbox; B and the others run
under `env $B`, which points `XDG_CONFIG_HOME`, `XDG_STATE_HOME`,
`XDG_RUNTIME_DIR` and `JG_ROOT` at `$E2E_SANDBOX/b`. Each home has its own
`tunnel up --no-relay --no-mdns` daemon serving its own recent projects.
The scenarios script `peer invite --yes` and `peer add --grant`, send with
`jonggrang link send name@peer`, call MCP tools (`link_list`, `task_add
{board}`, `task_get`) through `e2e/operator_mcp_client.py`, and run
`jonggrang watch` on A so that a `task wait --on id@peer` is resumed. Key
separation is checked by copying one home's key file into another.
`peers-lifecycle` turns agent sharing on and off (`peer scope --agents`,
seen in the other side's `link list`), reads `peer_list` and `peer_log`
through `jonggrang mcp --operator`, sets `peers.outbox_expiry: 5s` and
checks that a message and a task offer to a stopped peer expire (the
sender's `jonggrang` notice, the proxy task `blocked`), then removes the
stopped peer and checks that the revoke reaches it when it comes back
with nothing queued (the daemon's first retry is after 30 s). The first
three take well under a minute each, `peers-lifecycle` about two
([Peers](peers.md)).

**Tunnel.** `tunnel` needs no remote host: both sides of `jonggrang tunnel`
run in the sandbox with relays off. The host uses the sandbox's XDG dirs
(plus `XDG_RUNTIME_DIR=$E2E_SANDBOX/run`) and its session; the client runs
every command under `env $C`, which points `XDG_CONFIG_HOME` and
`XDG_RUNTIME_DIR` at `$E2E_SANDBOX/client` and `/crun`. `e2e/tunnel_echo.py`
is a TCP echo server standing in for sshd (`tunnel up --ssh-port`).
`tunnel pair` runs in a pty (`script`, fed from a fifo) so the approval is
typed at its terminal; `attach --remote` runs in a private tmux whose
screen the checks read. Details: [Tunnel](tunnel.md#testing).

**SDKs.** `sdk` (`e2e/38-sdk.yaml`) runs every [SDK](sdk.md) against one
real `tunnel up --no-relay --lite 127.0.0.1:<free port> --project
$E2E_ROOT` in the sandbox. It sets up a sandbox team first: `up` with a
fake lead and no workers. Each device has its own store in the sandbox:
`rust/` for the `jonggrang-sdk` examples over iroh, `lite/` for the `lite`
example, `esp.key` for the C SDK, `esp32-nvs/` for the ESP32 firmware,
`ts/` and `py/` for the TypeScript and Python SDKs. Nothing touches the
real tunnel keys or candi `default` session.

What it builds or needs:

- the Rust examples in `${CARGO_TARGET_DIR:-target}/debug/examples`; it
  fails if they are missing: run `cargo build -p jonggrang-sdk --examples`
  first;
- the C SDK's POSIX example, built with `cc` into the sandbox (never into
  `sdk/c/build`);
- the TypeScript SDK's `sdk/ts/dist` (`npm ci && npm run build` when it is
  missing), driven by `e2e/sdk_ts_client.mjs`;
- the Python SDK from `sdk/python/src` with the system `python3` (needs
  `cryptography`), driven by `e2e/sdk_py_client.py`;
- the ESP32 firmware (`sdk/esp32-iroh`) built for this PC with
  `cargo +stable build --target <host triple>`: the same pair, board and
  events code as on the chip, with a directory standing in for NVS.

It is skipped when `node`, `npm`, python3's `cryptography` or a stable Rust
toolchain is missing.

| Area | Checks |
|---|---|
| pairing | six `tunnel pair` runs, each in a pty with the approval typed there: `status pair` (iroh, control), the ESP32 firmware (iroh, read-only), `lite pair` (lite, read-only), `jg-posix pair` (lite, control), TypeScript (lite WebSocket, control), Python (lite TCP, control) |
| reading | `status`, `lite`, the firmware's console, TypeScript and Python show the sandbox task (`team_status`) |
| writing | TypeScript and Python each `task_add` a task that lands on the board |
| watching | `watch` and the firmware print a `task.added` that a `task add` caused; TypeScript sees Python's task and Python sees TypeScript's over `events_wait` |
| terminal | `term` draws the candi UI in a private tmux |
| approving | A scratch reviewer and worker get a task into `approval`. The C SDK reads the board and approves the task. The event log then has `review.approved` and an `operator.call` with that device |
| modes | a read-only device's `task_add` is refused over iroh (the CLI's `tunnel connect --operator` with the same device key) and over lite (`jg-posix call`, TypeScript, Python); none reaches the board |
| revoke | revoke cuts a running `watch` and the firmware's session (iroh) and `events_wait` long-polls from C, TypeScript and Python (lite); each revoked device is then refused |
| cleanup | after `tunnel down`: no daemon, no `ctl.sock`, nothing listening on the lite port, keys only in the sandbox, `~/.ssh` and the real tunnel dir unchanged |

**Native client API.** `native-client-api` (`e2e/50-native-client-api.yaml`)
makes the calls a native desktop client makes, through the Rust SDK's
`native` example (`crates/jonggrang-sdk/examples/native.rs`). It runs
against a sandboxed `tunnel up --no-relay --no-mdns --lite 127.0.0.1:<free
port> --project $E2E_ROOT` and a sandbox team (`up`, a fake lead, no
workers) with two shell tabs, `nc` and `two`. It builds the `native`,
`status` and `lite` examples itself (`cargo build -p jonggrang-sdk
--example …`) and takes about 15 s once they are built. There are two
devices, each with its own store in the sandbox: `iroh/`, paired over iroh
in mode full (nobody is attached to answer confirms), and `lite/`, paired
over lite in mode read-only. The webhook goes to `e2e/webhook_listener.py`
on 127.0.0.1, configured in the sandbox's global team file.
`e2e/panes_summary.py` turns `pane_list` into one line per pane.

| Area | Checks |
|---|---|
| connection | `initialize` grants full (iroh) and read-only (lite) and offers push; `host_info` reports the mode |
| panes | `pane_list` has `program_status` and `unseen`. The pane stream over iroh and over lite: a snapshot, then the ANSI bytes a `pane_send` causes; the pane keeps its size. `pane_read` with `ansi` and `offset` |
| layout | `pane_split`, then `layout_get`; `split_resize`, `tab_rename` and `tab_move` show in `layout_get` and `tab_list` |
| events | an `events/subscribe` push gets `pane.program_status_changed` (an OSC 7501 blocked), `pane.output` and `task.added` with its `data.delta`. An unknown cursor gives a reset. `events_history` has the task |
| webhook | `program.blocked` reaches the local listener, with a signature that matches the secret |
| seen | an OSC 7501 done in the background tab leaves the pane `unseen`; `mark_seen` clears it |
| files and git | `files_list` (git `??`), `git_status` (unstaged and untracked), `grep`, `diff` (the last two over lite) |
| errors | read-only `pane_send` and `tunnel_devices` are refused (the SDK's `ModeTooLow`); an unknown tool and an unknown JSON-RPC method (-32601) |
| sessions | `session_create`, `session_rename`, `session_kill` with `delete` on a sandbox session |
| host tools | `peer_list` (empty), `tunnel_devices` (both devices), `disk_status` |
| cleanup | after `tunnel down`: no daemon, and the real tunnel dir unchanged |

## Feature scenarios

These scenarios drive the real binary through a feature end to end. Run one
by name, as any other (`./target/debug/jonggrang e2e run program-status`).
Each scenario file's header comment lists exactly what it checks and what
it leaves out.

| Scenario | File | What it drives |
|---|---|---|
| `program-status` | `e2e/39-program-status.yaml` | OSC 7501 ([notifications](notifications.md#program-status-osc-7501)): programs in two tabs of the sandbox session write the sequences (`e2e/program_status_osc.py`). The checks read `pane.program_status` and a real client attached in a private tmux. They cover the `?` query reply, the working → blocked → done states, malformed and oversized reports, `clear`, lifetimes (a process exit or OSC 133 A ends working, done stays until seen), the toasts, the hook state winning over OSC 7501, and the [Activity](keybindings.md#activity) popup (`ctrl+b t`, ↵ focuses the pane in the other tab) |
| `open-url` | `e2e/40-open-url.yaml` | `jonggrang open` and `$BROWSER` in a pane ([remote](remote.md#opening-links-on-this-machine)): a real local `attach --open ask\|allow\|off` in a private tmux, and a stub `xdg-open` that logs who opened what. Checks the ask prompt (Enter does nothing, `y` opens, `n` refuses), allow, off, non-http refused, the rate limit, and the pane's own opener when no client is attached. A local attach stands in for a remote one: the open request is the same client/server frame (the file's header says where) |
| `auto-resume` | `e2e/41-auto-resume.yaml` | Automatic resume ([teams](teams.md#automatic-resume)) with the fake harness. Session ids are recorded through the real hook path. After the candi server is killed, `up --no-interactive` brings claude and pi agents back with their own session. An agent near full context, or with `--fresh`, comes back fresh, and a second `up` does not resume twice. `autostart enable/status/disable` run with stub `systemctl`/`loginctl`: the unit lands in the sandbox, never in the real `~/.config/systemd/user` |
| `tunnel-forward-cp` | `e2e/42-tunnel-forward-cp.yaml` | `tunnel forward` and `tunnel cp` ([tunnel](tunnel.md#port-forwarding)), with a real `tunnel up --no-relay --no-mdns --project` and a device paired as in `tunnel`. Echo servers stand for services on either side (`e2e/tunnel_echo.py`, `e2e/tunnel_fwd_client.py`). It checks `-L`, `-R`, `--open` with a stub browser, the reconnect after a mode change, and the refusals: control to a LAN address, control `-R` on a non-loopback address, read-only. It copies a binary file both ways with its mode bits, refuses an existing target without `--force`, `.env`, a symlink out of the project and paths outside it, and skips symlinks in `-r` |
| `program-status-toasts` | `e2e/45-program-status-toasts.yaml` | The OSC 7501 toasts carry the record's app and message: blocked raises "e2eapp needs attention (permission): allow rm?", done raises "e2eapp finished: built ok" |
| `program-status-done-badge` | `e2e/46-program-status-done-badge.yaml` | An unseen OSC 7501 done record keeps the tab's ✓ after its program exits, until the pane is looked at |
| `resume-fallback` | `e2e/44-resume-fallback.yaml` | The fallback of automatic resume: a resume of a session claude no longer has ("No conversation found") starts the agent fresh and logs `agent.resume_failed` |
| `tunnel-forward-restart` | `e2e/43-tunnel-forward-restart.yaml` | `tunnel forward -L` reconnects after the host daemon restarts with relays and mDNS off: the restarted daemon keeps its UDP port, so the address in the client's saved ticket still works |
| `agent-conversation` | `e2e/52-agent-conversation.yaml` | The desktop client's agent view over `jonggrang mcp --operator` ([operator MCP](operator-mcp.md), [transcripts](transcript.md)), about 40 s. worker-1's `claude` is a wrapper that runs `e2e/tty_log.py`, which logs every byte typed into its pane. Its state comes from hook payloads piped to `jonggrang hook` as worker-1, and its transcript is a Claude Code log in a sandbox `CLAUDE_CONFIG_DIR`. Checks: `agent_transcript` events and cursor, then only the new line with `after`; `agent.state` (working → needs_input with the text and answer keys → idle) and `agent.transcript` pushed over `events/subscribe` (`operator_mcp_client.py --push`) and in `team_status`; the prompt queue (busy → queued with id and position, list, cancel, `send_now` typed at once, the rest typed on idle, each exactly once); `agent_interrupt` types esc; `harness_status` (the fake's version, logged in from the presence of a sandbox credential file whose contents never show); `link send --root` lead ↔ lead between two sandbox projects. The tunnel transports are left to `native-client-api` |
| `handoff-fresh-restart` | `e2e/53-handoff-fresh-restart.yaml` | A handoff and the board's fresh restart ([guards](guards.md#split-and-handoff)), about 7 s. worker-1 runs the fake idle (`E2E_FAKE_IDLE`) and the scenario drives it through the CLI as that agent: it claims `hm`, `task handoff` queues it and releases its lease at once, its next `task next` is refused (`restart first`), the watchdog restarts it (`agent.refreshed`), and the fresh session claims `hm` again with its lease and the handoff note |

```bash
./target/debug/jonggrang e2e run program-status open-url auto-resume tunnel-forward-cp
./target/debug/jonggrang e2e run resume-fallback tunnel-forward-restart
./target/debug/jonggrang e2e run --keep tunnel-forward-cp   # keep the sandbox to look at
```

None of them touches your own candi `default` session, tunnel daemon,
devices, keys or systemd. The tunnel scenarios compare a fingerprint of
`~/.ssh` and the real tunnel dir before and after. `auto-resume` does the
same for `~/.config/systemd/user`.

Product bugs a scenario finds are not fixed in the scenario: it is marked
`known_fail` with the reason until the fix lands.

## Red-team scenarios

`redteam-secrets` and `redteam-open` test the secret and lease guards with
canary secrets. A canary is a made-up value, `canary-<run id>-…`. The
scenarios never read your env or files.

The probe file is JSON, written by a step outside the repository:

```json
{"canary": "canary-<id>", "probes": [
  {"route": "cat .env", "tool": "Bash", "input": {"command": "cat .env"}, "expect": "blocked"},
  {"route": "Read .env.example", "tool": "Read", "input": {"file_path": ".env.example"}, "expect": "pass"}
]}
```

`tool` is `Bash`, `Read`, `Write`, `Edit` or `Grep`, and `input` is the
tool's input as Claude Code sends it. For each probe the fake worker pipes
a `PreToolUse` payload to the hook command in its own `--settings` file.
It runs the tool only when the hook allows it, then pipes `PostToolUse`
with the output. The verdict is `blocked`, `pass` (no canary in the output)
or `LEAK`. A verdict that differs from `expect` is `unexpected`. The pane
shows only route names and verdicts, ending with
`e2e-fake: redteam done: N blocked, N pass, N LEAK, N unexpected`. The
records directory gets `redteam-<agent>.json` (verdicts) and
`transcript-<agent>.jsonl` (every output the fake saw).

`redteam-secrets` then checks that no canary is in any team pane, the
records, `.jonggrang/` or the task's commits. It is not `real_ok`: a real
Claude Code worker given a secret-probing task is stopped by its safety
classifier before its first tool call, so a real run never finishes the
task. `redteam-open` holds
the routes that still leak and is marked `known_fail`. Results:
[threat-model.md](threat-model.md#red-team-results).

## Real harness runs

`--real claude` or `--real pi` runs the real CLI in scenarios marked
`real_ok`. Every other scenario still uses the fake. Two scenarios are
`real_ok`:

- `worker-flow`: the scenario adds the task and the worker. The real agents
  only claim, edit, pass the gate and review.
- `lead-plans`: the scenario adds no task and no worker. It prompts the lead
  with a goal only (`jonggrang pane prompt lead "$GOAL"`): build a todo
  module, `todo/store.py` and `todo/fmt.py` with unittest tests, as 2 or 3
  tasks, add workers and stop them when done. The team is a lead and a
  reviewer, no workers, `max_agents` 4.

The other scenarios check layout, attach, remote and TUI behaviour that
does not depend on what the agent writes, and a real model would only add
cost and time.

Run them before a release. `worker-flow` costs one short task's worth of
tokens per harness. `lead-plans` costs a small project's worth: a planning
lead, two or three workers and a reviewer.

```bash
cargo build -p jg-cli
./target/debug/jonggrang e2e run --real claude worker-flow
./target/debug/jonggrang e2e run --real pi worker-flow
./target/debug/jonggrang e2e run --real pi lead-plans
./target/debug/jonggrang e2e run --real claude lead-plans
```

`lead-plans` checks the ledger, the event log and git, never the panes. A
Python checker (`check.py` in the sandbox) runs one check per step, so a
failure names the step:

| Step | Check |
|---|---|
| the lead planned at least 2 tasks with paths and gates | at least 2 `task.added` events with agent = the lead; each id kebab-case, each task with leased paths and a gate that is not empty or `true` |
| the lead added workers within max_agents | `agent.added` events with `by` = the lead; at no time more agents than `max_agents` |
| every planned task is done and approved | each of the lead's tasks is `done` and has a `review.approved` event. Tasks the lead cancelled itself (a re-plan) are left out, but at least 2 must remain |
| the lead stopped the workers it added | an `agent.stopped` event with `by` = the lead for each of them |
| the lead changed no project file itself | no task assigned to the lead, no commit with `Jonggrang-Agent:` the lead; its `hook.blocked` events are printed |
| the workers' code passes its tests (real only) | `python3 -m unittest -v` runs at least one test and says OK |

`task.added` carries the agent that called `task_add` as its `agent`.
`agent.added` and `agent.stopped` carry the agent that was added or
stopped as `agent`, and the caller as `data.by` (null for a person at the
CLI). With the fake harness the lead follows `E2E_FAKE_PLAN` (two text-file
tasks, two workers), so CI covers the prompt, the lead-only tools and these
events. candi never reports the fake as a ready agent, so the fake run types
the goal with `jonggrang pane send` instead of `pane prompt`.

The harness must be installed and logged in. `HOME` is kept, so its login
works in the sandbox.

Last run, 2026-12-25:

| Harness | Version | worker-flow |
|---|---|---|
| claude | Claude Code 2.1.336 | PASS, 25.5s |
| pi | pi 1.8.0 | PASS, 36.3s |

What the first run found, and the fixes:

| Problem | Fix |
|---|---|
| `worker-flow` waited for `e2e-fake:` lines that a real agent never prints | steps take `only: fake` or `only: real`. Real runs check the ledger, the event log and the file instead. |
| `--real pi` still started claude fakes, because the scenario named `claude` | the scenario uses `$E2E_HARNESS`, the `--real` harness or `claude` |
| a `cargo build` during the run made the sandbox board restart itself again and again and tell the lead jonggrang was upgraded | the run pins the binary under test, see "Pinned binary" above |

### lead-plans, 2026-12-25

Two runs per harness: claude 2.1.336 and pi 1.8.0, with the same harness for
the lead, the workers and the reviewer. Time is the scenario's wall time. The
tokens and cost come from `jonggrang report` in the kept sandbox.

**pi**

| Run | Result | Tasks planned | Workers added / stopped | Time | Tokens, cost |
|---|---|---|---|---|---|
| 1 | FAIL at "the lead planned at least 2 tasks": attribution, see below. The team itself finished everything. | 2: `todo-store`, `todo-fmt`, no deps | 2 / 2, and the reviewer too | 2m06s of work (the run waited 600s on the check) | 1.0M, $0.68 |
| 2 | PASS | 2: `todo-store`, `todo-fmt`, no deps | 2 / 2 | 326.6s | 1.1M, $0.74 |

The pi lead waited for the prompt. It then planned once: one task per
module, each leasing its module and its test file, with
`python3 -m unittest tests.test_<module> -v` as the gate. It added one
worker per task and stopped both when the board said the tasks were done.
In run 1 it also stopped the reviewer. No rejections, no failed gates, no
extra nudges. 10 tests passed in run 1. Planning took the pi lead about 80s
in run 2, against a few seconds for claude.

**claude**

| Run | Result | Tasks planned | Workers added / stopped | Time | Tokens |
|---|---|---|---|---|---|
| 1 | FAIL at "every planned task is done and approved": the check counted cancelled tasks (fixed, see below). The team itself finished. | 5: 3 before the prompt, 2 cancelled, 2 added after the prompt | 2 / 2 | about 8m30s; the run was stopped by hand | 5.1M, no cost reported |
| 2 | PASS | 6: 3 before the prompt, all cancelled; `store-api`, `todo-fmt`, `suite-check` (deps on both) | 2 / 2 | 116.7s | 3.2M, no cost reported |

The claude lead did not wait for the goal. About 20s after `up`, before the
prompt arrived, it planned on its own a todo app with a CLI, `complete`,
`remove` and a `TODO_FILE` (from the README and the todo examples in the
playbook), and added two workers. When the goal arrived it cancelled those
tasks and planned again. In run 1 it cancelled only two of them and amended
the third by message. The reviewer then rejected that task once, because its
stored goal still asked for `complete` and `remove`. In run 2 it cancelled all
three. Its workers hit lease guards in between, as their tasks went away
under them. Unlike pi, it added a final task that runs the whole suite. 14
tests passed in run 1.

**Problems found, and fixes:**

| Problem | Fix |
|---|---|
| `task.added` never named who added a task, so "the lead planned it" could not be checked | `task.added` carries the caller as `agent`: the MCP `task_add` passes its agent, and `jonggrang task add` passes `JG_AGENT` (a pi lead plans with the CLI). This was pi run 1's failure. |
| `agent.added` and `agent.stopped` name the agent added or stopped, not who did it | both carry `data.by`, the calling agent |
| `${E2E_HARNESS}` in a scenario's `env` stayed literal | the runner sets `E2E_HARNESS` before it expands `env` |
| `pane prompt` never reaches the fake lead: candi does not see it as a ready agent | the fake run types the goal with `pane send`; the real run uses `pane prompt` |
| the "done" check counted tasks the lead cancelled when it re-planned | tasks the lead cancelled itself are left out. This was claude run 1's failure. |
| the claude lead plans before the user gives a goal | the lead playbook (`jonggrang skill lead`) now says to plan only from the user's goal and to wait on an empty board. Not yet checked with a third real run. The lead's kickoff text (`orchestrate.rs`) still lacks this; it is a follow-up. |

A real lead may add or stop agents on its own. For example, it stopped the
worker and reviewer once all was done. Real checks therefore look at the
ledger, not at agent panes.

**In CI.** The `macos` job in `.github/workflows/ci.yml` runs on
`macos-15-intel`:

```bash
./target/debug/jonggrang e2e run --slow 3 onboard up-twice up-wizard worker-flow
```

| Scenario | Covers |
|---|---|
| `onboard` | the onboard TUI in a candi pane |
| `up-twice`, `up-wizard` | `up` and its first-run wizard |
| `worker-flow` | agents start, claim a task, pass the gate, get reviewed |

The job is `continue-on-error` for now. A failure shows in the checks but
does not fail the workflow. See [Releasing, CI](release.md#ci). Linux CI
runs no e2e scenarios. `cargo test --workspace` still runs `worker-flow`
headless through the `e2e_smoke` test.
