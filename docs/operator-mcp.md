# Operator MCP

`jonggrang mcp --operator` is an MCP server for an **outside agent**, such as
a personal assistant or any MCP client, that drives jonggrang and candi
**the way you do**. It is not a team member. It opens, starts and stops
project teams, moves them between candi sessions, and plans and steers a
team's board with the lead's authority.

The plain `jonggrang mcp` (without `--operator`) is the team members' server
(`task_*`, `lease_*`, `link_*` tools). Don't give it to an outside agent.

## Quick start

1. Have candi running and attached (`jonggrang attach`), so control mode
   has somewhere to ask you before a risky action.
2. Register `jonggrang mcp --operator` in your MCP client as a stdio
   server: see [Hermes Agent](#hermes-agent), [OpenClaw](#openclaw), or
   any client that starts a command and speaks MCP over its stdin/stdout.
3. Start with the narrowest scope that does the job: `--mode read-only` to
   watch, and `--project` for each project the agent may touch.
4. Ask the agent for something small, such as "list my jonggrang projects"
   (`projects_list`) or "what is the team in ~/code/app doing?"
   (`team_status`).
5. Look at what it did: `jonggrang events | grep operator.call` in the
   project (see [The log](#the-log)).

Try it by hand without a client:

```bash
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"me","version":"0"}}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"projects_list","arguments":{}}}' \
  | jonggrang mcp --operator --mode read-only
```

## Run it

The transport is stdio only. Run it locally, on another machine over SSH,
or on another machine over the tunnel with no sshd
([Over the tunnel](#over-the-tunnel-another-server)):

```bash
jonggrang mcp --operator                       # control mode, every project
jonggrang mcp --operator --mode read-only      # look, never touch
jonggrang mcp --operator --project ~/code/app --project ~/code/api
ssh host jonggrang mcp --operator --mode full  # a team on another machine
jonggrang tunnel connect host --operator       # the same over the tunnel, in the device's paired mode
```

Register it in your MCP client as a stdio server with that command line
([examples](#connect-an-mcp-client)).

| Flag | What |
|---|---|
| `--operator` | serve the operator tools instead of a team member's |
| `--mode read-only\|control\|full` | authority (default `control`, see [Modes](#modes)) |
| `--session S` | the candi session in scope (default: `$CANDI_SESSION`, else the shared `default` session) |
| `--project PATH` | allow only this project root; repeatable. Other projects are invisible and refused |
| `--allow-session NAME` | limit the operator to this candi session; repeatable. See [Allowed sessions](#allowed-sessions) |

### Startup failures

A server that cannot start exits before its first reply. Just before it
exits, it prints its reason to stderr: a human line, a `hint:` line, and
then one JSON line. A client (often behind ssh) reads the JSON line:

```json
{"jonggrang_error": {"code": "mode", "message": "invalid mode `root`; use read-only, control or full", "hint": "pass --mode read-only, control or full"}}
```

Each code has its own exit status, so a client that sees only the status
can still classify the failure:

| Code | Exit | When |
|---|---|---|
| `no_project` | 80 | a `--project` root that is not a directory on the host |
| `not_found` | 81 | something named on the command line is not there (reserved) |
| `not_running` | 82 | candi is not running for the session (reserved) |
| `version` | 83 | the host does not know a flag the client sent: the host is older than the client. Update the host (`jonggrang update`) or drop the flag |
| `mode` | 84 | the requested mode or scope is not allowed: an unknown `--mode`, or a `--session` outside `--allow-session` / `operator.sessions` |
| `config` | 85 | the global team file (`~/.config/jonggrang/jonggrang.yaml`) cannot be read or is not YAML, or its `operator:` block has a bad value |
| `auth` | 86 | pairing or the device was refused (reserved) |
| `usage` | 87 | a malformed command line, such as a flag without its value |
| `internal` | 88 | anything else: the host's I/O or a bug |

- The codes reuse the operator [error codes](#granted-mode-error-codes-and-pending-confirms)
  where they mean the same thing. A newer host may add codes: treat an
  unknown one as `internal`. "Reserved" codes are part of the contract
  but this version does not emit them yet.
- Other exit statuses keep their usual meaning: 0 the client closed
  stdin, 1 any other error, 126/127 the shell could not run `jonggrang`,
  255 ssh failed.
- `--help` and `--dump-spec` are not failures: they print as before.
- A global team file that is not valid YAML stops the operator server
  (`config`). An agent's own MCP server still ignores it.
- The Rust SDK's stdio transport turns this line into `Error::Startup`
  ([SDKs](sdk.md#stdio-transport)).

## Config

The flags override an `operator:` block in the global team file
(`~/.config/jonggrang/jonggrang.yaml`, `$XDG_CONFIG_HOME` honoured):

```yaml
operator:
  mode: control        # read-only | control | full
  session: default     # the candi session in scope
  projects:            # allowlist; empty or missing = every project
    - ~/code/app
    - ~/code/api
  sessions:            # allowed sessions; empty or missing = no limit
    - default
  candi_call: false    # true: list the raw candi_call tool (full mode only)
  confirm_timeout: 120 # seconds a confirm waits for your answer, then denies
  webhook:             # opt-in push on needs-you events: notifications.md#webhook
    url: https://push.example.test/jonggrang
    secret_env: JG_WEBHOOK_SECRET
```

A list flag (`--project`, `--allow-session`) replaces its config list.

### Allowed sessions

`--allow-session NAME` (repeatable, or `operator.sessions`) limits the
operator to those candi sessions. `jonggrang tunnel up --session S` starts
its operator streams this way ([tunnel](tunnel.md)).

- `session_list` shows only the allowed sessions.
- `projects_list` keeps only projects whose space lives in an allowed
  session: its `session` when the team runs, else its `last_session`. The
  project allowlist still applies on top.
- A recorded project outside them is refused by name or path
  (`no project … in this operator's scope`). A directory that is not a
  recorded project is taken only by `project_open`.
- `session_move` to a session that is not allowed is refused:
  `session X is not shared by this operator`. So are `session_create`,
  `session_rename` (either name) and `session_kill` of one.
- With a project allowlist (`--project`), `session_kill` and
  `session_rename` also refuse a session that holds a project outside it
  (its team runs there, or it is stopped with that session as its last one):
  `session X holds project Y outside this operator's scope`. Creating a new,
  empty session is allowed.
- The session in scope (`--session`) must be one of them: an explicit
  `--session` outside the list is an error; without one, the default
  session is kept when allowed, else the first allowed is used. The candi
  tools act only on that session.

### Panes in other sessions

One operator connection can reach the panes of every candi session in its
scope, so an app that shows every project on a machine needs only one.

- **Sessions in scope**: the operator's own session, the sessions that run
  a project in its scope (the same rules as `projects_list`: `--project`
  and the allowed sessions), and the sessions the operator config allows
  (`operator.sessions` / `--allow-session`). Other candi sessions of the
  user (e.g. `default`) appear only when allowed. Anything else is refused:
  `session X is outside this operator's scope`.
- **Qualified ids.** Every pane carries `session` and `qualified_id`
  (`<session>/<pane>`, e.g. `jg-api/w1:p1`; pane ids repeat across
  sessions). `id` stays bare in the operator's own session and is the
  qualified id in any other. Every pane tool (`pane_read`, `pane_send`,
  `pane_keys`, `pane_split`, `pane_close`, `pane_focus`, `pane_zoom`,
  `split_resize`) takes either form; a bare id means the own session, as
  before.
- **`session` / `project`.** `pane_list`, `pane_read`, `pane_send` and
  `pane_keys` also take `session`, or `project` (the session that runs it),
  instead of a qualified id. `pane_list` without them lists the own session;
  `all_sessions: true` lists every session in scope (the own one first) and
  names a session it could not reach in `unreachable: [{session, error}]`.
- **Events.** `events_wait` and `events/subscribe` take `session` (or a
  qualified `pane`, or a single `project`) to watch that session's candi
  events instead of the own one's. Those events carry `session` and
  qualified pane ids. A cursor from another session starts over
  (`reset: true`).
- **Pane stream.** The [pane stream](protocol.md#pane-stream) takes a
  qualified id as its `pane`.
- **Lazy.** The server connects to another session's candi socket on the
  first call that needs it and keeps the connection; a failed call drops
  it, and the next one dials again.
- **Agents follow their project.** Every agent-scoped tool
  (`agent_interrupt`, `agent_prompt` when it types the prompt now,
  `agent_stop`, `agent_restart`) goes to the candi session the agent's
  project runs in (its `.jonggrang/runtime.json`), never to the
  connection's own session unless the project runs there. A connection
  bound to a stale, stopped session still reaches the agents of a running
  project. When the project's session is stopped the call fails with code
  `not_running`: `not running: project <p>'s candi session <s> is stopped
  (start it with session_create or jonggrang up)`. A queued prompt needs
  no running session. `agent_interrupt` answers with the `session` and the
  pane (qualified when it is not the own session).
- **Session tools follow `project` / `session` too.** `workspace_list`,
  `workspace_focus`, `workspace_close`, every `tab_*` tool, `layout_get`,
  `notify`, `notifications`, `mark_seen` and `candi_call` take `session`,
  or `project` (the session that runs it), like the pane tools; `mark_seen`
  also takes a qualified `pane` and answers with qualified ids outside the
  own session. `workspace_list` names the session it listed.
- **A stopped connection session.** The connection's own session is the
  default only while it runs. When it is stopped, a call that names no
  session (no `session`, `project` or qualified id; `events_wait` and
  `events/subscribe` without a filter included) goes to the one running
  session that runs a project in scope, so a long-lived connection keeps
  working with a single running team. With several running it fails with
  `not running: this operator's candi session <s> is stopped; pass project
  or session (running in scope: <a>, <b>)`; with none, `not running: this
  operator's candi session <s> is stopped and no project in scope runs in
  another (start it with session_create or jonggrang up)`. A named session
  that is stopped: `not running: candi session <s> is stopped (…)`. All of
  them have code `not_running`. `events_wait` does not merge events across
  sessions: pass `session` or `project` to pick one.

## Connect an MCP client

Any MCP client that can start a stdio server works: the command is
`jonggrang` with the arguments `mcp --operator …`. Over SSH the command is
`ssh` and the operator runs on the other machine, next to its candi and
its teams. Use key auth with no prompt (`BatchMode=yes`): the client
cannot type a password. Plain `ssh` does not read your login shell's
`PATH` changes, so give the full path to `jonggrang` on the host when it
is not in `/usr/local/bin` or `/usr/bin` (for example
`~/.local/bin/jonggrang`).

Give the client a tool-call timeout longer than the confirm timeout
(`operator.confirm_timeout`, default 120 s) and longer than a long
`events_wait` (at most 60 s), and long enough for `project_open` to start
a team (about 90 s per agent at worst). 300 s covers the usual team.
Otherwise the client gives up while you are still reading the prompt, or
while the team is still starting.

### Hermes Agent

[Hermes Agent](https://hermesagent.com/docs/user-guide/features/mcp)
(Nous Research) reads MCP servers from `mcp_servers` in
`~/.hermes/config.yaml`. Its default tool-call `timeout` is 300 s, which
is long enough.

<!-- Format from the Hermes Agent docs:
     https://hermesagent.com/docs/user-guide/features/mcp
     https://hermesagent.com/docs/reference/mcp-config-reference
     (hermes-agent.nousresearch.com/docs/… redirects there). -->

```yaml
mcp_servers:
  # this machine, read-only, two projects
  jonggrang:
    command: "jonggrang"
    args: ["mcp", "--operator", "--mode", "read-only",
           "--project", "/home/me/code/app", "--project", "/home/me/code/api"]
    timeout: 300

  # the teams on another machine, control mode
  jonggrang-server:
    command: "ssh"
    args: ["-o", "BatchMode=yes", "server", "jonggrang", "mcp", "--operator", "--mode", "control"]
    timeout: 300
    connect_timeout: 60
```

Or from the command line (`--args` comes last):

```bash
hermes mcp add jonggrang --command jonggrang --args mcp --operator --mode read-only
```

Run `/reload mcp` in a running session, or start a new one. Hermes shows
the tools with a prefix, such as `mcp_jonggrang_projects_list`. To give the
agent only some tools, list them in `tools: include: [...]`. That narrows
what it sees. The `--mode` flag stays the real limit.

### OpenClaw

[OpenClaw](https://docs.openclaw.ai/tools/mcp) keeps MCP servers under
`mcp.servers` in its gateway config. Add one with `openclaw mcp add`.
`--arg` takes one argument and repeats. `--timeout` is the per-request
time in seconds. OpenClaw's default is 60 s, which is less than the
confirm timeout, so raise it.

<!-- Format from the OpenClaw docs:
     https://docs.openclaw.ai/tools/mcp
     https://docs.openclaw.ai/cli/mcp/registry
     https://docs.openclaw.ai/cli/mcp/transports
     https://docs.openclaw.ai/gateway/config-extensions -->

```bash
# this machine, read-only, one project
openclaw mcp add jonggrang \
  --command jonggrang \
  --arg mcp --arg --operator --arg --mode --arg read-only \
  --arg --project --arg /home/me/code/app \
  --timeout 300
openclaw mcp doctor jonggrang --probe     # connects and lists the tools

# the teams on another machine, control mode
openclaw mcp add jonggrang-server \
  --command ssh \
  --arg -o --arg BatchMode=yes --arg server \
  --arg jonggrang --arg mcp --arg --operator --arg --mode --arg control \
  --timeout 300
```

The same entries in the config (`mcp.servers`, JSON5):

```json5
mcp: {
  servers: {
    jonggrang: {
      command: "jonggrang",
      args: ["mcp", "--operator", "--mode", "read-only", "--project", "/home/me/code/app"],
      requestTimeoutMs: 300000,
    },
    "jonggrang-server": {
      command: "ssh",
      args: ["-o", "BatchMode=yes", "server", "jonggrang", "mcp", "--operator", "--mode", "control"],
      requestTimeoutMs: 300000,
    },
  },
}
```

### Which session the prompt shows in

Control mode asks in the candi session in scope: `--session`, else
`operator.session`, else `$CANDI_SESSION`, else `default`. An MCP client
started outside candi has no `$CANDI_SESSION`, so it asks in `default`.
When your teams run in a named session, pass `--session <name>`.

## Over the tunnel (another server)

`jonggrang tunnel connect B --operator` runs on machine A (a server or a
laptop) and connects stdin and stdout to the operator server of jonggrang
on machine B, over the [tunnel](tunnel.md) (iroh: QUIC between two public
keys). B needs no sshd and no open port. A needs no SSH key on B. Whatever
speaks MCP over stdio on A can then drive B's teams with this page's
tools: you by hand, an MCP client, or a jonggrang agent on A.

![One-way control over the tunnel. On machine A (the device, which ran tunnel join), you, an MCP client or a jonggrang agent run jonggrang tunnel connect B --operator. The call goes over iroh (QUIC between two keys; the relay sees only ciphertext) to B's tunnel daemon, which checks A's key and mode in devices.json and starts one jonggrang mcp --operator in the mode B gave A, inside B's scope; that server drives B's teams. The way back is blocked: B cannot call A over this pairing.](img/operator-tunnel.svg)

*A drives B; B cannot drive A over the same pairing. The mode is the one B
chose when it paired A, not one A picks.*

On B, the tunnel daemon starts one `jonggrang mcp --operator` for each
operator stream it accepts. That server runs:

- **in the mode B gave A's device** when it paired it (`tunnel pair --mode
  read-only|control|full`, later changed with `tunnel mode`), not a mode A
  picks. `--mode`, `--project` and the other flags of `mcp --operator`
  are not on `tunnel connect`;
- **in B's tunnel scope**: `tunnel up --project P` is its project
  allowlist (else `operator.projects` in B's global team file, else every
  project), and `tunnel up --session S` gives it `--allow-session S`
  ([Allowed sessions](#allowed-sessions),
  [Tunnel: Scope](tunnel.md#scope-sessions-and-projects));
- in B's candi session `default`, or the first `--session S` when
  `default` is not shared. Confirm prompts show there
  ([Confirm over the tunnel](#confirm-over-the-tunnel)).

### Pairing is one-way

A pairing lets **A call B, and not the other way round**. B is the host
(`tunnel up`, `tunnel pair`); A is a device of B's (`tunnel join`). B
cannot call A's operator through it, and nothing on B learns about A's
teams. For both directions, pair a second time the other way: see
[Both directions](#both-directions-two-pairings).

### Step by step

On B, the machine whose teams you want to drive:

```bash
jonggrang tunnel up                       # or: tunnel up --service, to keep it running
jonggrang tunnel pair --mode control      # prints a ticket and a one-time code; approve A here (y/n) or in candi
```

On A:

```bash
jonggrang tunnel join <ticket> --code ABCD-EFGH --name B
jonggrang tunnel machines                 # B  a2c4afa2c5c6  control
```

`join` waits until you approve A on B: `Pair device "laptop-a" (c88e52d0133e)
as control? [y/N]`. Pick the narrowest mode that does the job
([Modes](#modes)): `read-only` to watch, `control` to steer with you
answering confirms on B. A team agent may not run `tunnel up`, `down`,
`pair`, `join`, `mode` or `revoke` (`agent … may not run it`): you run them
in your own terminal. Any process on A may run `tunnel connect`, an agent
included.

#### By hand

```bash
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"me","version":"0"}}}' \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"projects_list","arguments":{}}}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"task_list","arguments":{"project":"app"}}}' \
  | jonggrang tunnel connect B --operator
```

The answers come back one JSON-RPC line each: `initialize` names the mode
and scope (`Scope: candi session default and every project … Mode:
control`), then `projects_list` (B's projects, with B's paths) and
`task_list` (B's board for `app`). The stream ends when stdin closes. A
transport failure or a refusal (A not paired, revoked, expired) exits 255
with the reason on stderr.

A control-mode call that needs a confirm and finds nobody attached on B
fails at once, for example
`team_down denied: nobody attached to confirm (no candi client is attached to the operator's session; …)`.
A read-only device lists only the 17 read tools, and a write tool comes
back as `task_add refused: this operator server runs in read-only mode`.

#### In an MCP client

Register it as a stdio server: the command is `jonggrang`, the arguments
`tunnel connect B --operator`. Give it the same long tool-call timeout as
any operator client (300 s, see [Connect an MCP client](#connect-an-mcp-client)).
The mode is set on B, so there is nothing about it in the entry.

Claude Code:

```bash
claude mcp add jonggrang-b -- jonggrang tunnel connect B --operator                  # this project, you only (local scope)
claude mcp add --scope project jonggrang-b -- jonggrang tunnel connect B --operator  # writes the project's .mcp.json
```

The same entry in `.mcp.json`:

```json
{
  "mcpServers": {
    "jonggrang-b": {
      "command": "jonggrang",
      "args": ["tunnel", "connect", "B", "--operator"]
    }
  }
}
```

Hermes Agent (`~/.hermes/config.yaml`):

```yaml
mcp_servers:
  jonggrang-b:
    command: "jonggrang"
    args: ["tunnel", "connect", "B", "--operator"]
    timeout: 300
```

OpenClaw:

```bash
openclaw mcp add jonggrang-b --command jonggrang \
  --arg tunnel --arg connect --arg B --arg --operator --timeout 300
```

`B` is the name you gave `tunnel join --name` (or the host id, a unique
prefix of it, or the ticket). The MCP client runs as you on A, so it reads
A's device key from your tunnel dir.

#### From a jonggrang team on A

A lead or worker on A can watch or steer B's team through the same server:
`team_status`, `task_list` and `events_wait` to watch, and `task_add`,
`agent_prompt`, `review_approve` to steer in control mode. Ways to give an
agent on A the server:

- **Claude Code agents** read the project's `.mcp.json` as well as the
  server list jonggrang passes them (`--mcp-config`, without
  `--strict-mcp-config`). Add the entry above with
  `claude mcp add --scope project …` in A's project, or with
  `claude mcp add --scope user …` for every project. The next agents
  jonggrang starts there list `jonggrang-b`'s tools. The board answers
  Claude's "new MCP server found in .mcp.json" dialog on its own. A
  committed `.mcp.json` reaches everyone who clones the project, so use
  user scope for a machine name that is yours only.
- **Codex and opencode agents**: jonggrang adds its own server on top of
  their config (Codex `-c mcp_servers.…`, opencode
  `OPENCODE_CONFIG_CONTENT`), so a server in their own MCP config
  (`~/.codex/config.toml`, opencode's config) is kept. Add the
  `jonggrang tunnel connect B --operator` command there. This follows
  from how jonggrang launches them. Only the Claude Code path above was
  read in the code, and no harness was run end to end against B.
- **Without an MCP entry**, an agent can pipe JSON-RPC to
  `jonggrang tunnel connect B --operator` in its shell, as in
  [By hand](#by-hand).

An agent on A reaches B with **A's device mode**, whichever agent is
asking. On B every call is logged as A's device, and a confirm prompt says
`tunnel device <A's name>`. B's own agents do not see A's agents: these
are operator calls, not team messages.

### Modes over the tunnel

The device's mode on B picks the tool set, as in [Modes](#modes):

| Device mode on B | Operator tools |
|---|---|
| `read-only` | the read tools only (`projects_list`, `session_list`, `team_status`, `task_list`, `task_get`, `review_list`, `memory_search`, `memory_get`, `team_get`, `report`, `branch` list/show, `workspace_list`, `tab_list`, `layout_get`, `pane_list`, `pane_read`, `events_wait`, `events_history`, `gate_log`, `diff`, `files_read`, `files_list`, `grep`, `git_status`, `git_log`, `git_branches`, `git_diff`); other tools are refused |
| `control` | every tool but `candi_call`; the risky ones wait for a confirm on B |
| `full` | every tool, no confirm (`candi_call` only with `operator.candi_call: true` in B's global team file). Note that `full` also allows a shell and the ssh stream on B, not bound by the scope ([Tunnel: Modes in practice](tunnel.md#modes-in-practice)) |

`jonggrang tunnel mode <device> read-only|control|full` on B changes it.
That closes the device's live streams (`mode changed by the host;
reconnect`), and the next `tunnel connect` runs in the new mode.

### Confirm over the tunnel

In control mode a risky call (see [Modes](#modes)) waits for an answer
**on B**, in every candi client attached to the session the operator
server runs in (`default`, or the first shared `--session`). It is the
same overlay as for a local operator. Its "requested by" line names the
tunnel device, whatever `clientInfo` A sent:

```text
operator: pane_send
requested by me (tunnel device laptop-a (c88e52d013)) (operator
MCP): input to a pane that is not an agent's
pane: w1:p1
text: echo from-a-over-tunnel
denied in 115s unless you answer
↵ allow once   a this kind for this connection   esc deny
```

Nobody sees anything on A: A's client just waits for the answer. With
nobody attached on B, the call is denied at once. Keep someone (you)
attached to B's candi, for example with `jonggrang attach --remote B`
from A ([Tunnel: attach](tunnel.md#attach-over-the-tunnel)), or pair A as
`read-only`. `a` ("this kind") lasts for one operator stream, which is one
run of `tunnel connect`. An MCP client that keeps the server running keeps
it until it restarts.

### Logs on both sides

Everything is recorded on B. A keeps no log of its own (`tunnel log` on A
is about A's own daemon, if it runs one).

```bash
# on B
jonggrang tunnel log
#   … pair       laptop-a (c88e52d0133e) control
#   … connect    laptop-a (c88e52d0133e) operator control
#   … operator   laptop-a (c88e52d0133e) operator control
#   … disconnect laptop-a (c88e52d0133e) operator: closed by peer: done (code 0)
cd ~/code/app && jonggrang events | grep '"operator.call"'
#   {"kind":"operator.call","agent":"operator","data":{"tool":"task_list","device":"laptop-a (c88e52d013)",
#    "client":"me (tunnel device laptop-a (c88e52d013))","mode":"control","outcome":"ok",…}}
```

Calls about no one project (`projects_list`, `session_list`, …) go to
B's `~/.local/state/jonggrang/operator.ndjson`, with the same `device` field
([The log](#the-log)).

### Revoke

On B, `jonggrang tunnel revoke <device>` removes A's device and closes its
live streams at once. A's next `tunnel connect` is refused (`not
paired`, exit 255). `tunnel pair --expires 30d` makes a pairing end by
itself. `tunnel down` stops every stream.

### Both directions: two pairings

To let B drive A too, pair the other way: A runs `tunnel up` and `tunnel
pair`, and B runs `tunnel join`. That gives two separate one-way pairings:

| | A → B | B → A |
|---|---|---|
| host | B (`tunnel up`, `pair --mode …`) | A (`tunnel up`, `pair --mode …`) |
| device | A (`tunnel join … --name B`) | B (`tunnel join … --name A`) |
| call | on A: `tunnel connect B --operator` | on B: `tunnel connect A --operator` |
| mode, scope, revoke | set on B | set on A |

Each side has its own mode, scope, log and revoke for the other. For
example, A can be `control` on B while B is only `read-only` on A. Each
machine then has two keys, its host key and its device key, so on A B
shows up as a device with an id unlike B's host id. Checked: A as
`control` on B and B as `read-only` on A, at the same time, each calling
the other's `projects_list`.

What two pairings do not give you:

- one identity for "the other server": they are two unrelated
  pairings, approved, changed and revoked one at a time;
- agent-to-agent messages across servers: over the tunnel, `link_send`
  reaches only agents on the same machine;
- tasks across servers: A's lead can `task_add` on B's board as an
  operator, but A's `task_wait` cannot wait on it and B's result (commit,
  learnings) does not come back to A's board.

[Peers](peers.md) give you all three: `jonggrang peer` makes one two-way
pairing between two jonggrangs, with a mode per direction, agent messages
to `name@peer`, and delegated tasks (`task_add {board: "@peer"}`) that
`task_wait` can wait on and whose result comes back
([Peers and the tunnel](peers.md#peers-and-the-tunnel)).

### Transports: iroh, LAN, VPN, lite

- **iroh** carries `tunnel connect`. It goes direct when it can (same LAN,
  a VPN, hole punching) and through a relay when it cannot. `tunnel up
  --no-relay` allows direct only. On a LAN, mDNS finds B by its id even
  after its address changes ([Tunnel: mDNS](tunnel.md#finding-the-host-on-the-lan-mdns),
  [Relays](tunnel.md#relays)).
- **LAN or VPN (Tailscale, WireGuard)**: use the tunnel as it is. The
  ticket carries B's LAN and VPN addresses (IPv4 first), and iroh dials
  them directly. With `tunnel up --no-relay` nothing leaves the LAN or
  VPN. mDNS usually does not cross a VPN, so a VPN address that changes
  needs a relay or a new pairing. SSH over the VPN
  (`ssh B jonggrang mcp --operator`, [above](#run-it)) also works when B
  runs sshd.
- **lite** (`tunnel up --lite`) is for embedded and SDK clients
  ([Tunnel: Lite devices](tunnel.md#lite-devices)). It serves the operator
  stream, but `jonggrang tunnel connect` and `tunnel join` do not use it:
  the CLI always dials over iroh, so jonggrang to jonggrang does not run
  over lite today. A program can use the SDKs to open the operator stream
  over lite ([Client protocol](protocol.md#lite-transport-embedded-clients)).

### Limits

- One-way per pairing: see [Both directions](#both-directions-two-pairings).
- The mode and scope are B's, per device and per daemon. There is no
  per-call or per-agent mode on A.
- Confirms need someone attached to B's candi.
- No messages, tasks or memory flow between the two teams on their own:
  A's agent reads and writes B's board through operator tools, and that
  is all.

## Modes

| Mode | Tools listed | Risky actions |
|---|---|---|
| `read-only` | only the read tools: `projects_list`, `session_list`, `team_status`, `task_list`, `task_get`, `review_list`, `memory_search`, `memory_get`, `team_get`, `report`, `branch` (`list` and `show` only), `workspace_list`, `tab_list`, `layout_get`, `pane_list`, `pane_read`, `events_wait`, `events_history`, `gate_log`, `lease_requests`, `diff`, `files_read`, `files_list`, `grep`, `git_status`, `git_log`, `git_branches`, `git_diff` | not listed, and refused if called |
| `control` (default) | all but `candi_call` | need your confirm in candi: `team_down`, `session_move`, `session_kill`, `task_revert` (not with `dry_run`), `team_set`, `branch` `close`, `workspace_close`, `tab_close` of a tab holding a shell pane or the board, `pane_send` / `pane_keys` / `pane_write` to a pane that is not an agent's, `pane_close` of a pane that is not an agent's (none of these on a pane the connection owns: see [Interactive terminal](#interactive-terminal)), `git_commit`, `git_branch_switch`, `lease_release` with `commit: true`. See [Confirm](#confirm) |
| `full` | all (`candi_call` only with `candi_call: true`) | run without a confirm |

The secret guards are on in every mode. The operator never returns env,
tokens, the bot credential store or the local MCP registry
(`local-mcp.toml`). Arguments that name one of them are refused, and every
result passes through the secret redactor.

Which mode to pick:

- **read-only**: monitoring. A status bot, a daily summary, "tell me when
  a task needs my approval" (`events_wait`). The agent cannot change
  anything, so nothing needs your attention. Use it for any agent you
  don't watch closely, and for every agent the first time.
- **control**: an assistant that plans and steers with you. It can add
  and cancel tasks, prompt agents, approve reviews and start teams. Typing
  into your own shells, closing things and stopping teams wait for your
  answer in candi. It needs you attached to candi to get anything risky
  done.
- **full**: unattended automation you trust as much as yourself, such as
  a script on a machine nobody watches. Nothing asks first. Keep it to an
  allowlist (`--project`) and a dedicated session.

## Interactive terminal

A client such as a desktop app can run a real interactive shell through
the operator (control mode and up):

1. `pane_open_shell {project, cwd?, command?, tab?, name?}` opens a plain
   shell pane in the project's workspace: a new `shell` tab, or a split of
   `tab` when given. `cwd` defaults to the project root and must lie inside
   a project in scope (`refused: cwd … is outside the projects in scope`).
   `command` is typed into it with Enter. `name` titles the pane (and
   labels a new tab) so `pane_list` shows it instead of the program running
   in it (see [Pane names](#pane-names)). The result has `pane`,
   `qualified_id` (`<session>/<pane>`), `session`, `tab`, `cwd`, `name`
   (null without one) and `owned: true`. A project whose candi session
   runs without its workspace (its team is down) answers `not running:
   project <p> has no workspace in its candi session <s> …`, code
   `not_running`: bring the team up (`team_up`, `jonggrang up`).
2. `pane/subscribe` streams its output (see [Pane streams](#pane-streams-panesubscribe)).
3. `pane_write {pane, data, encoding}` sends raw bytes to the pty, exactly
   as given: `encoding` is `base64` (default) or `utf8`, at most 64 KiB
   (decoded) per call. `\r` is Enter, `\u0003` is ctrl+c, escape
   sequences pass as is. `data` is passed byte-exact, never trimmed: a
   lone `"\r"`, `" "`, `"\t"` or `"\u001b"` (utf8) or `"DQ=="` (base64)
   is sent as is; only a missing or empty `data` is refused.
4. `pane_resize {pane, cols, rows}` sizes the pane's pty. Candi stops
   sizing that pane from its own layout until the pane closes.
5. `pane_close {pane}` closes it.

**Splitting.** `pane_split` puts the new pane in the split pane's own
tab, whichever tab is focused, and leaves focus where it was. Through
`candi_call` (or candi's socket), `pane.split` takes the pane to split as
`target_pane_id`, or as `pane_id` like every other pane method; with
neither, it splits the focused pane of `workspace_id` (else of the active
workspace). Candi before jonggrang 0.53.2 ignored `pane_id` there, so
such a split landed beside the focused pane, in the focused tab.

**Pane names.** `tab_create`, `pane_split` and `pane_open_shell` take an
optional `name` (at most 64 characters, no control characters): the
operator sets it as the new pane's candi label with candi's `pane.rename`
right after creating the pane. `pane_list` shows it as `name` (null
without one) and as `title` (the name, else the program's terminal
title); the user can still rename the pane in candi. `tab_create` labels
the tab with `name` too unless `label` is given. Every candi jonggrang
ships has `pane.rename`; a host candi without it answers `unsupported:
this host's candi (<version>) lacks pane.rename …` after the pane was
opened (the pane stays, untitled).

**Ownership.** The pane `pane_open_shell` opens is owned by the
connection that opened it: by the paired device over the tunnel (a
reconnect of the same device keeps it), else by that one operator
process. Ownership is kept next to the session's confirms
(`operator-confirm/owned-panes.json` in the candi session dir) and tied to
the pane's terminal, so a reused pane id is not owned.

| Pane | `pane_write` / `pane_send` / `pane_keys` / `pane_close` | `pane_resize` |
|---|---|---|
| owned by this connection | no confirm | yes |
| an agent's pane | no confirm (agent panes follow `allow_agent`) | `refused: pane shared with the local UI` |
| any other shell (yours) | your confirm in candi (control mode); `confirm_nobody` when nobody is attached | `refused: pane shared with the local UI` |

A host whose candi is older than these calls answers `pane_write` and
`pane_resize` with an `unsupported:` error.

## Security

- **Control and full hand an outside agent real control of your
  terminals.** `pane_send` and `pane_keys` type into shells that run as
  you, with your files, keys and logins. Control mode asks you first. Full
  mode does not. Whoever can steer the outside agent (its prompt, the web
  pages and messages it reads) can then steer your machine. Read the
  confirm prompt's arguments before you press `Enter`.
- **Read-only is for monitoring.** It still shows pane output, diffs and
  project files to the outside agent and to whatever model provider that
  agent uses. Keep secrets out of panes and files in scope. The redactor
  catches known token shapes, not everything.
- **Scope it.** `--project` hides every other project, workspace and pane,
  `--session` keeps the agent's candi tools inside one candi session, and
  `--allow-session` hides teams that live in other sessions.
- **Over SSH** the operator has the host user's rights there. Use a key
  that only this client holds, and remove it when you stop using the agent.
- **The guards hold in every mode.** Env files, credentials, the bot store
  and `local-mcp.toml` are never read, and `candi_call` refuses server stop,
  session delete, `jonggrang.exec` and harness reports.
- **Check the log.** Every call is recorded (see [The log](#the-log)),
  refusals included.

## Tools

The full reference, one section per tool with parameters, result
examples, modes and confirm rules, is the [API reference](api.md),
generated from the server ([docs/api/jonggrang-api.json](api/jonggrang-api.json)
for code generators). This section is the overview.

Team tools take `project`, a name as `projects_list` shows it or a root
path. You can leave it out when only one project is in scope: the only
allowlisted project, else the only one running in the operator's session.

`project_open` and `team_up` return once every agent of the new team is
ready: `up` answers each agent's startup dialogs (trust, permissions) and
waits for it to go idle, up to about 90 s per agent. Give the client a
tool-call timeout to match (see [Connect an MCP client](#connect-an-mcp-client)),
then watch the team with `team_status` and `events_wait`.

| Group | Tool | What |
|---|---|---|
| projects | `projects_list` | projects in scope, newest first: path, running/stopped, session, workspace (like `jonggrang projects --json`) |
| | `project_open` | start the project's team in the operator's session, or focus its workspace when it already runs (as the candi picker does) |
| | `project_clone` | `url`: clone into the projects folder (like `jonggrang projects clone`) |
| | `project_new` | `name`: a new folder with `git init` in the projects folder |
| | `team_up` | start a project's team (`jonggrang up --session <scope>`) |
| | `team_down` | stop a project's team; **confirm** in control mode |
| sessions | `session_list` | candi sessions on this machine and the one in scope |
| | `session_move` | `target`: move a team to another session; **confirm** in control mode |
| | `session_create` | `name`: create a named session (stopped) |
| | `session_rename` | `session`, `name`: rename a stopped named session (never `default` or the operator's own) |
| | `session_kill` | `session`, `delete`: stop a session and every pane in it (`delete`: also remove a named one); **confirm** in control mode; for `default` and the operator's own session **confirm every time**, also in full mode and after "this kind" |
| board | `team_status` | tasks (each with `claimed_at`, `commit` and `files`), agents (each with its current task, harness, live `model` and `launch_model`, `permission_mode`, effort, context use, token/cost `usage`, state and `last_tool`: its latest tool call with lines added/removed, see [Activity line](agents.md#activity-line-last_tool)), leases and tasks awaiting approval with their lanes, as JSON |
| | `task_list`, `task_get` | the board's tasks (`[]` when there are none), one task in full with its `commit` and last `gate` run |
| | `task_add`, `task_cancel` | add a task, drop one (its agent is told) |
| | `lease_requests` | the open lease requests (an agent asked the task leasing a file to release it) |
| | `lease_release`, `lease_keep` | answer a request for the holder: release its lease glob (`task`, `glob`, `commit`) or keep it (`request_id`, `reason`). See [Lease requests and task detail](#lease-requests-and-task-detail) |
| agents | `agent_add`, `agent_stop`, `agent_restart` | size the team, as the lead does |
| | `agent_prompt` | `agent`, `text`: send an agent a prompt |
| reviews | `review_list` | the approval queue (oldest first): each task's review lanes with the reviewer that claimed or approved each, and the team's reviewers with the lane each works |
| | `review_approve` | a task in `approval` becomes done, with your authority (every lane counts as approved) |
| | `review_reject` | `reason`: back to its assignee, who is told |
| planning | `task_retry` | `task`: a task in review or blocked back in the queue (`task retry`) |
| | `task_revert` | `task`: revert a done task's commit (`task revert --yes`); `dry_run` only shows it. **confirm** in control mode, unless `dry_run` |
| | `task_import` | `plan`: import a plan YAML file inside the project (`task import`); `dry_run`. A file outside the project is refused |
| | `memory_search`, `memory_get` | `query` and/or `path` (`limit`); `id`: one node (`memory search`, `memory show`) |
| | `team_get` | the team config (`team show`); `global` for the global file; `team.ask.allow_jonggrang_tools` is always present (default `true`), and read-only here: change it in jonggrang.yaml locally ([Config](config.md#ask-mode)) |
| | `team_set` | `lead`, `worker` (list), `workers`, `reviewer`, `profile` (list), `max_agents`, `layout`, `global` (`team set`); **confirm** in control mode |
| | `layout` | `tab`, `preset`: apply a named layout to a team tab; `board`, `save` (writes jonggrang.yaml) (`layout <tab> <preset>`) |
| | `board_hide`, `board_show` | take the board pane out of the layout and put it back (`board hide` / `show`) |
| | `compact` | `action`: `on`, `off` or `status` (default) (`compact`) |
| | `branch` | `action`: `list` (default), `show` (`name`: one row of `branch list`), `create` (`name`: a branch team in the operator's session), `close` (`name`, `push` true/false; **confirm** in control mode) |
| | `report` | the session report since the last `up` (`report`); `since`, `all` |
| | `gate_log` | `task`, `max_bytes` (default 64 KiB, at most 512 KiB): the end of the task's newest gate log (`{task, path, bytes, truncated, text}`, cut at a line start, secrets redacted), e.g. why a task failed its gate |
| candi | `workspace_list`, `workspace_focus` | workspaces in scope (id, label, counts, project); focus one |
| | `workspace_close` | close a workspace and its panes; **confirm** in control mode |
| | `tab_list`, `tab_create`, `tab_focus` | tabs in scope; a new tab with a shell (`name` titles its pane, see [Pane names](#pane-names)); focus one |
| | `tab_close` | **confirm** when it holds a shell pane or the board |
| | `tab_rename`, `tab_move` | `label`: a new label; `position`: the tab's new place among its workspace's tabs (1 = first). No confirm |
| | `layout_get` | `tab`: its split tree (`{type: split, direction, ratio, children}` down to `{type: pane, pane}`; `ratio` is the first child's share), the pane ids in order, `focused_pane`, `zoomed` (the zoomed pane or null) and, for a team's agents tab, its `preset` (`{layout, board}`) |
| | `split_resize` | `pane` and `ratio` (its share of the split that holds it, 0.1 to 0.9) or `delta` (grow, or shrink when negative): returns the new layout. No confirm |
| | `pane_list` | panes of the own session, or of `session` / `project`, or `all_sessions: true` ([Panes in other sessions](#panes-in-other-sessions)): id, `session`, `qualified_id`, workspace, tab, title, `name` (the pane's own title, null without one), cwd, kind (`agent`, `board`, `shell`), and `agent`: a team agent's id, name, role, harness, status and project (an agent candi detected outside a team: name, harness, status). `team_status` names each agent's `pane` the other way round |
| | `pane_read` | `pane`: recent output with scrollback (`lines`, default 200), or `screen: true`. `offset` skips the newest lines to page back (`offset` 0 `lines` 200, then `offset` 200 …; `offset` + `lines` at most 2000; a short page is the top of the history). `ansi: true` keeps colours and attributes as ANSI escapes |
| | `pane_send`, `pane_keys` | text (Enter unless `enter: false`) or key names; an agent's pane takes them, a shell pane needs a **confirm**. Key names: `enter`, `esc`, `tab`, `backspace`, `space`, arrows `up`/`down`/`left`/`right`, `f1`…`f12`, any single character, and punctuation names (`plus`, `minus`, `slash`, …), after modifiers `ctrl`, `shift`, `alt`, `cmd`, `hyper` joined with `+` (`ctrl+c`, `shift+tab`). The full list with aliases is `key_names` on `pane_keys` in [the API reference](api.md#pane_keys) |
| | `pane_split`, `pane_focus`, `pane_zoom` | a new shell beside a pane (`name` titles it); focus; zoom `toggle`/`on`/`off` |
| | `pane_close` | an agent's pane closes; any other pane needs a **confirm** |
| | `layout_apply` | `tab` and `preset` (like `jonggrang layout`), or tab `apply` / `reset` |
| | `notify` | `title`, `body`: a candi toast |
| | `notifications` | unseen panes (`agent_status` done, or an unseen OSC 7501 done/error record) and the last `n` toasts (host.notify, notify.*) with `seen`; `unseen_only` |
| | `mark_seen` | `pane`, `workspace`, `notifications`, `all`: mark them seen (candi `pane.mark_seen`; toasts through a `host.seen` event) |
| watching | `events_wait` | see [Watching](#watching) |
| | `events_history` | `n` (default 50, at most 500), `project` / `projects`, `kinds`: the last ledger and host events in scope, oldest first; see [History](#history) |
| files | `diff` | the working-tree diff against HEAD, or `task`: that task's changeset; `max_bytes` (default 64 KiB, at most 512 KiB) |
| | `files_read` | `path` inside the project; `max_bytes` as above. Env files, credentials, the bot store and `local-mcp.toml` are refused, also through a symlink |
| | `files_list` | `path` (a folder, default the root), `depth` (default 1, at most 8), `include_hidden`, `offset`/`limit` (default 500, at most 2000): entries, folders first, with `type`, `size`, `mtime` (Unix seconds), `git` (git's two-letter status, `??` untracked) and `git_changed` on a folder holding a change. `.git` and secret files are left out; the walk stops at 20000 entries (`capped`) |
| | `grep` | `pattern` (extended regex; `fixed` for a literal), `path`, `ignore_case`, `max` (default 100, at most 1000): `{path, line, text}` matches over tracked and untracked, not ignored, text files (git grep; `--no-index` outside git); `truncated` when there were more. Secret files are skipped |
| git | `git_status` | branch, upstream, ahead/behind, `staged` / `unstaged` (`{path, status, from?}`), `untracked`, `conflicted`. Secret files are left out |
| | `git_log` | `n` (default 30, at most 500), `offset`, `path`: commits newest first (`commit`, `short`, `author`, `date`, `parents`, `subject`); `next_offset` while there may be more |
| | `git_branches` | local branches (`remotes: true` adds remote-tracking ones): current, upstream, ahead/behind, last commit |
| | `git_diff` | the diff as JSON: files (`path`, `from`, `status`, `binary`, `additions`, `deletions`, `hunks` with `lines`). `against`: `head` (default, working tree vs HEAD), `staged`, `unstaged`; `path`; pages by `offset` (files), `max_files` (default 100) and `max_bytes` (default 64 KiB, at most 1 MiB; a file too big alone is cut, `truncated`); `next_offset` for the next page. Untracked files are in `git_status`, not here |
| | `git_stage`, `git_unstage` | `paths`: stage (git add, deletions too) or unstage (the working tree is kept); returns `git_status`. Secret files and paths outside the project are refused |
| | `git_commit` | `message`: commit what is staged, as your git identity; refused with nothing staged. **confirm** in control mode |
| | `git_branch_switch` | `branch`, `create`: switch (or create from HEAD); refused while the working tree has uncommitted changes (untracked files aside). **confirm** in control mode |
| raw | `candi_call` | `method`, `params`: any candi API method without a tool of its own; see [candi_call](#candi_call) |

The candi tools see only the operator's session, and in it only the
workspaces of the projects in scope (from each project's
`.jonggrang/runtime.json`). With an empty allowlist they see every
workspace of the session, plain shell workspaces included.

Each planning tool runs the matching `jonggrang` command with `--json` as
you, at the project's root, and returns its JSON document unchanged: the
tool and the command are one contract (`jonggrang <command> --help`).

### Agents: transcript, state, prompt queue, harnesses

For a client that shows agents live (the desktop app):

- `agent_transcript {agent, project?, after?, limit?}` (read-only) pages an
  agent's harness log (claude, codex, pi) as events: user, assistant, tool_use,
  tool_result, permission_request, system. Pass the returned `cursor` back as
  `after`. A harness without a readable log (opencode, …) returns
  `supported: false`, not an error. Instead of polling, watch for
  `agent.transcript` events (events_wait, `events/subscribe`, the LITE/iroh
  operator stream): they carry the agent and the new cursor, never the text.
- `team_status` agents carry `state` (working, needs_input, idle, blocked,
  failed), `state_since` and, while waiting on a question, `needs_input:
  {kind, text, tool, target, options, options_source, dialog, answer_keys,
  pending}`:
  `kind` permission, question or trust_folder (Claude Code's startup
  trust dialog, found on the pane); `tool`/`target` the tool call a
  permission prompt is about (`Bash` and the command's first line, `Edit`
  and the path); `options` `[{key, label}]` as the prompt's rows show them
  (Claude Code's Bash prompt has four), with `options_source` `pane`, or
  `fallback` until the board has read the pane; `pending` how many tool
  calls wait on a permission answer (parallel tool calls stack their
  prompts, shown one at a time; `null` when the hooks name no tool call
  ids); `answer_keys` is deprecated (the keys of `options`). Each change is an `agent.state`
  event. Details: [Agents](agents.md#what-an-agent-waits-on-needs_input).
- `team_status` agents also carry `last_tool {name, input_summary, at,
  added, removed}`: the agent's latest tool call from its hooks (PreToolUse
  and PostToolUse), with the lines an edit-like tool adds and removes
  (`null` for other tools), for an activity line without reading the
  transcript. Every `agent.state` event carries it; a tool call alone emits
  one (`from` equal to `state`) at most once per agent per second.
  Details: [Agents](agents.md#activity-line-last_tool).
- `team_status` agents carry `model` (the model the agent runs now: for
  Claude Code the newest assistant turn's model id in its transcript, so
  it follows `/model`; else the launch model), `launch_model` (what it was
  started with) and `permission_mode` (Claude Code: `default`,
  `acceptEdits`, `plan`, `bypassPermissions` …; `null` when the harness
  reports none). `context_budget` follows the live model's window. Every
  `agent.state` event carries the three; a change pushes one (`from`
  equal to `state`). Details:
  [Agents](agents.md#live-model-and-permission-mode).
- `agent_prompt` takes `queue` (default: true while the agent is working or
  needs input) and `answer`; a queued prompt returns `{queued_id, position}`
  and the board types it once the agent is idle. `agent_prompt_list`,
  `agent_prompt_cancel {id}` and `agent_prompt_send_now {id, interrupt?}`
  manage the queue (`agent.prompt` events follow each prompt);
  `agent_interrupt {agent}` presses esc in the agent's pane (no confirm),
  in the candi session its project runs in
  ([Panes in other sessions](#panes-in-other-sessions)).
- `harness_status` (read-only; summarised in `host_info.harnesses`): per
  harness installed, path, version (`--version`, 5 s timeout, cached 10
  minutes), `logged_in` (true, false or "unknown") and `logged_in_source`
  (`credential_file`, `env`, `none` or `unknown`). This is a local guess,
  made without a network call, from the harness's credential file (or
  keychain entry) and the provider API-key variables it reads. Only
  presence is checked: secret values are never returned or logged. Details
  per harness: [Login status](teams.md#login-status).

### Lease requests and task detail

An agent whose edit is blocked by another task's lease asks its holder to
release the file (`lease_request`, [Teams](teams.md)). The operator can
see and answer those requests for the holder, as you:

- `lease_requests {project?}` (read-only): the open requests, oldest first,
  `{id, path, reason, from_task, from_agent, to_task, to_agent, glob, at}`.
- `lease_release {task, glob, commit?}`: releases every lease glob of the
  running (claimed, running or waiting) `task` that `glob` covers, with the
  agent tool's rules: a glob covering files the task already touched is
  refused and nothing is released, unless `commit: true`, which commits the
  task's change to those files first as a partial commit (that needs your
  confirm in control mode). Answered requests' requesters and the holder
  are told over the link bus.
- `lease_keep {request_id, reason}`: declines a request; the holder keeps
  the lease, the requester is told the reason and the holder that it need
  not answer.

Each step is an event: `lease.requested`, `lease.released`, `lease.kept`
(events_wait, `events/subscribe`).

Task detail: `team_status` tasks carry `claimed_at` (unix seconds of the
newest claim, or null), `commit` (the task commit its last passed gate
made, or null) and `files` (how many files it touched). `task_get` adds
`commit` and `gate: {passed, at, summary}`, the last gate run (null when
task_done never ran it); `summary` holds a failed gate's first failing
lines, redacted and capped (the whole log: `gate_log`). `task_list`
answers `[]` when there are no tasks.

### Which tools need `project`

Every project-scoped tool (the board, agents, reviews, planning, files, git,
and the agent tools above) takes `project`: a name as `projects_list` shows
it or a root path. It may be left out only when the default is
unambiguous: the operator's allowlist names exactly one project (that one),
or else exactly one in-scope project is running in the operator's candi
session. Otherwise the call fails with `pass project: more than one project
(or none) is in scope`. Host- and session-wide tools (`projects_list`,
`session_*`, `host_info`, `harness_status`, `workspace_list`, `events_wait`
without a filter, …) take no project.

## Watching

`events_wait` is a long-poll. It returns `{cursor, events}`; pass the
cursor to the next call to get what changed since. Without a cursor it
starts now.

- `timeout`: seconds to wait for an event (default 30, at most 60; 0
  answers at once).
- candi events: `workspace.created` / `closed` / `focused` / `renamed`,
  `tab.created` / `closed` / `focused` / `renamed` / `moved` (`position`,
  1 = first; a tab opening or closing moves nobody), `layout.changed` (a
  tab's split tree changed: a split, a close, a resize or a zoom; read it
  with `layout_get`), `pane.created` /
  `closed` / `focused`, `pane.agent_status_changed`,
  `pane.program_status_changed` (pane_list's `program_status`: the OSC 7501
  record, the agent's status, or busy/idle from the foreground process),
  `pane.title`, `pane.cwd`, `pane.process` (a foreground program other than
  the shell `started` or `exited`; an `exited` carries no exit code: the
  program is the shell's child, the shell reaps it, and candi never sees
  its exit status) and `pane.output` (new output, no content, at most 4 per
  second per pane; screens are read only when `kinds` lets it through).
- Host events of the session: `host.notify` (a toast; `source` says
  whose: `notify` for a `notify` call, with the calling `client`, and
  `candi` for a toast candi itself showed, with `client: "candi"`),
  `host.confirm_pending` (with an `id`: an action waits for the user's
  confirm in candi; `tool`, `why`, `client`, `secs` and the target `pane`
  id, never the call's arguments) and `host.confirm_resolved` (same `id`,
  with the `outcome`). They come from a log next to the confirm brokers
  (`<session data dir>/operator-confirm/events.jsonl`, 0600, rotated at
  1 MiB) that every operator connection of the session writes to. Each
  line records its scope: a confirm's target project, else the writing
  operator's `--project` allowlist. An operator with an allowlist sees
  only the lines whose scope overlaps it (so two tunnel devices scoped to
  different projects never see each other's notifies or confirms); a
  whole-session operator sees them all.
- candi's own toasts: every toast the candi server shows, its in-UI toast
  (`[ui.toast] delivery = "candi"`) or one it hands the attached client
  to show (`terminal` or `system`), such as an agent that finished or
  needs attention, a config reload or an agent detection update, is
  written to the same log as `host.notify` with `source: "candi"`,
  `title`, `body` (the toast's context line), `toast` (`needs_attention`,
  `finished` or `info`; absent for a toast handed to the client) and,
  when it is about a pane, `workspace` and `pane`. Its scope is that
  workspace's root directory, so an operator limited to the project
  rooted there sees it; a toast about no workspace is for whole-session
  operators only. Each toast is one line: an in-UI toast that is also
  handed to the client (`terminal` or `system`) is not written twice, and
  the `notify` tool's own toast is not written again by
  candi (candi hands it to the client as a custom notification, which is
  not logged), and the semantic agent notifications candi sends the
  client for its own notification policy are not logged either (the
  toast it shows is). Only the operator's own session's log is read, also
  when `session` watches another one. These toasts also show in
  `notifications` and `events_history`.
- Project events: `project.opened` and `project.closed`
  (`{project, session, workspace}`): a project in scope whose team came
  up (its board's workspace now runs in candi session `session`, as
  `projects_list` shows it running) or went down (`jonggrang down`, its
  workspace closed, or its session stopped). A move to another session is
  a `project.closed` then a `project.opened`. The server looks at the
  running projects at most every 2 seconds (`PROJECTS_EVERY`), so a team
  that goes down and comes back up between two looks says nothing. They
  are not in `events_history` (they are not logged).
- Board events of the projects in scope, behind the same cursor: the
  ledger's `task.*`, `review.*`, `agent.*`, `lease.*`, `operator.*`,
  `ci.*` and `notify.*` events (state changes, approvals, agents joining
  and leaving, leases taken and released, operator actions, the CI watch,
  `notify.sent`: a toast the board sent the user). `events_wait`'s and
  `events_history`'s own `operator.call` entries are left out, so a wait
  never wakes the next. `task.*`, `review.*`, `agent.*` and `lease.*`
  events carry `data.delta`: the task row, its leases and the agent row
  as the event's write left them, so a client can update its board
  without calling `team_status` again.
- Filters: `project` and/or `projects` (a list: events of any of them),
  `kinds` (kinds or prefixes, e.g. `["task",
  "pane.agent_status_changed"]`), `pane` (bare or `<session>/<pane>`),
  `session` (watch that candi session's events instead of the own one's;
  see [Panes in other sessions](#panes-in-other-sessions)), and `output` (a regular
  expression; needs `pane`): waits until that pane's output matches
  (`pane.output_matched`, through candi's `pane.wait_for_output`).

The server compares snapshots of the session and the ledgers. Cursor
retention:

- Each `events_wait` answer and each push notification makes a cursor
  (a snapshot). One operator server process keeps the last 32 of them in
  memory (`CURSOR_KEEP` in `crates/jg-mcp/src/operator_events.rs`), with no
  time limit: an idle connection's cursor stays good while fewer than 32
  newer ones were made by that process (all its connections' waits and
  subscriptions count).
- A cursor it does not know starts over from now, and the answer (or the
  `events/subscribe` reply) carries `reset: true`: a cursor older than the
  last 32, one from another server process (a restart, another tunnel
  stream) and one from a wait on another candi session. Nothing between
  the old cursor and now is replayed; call `events_history` for the
  recent ledger and host events.
- Behind a known cursor ledger events are never lost (they are read on
  from the cursor's ledger seq). Host events are lost only when the
  session's host log was rotated twice (1 MiB each) since the cursor.
- An `events/subscribe` subscription keeps its own snapshot, so it never
  resets while it lives.

A pane that appears and disappears between two looks (every half second)
is not reported.

Every event kind and its fields are listed in the
[API reference](api.md#events).

### Push (events/subscribe)

A client can have the same events pushed instead of long-polling. It
opts in at `initialize` with
`capabilities.experimental["jonggrang/events"] = {}`; the reply then
carries `capabilities.experimental["jonggrang/events"] = {"push": true}`
and two more JSON-RPC methods work:

- `events/subscribe` `{subscription?, cursor?, project?, projects?,
  kinds?, pane?, session?}` → `{subscription, cursor, reset?}`. `subscription` is
  the client's id for it (the server assigns `s1`, `s2`, … when absent).
  With a cursor the events since it come first; an unknown cursor starts
  now with `reset: true`. At most 8 subscriptions per connection.
- `events/unsubscribe` `{subscription}` → `{}`.

While subscriptions exist the server looks every half second (tool
calls run beside it, see [Concurrent calls](#concurrent-calls-and-cancel))
and sends one notification per subscription with events:

```json
{"jsonrpc": "2.0", "method": "notifications/jonggrang/events",
 "params": {"subscription": "s1", "cursor": "c7", "events": [{"kind": "task.done", "project": "/home/me/code/app", "seq": 412, "at": 1798786100, "task": "login-form"}]}}
```

The events and cursors are `events_wait`'s: a notification's cursor works
for `events_wait` too. Without the opt-in `events/subscribe` is a JSON-RPC
error (-32601); a bad filter, a duplicate id, a ninth subscription or an
unknown id to unsubscribe is -32602. `events_wait` keeps working either
way.

### Concurrent calls and cancel

`jonggrang mcp --operator` on stdio (and so every tunnel operator stream,
which runs it) answers requests concurrently: up to 8 `tools/call` run at
once, each on its own worker, and replies come back in the order calls
finish, matched by their JSON-RPC `id`. A long `events_wait`, a pending
confirm or a slow CLI call never holds up `team_status` and the like.
Write tools (the ones read-only mode does not list) of one project still
run one at a time, in arrival order; reads are never serialized.
`initialize`, `ping`, `tools/list`, `events/*` and `pane/*` are answered
by the connection's dispatcher at once.

To stop a call, send the MCP notification `notifications/cancelled`
`{"requestId": <id>, "reason"?: …}`: a pending `events_wait` ends within
half a second and the call gets no reply (as MCP specifies). Other calls
run to the end, but their reply is dropped too. When the client closes
stdin, pending waits give up and the server exits.

### Pane streams (pane/subscribe)

A client on stdio, which has no separate pane stream connection (the
tunnel's `jonggrang/pane/1`, [protocol](protocol.md#pane-stream)), can
watch a pane through the operator connection itself. The `initialize`
reply advertises it as `capabilities.experimental["jonggrang/pane"] =
{"stream": true}`; no opt-in is needed.

- `pane/subscribe` `{pane, scrollback_lines?}` → `{stream, pane}`. `pane`
  is a `pane_list` id, bare or `<session>/<pane>`, checked against the
  scope like `pane_read`; `scrollback_lines` is the history in the
  snapshot (default 1000, at most 10000). A refused pane, a pane outside
  the scope, candi not running or a ninth stream on the connection is a
  JSON-RPC error (-32602) and no stream starts.
- `pane/unsubscribe` `{stream}` → `{}`: no notification follows. An
  unknown or ended stream is -32602.

After the reply the stream arrives as `pane/output` notifications, the
same frames as the tunnel's pane stream:

```json
{"jsonrpc": "2.0", "method": "pane/output", "params": {"stream": "p1", "pane": "w1:p2", "kind": "snapshot", "snapshot": {"cols": 120, "rows": 40, "alternate_screen": false, "scrollback": "…", "screen": "…"}}}
{"jsonrpc": "2.0", "method": "pane/output", "params": {"stream": "p1", "pane": "w1:p2", "kind": "data", "b64": "G1sxbWhpG1swbQ0K"}}
```

| `kind` | Fields | Meaning |
|---|---|---|
| `snapshot` | `snapshot`: `cols`, `rows`, `alternate_screen`, `cursor`?, `scrollback`, `screen`, `title`? | first; the screen as ANSI rows |
| `data` | `b64`: base64 bytes | the pane's raw output (VT sequences), from where the snapshot ends |
| `resize` | `cols`, `rows` | the pane's new size |
| `exit` | `code`: 0 | the pane is gone; last |
| `lagged` | | this viewer fell behind and was cut off; subscribe again; last |
| `error` | `message` | candi failed mid-stream; last |

Watching is view-only in every mode, like the tunnel's pane stream: it
never resizes the pane; type with `pane_send` / `pane_keys`.

### History

`events_history` returns the last `n` events (default 50, at most 500)
of the projects in scope, oldest first: the ledger's board events as
above and the host events this operator may see, in the same shapes. It
has no cursor; start `events_wait` or `events/subscribe` without one to
go on from now. Filters: `project`, `projects`, `kinds`. It reads only
ledgers, so it works while the operator's own candi session is stopped.

## candi_call

`candi_call` is the escape hatch for candi API methods without a tool of
their own. It is listed and callable only when the config sets
`candi_call: true` and the server runs in full mode. It still refuses the
methods [agent control](agent-control.md#candi-socket-api) marks as never
exposed (`server.stop`, `session.delete`, `jonggrang.exec`, harness reports,
plugin installs, …), and every `workspace_id`, `tab_id` or `pane_id` in
`params` must be in scope.

## Confirm

In control mode a risky action waits for your answer in candi. The call
blocks until you answer; nothing runs before that.

- **Where**: every candi client attached to the operator's session (the
  `--session` / `operator.session` one) shows the prompt, the same overlay
  [local MCP confirm](local-mcp.md#confirm) uses. Its title is
  `operator: <tool>`. Below it: who asks (the MCP client's name from its
  `initialize` call, as the client reports it), why the action needs a
  confirm, and the arguments, one `key: value` line each (secrets redacted,
  long text shortened), plus the countdown.
- **Answers**:

  | Key | Answer |
  |---|---|
  | `Enter` | allow this call once |
  | `a` | allow this kind of action (same tool, same reason) for the rest of this operator connection. Kept in memory only: a new `jonggrang mcp --operator` process asks again |
  | `Esc` | deny |

  As with local MCP, the allow keys stay dead for a moment after the prompt
  opens, so a key you meant for a pane cannot approve it. `Esc` works at
  once.
- **Timeout**: no answer within `operator.confirm_timeout` seconds
  (default 120) denies.
- **Nobody attached**: no candi client attached to the session to answer
  denies at once. A server that just started waits about 2 seconds for
  attached clients to find it first.
- **What the outside agent sees**: an error result, `<tool> denied by the
  user in candi`, `<tool> denied: timed out after 120s waiting for the
  user's confirm in candi` or `<tool> denied: nobody attached to confirm
  (…)`. A refused action never ran.

How the prompt reaches candi: the operator server runs a small broker in a
private dir next to the session's socket,
`<candi config>/sessions/<session>/operator-confirm/<pid>-<random>/`
(`~/.config/candi/operator-confirm/…` for the `default` session), with its
socket `c` and the token file `token`, both readable by you only. candi
clients scan that dir every second and connect. The dir goes away when the
server exits; dirs of servers that died are swept by the next one. A
client started with `CANDI_SOCKET_PATH` (not a session name) looks next to
that socket instead.

In full mode nothing is asked. In read-only mode the risky tools do not
exist.

### Granted mode, error codes and pending confirms

- The `initialize` result carries a `jonggrang` block: `{mode, session,
  projects, sessions, candi_call, confirm_timeout, device?}`: the mode and
  scope this connection was granted.
- Every error carries a stable machine code in `data.code`: an
  `isError: true` tool result as `result.data.code`, a JSON-RPC error as
  `error.data.code`. Branch on it, never on the text; the text stays as
  it was and is for people: show it to the user. The codes (the spec's
  `operator.error_codes` enum; `HOST_ERROR_CODES` in
  crates/jg-mcp/src/operator.rs):

  | `data.code` | When |
  |---|---|
  | `not_found` | The named tool, method, project, task, agent, pane, file, session or subscription does not exist (or is not in this mode's tool list), or the project has no board yet. |
  | `refused` | Refused for safety: a protected store (env files, credentials …), a target outside this operator's scope, or an action the host never does remotely. Nothing ran. |
  | `confirm_denied` | Control mode: the user denied the confirm. Nothing ran. |
  | `confirm_timeout` | Control mode: nobody answered the confirm within `operator.confirm_timeout`. Nothing ran. |
  | `confirm_nobody` | Control mode: no candi client is attached to ask for the confirm. Nothing ran. |
  | `not_running` | The candi session the call needs (the project's) is stopped or cannot be reached, or it runs but has no workspace for the project (its team is down): start it with `session_create`, `team_up` or `jonggrang up`. Nothing was sent. |
  | `unsupported` | The host's candi lacks the candi API method the tool needs, or the method needs an opt-in the connection did not make (`events/subscribe` without the push capability). |
  | `mode` | The connection's mode is too low: a write tool in read-only mode, or `candi_call` while it is off. |
  | `invalid_args` | A missing, malformed or out-of-range argument, an ambiguous `project`, or a malformed JSON-RPC message. |
  | `conflict` | The target's state forbids it: the name already exists, the session is running, the lease is held or the task already touched the file. |
  | `busy` | Too many at once (subscriptions, pane streams, calls) or the server is closing: retry later. |
  | `internal` | Anything else: the underlying command ran and failed (its output is in the text). |

  A client must treat an unknown code as `internal`; hosts up to
  0.52 send no `data`.
- An `isError: true` tool result also carries `jonggrang.code`, the
  older, finer code, kept for older clients: `unknown_tool`, `mode`,
  `confirm_denied`, `confirm_timeout`, `confirm_nobody`,
  `project_not_found`, `project_ambiguous`, `no_board`, `out_of_scope`,
  `refused`, `bad_argument`, `not_found`, `rate_limited`, `not_running`,
  `unsupported`, `failed` (`ERROR_CODES` in
  crates/jg-mcp/src/operator.rs). Each maps to one `data.code`
  (`unknown_tool`, `project_not_found`, `no_board` → `not_found`;
  `out_of_scope` → `refused`; `project_ambiguous`, `bad_argument` →
  `invalid_args`; `rate_limited` → `busy`; `failed` → `internal`, or
  `conflict` for a state conflict); the SDKs apply that mapping for an
  older host.
- `ping` (tool, every mode) answers at once with `{server_time_ms,
  version}`: the server's clock in Unix milliseconds and its jonggrang
  version. It runs nothing and is not logged: time the round trip to
  measure latency. The JSON-RPC `ping` method still answers `{}` as the
  MCP keep-alive (every host has it; the SDKs call it `keepalive()`).
- `not_running`: a call whose project's candi session is stopped or
  cannot be reached (`project <p> is not running in a candi session`,
  `cannot reach candi session <s>: …`), or runs without the project's
  workspace (`pane_open_shell`: `not running: project <p> has no
  workspace in its candi session <s> …`); nothing was sent. Start it
  (`session_create`, `team_up`, `jonggrang up`). No new code was added
  for the missing workspace: a client handles it as any stopped session.
- User-explainable conditions no longer fall back to `internal`: a
  missing file or directory (`cwd … does not exist`, `… is not a git
  repository`, an agent without a pane) is `not_found`; a malformed
  argument (`… is empty`, `… must not …`, `pass … `, `… is not a
  directory`, bad base64) is `invalid_args`; a state that forbids the
  call (`nothing staged`, a task without a holder, a tab without a pane
  to split, `the default session always exists`) is `conflict`; `the
  default session cannot be renamed/deleted` is `refused`; pane streams
  on a non-unix host are `unsupported`. `internal` is left for a command
  that ran and failed.
- `unsupported`: a tool that forwards a candi API method (e.g.
  mark_seen's `pane.mark_seen`) reached a host whose candi is older and
  does not know the method. The text is `unsupported: this host's candi
  (<version>) lacks <method>; upgrade jonggrang on the host`; nothing
  ran.
- When a control-mode call starts waiting for the user's confirm, the
  server first sends the notification
  `notifications/jonggrang/confirm_pending` `{id, request, tool, why,
  secs}` (`request`: the JSON-RPC id of the waiting `tools/call`). The
  result then carries `jonggrang.confirm: {id, outcome}`. `id` is also the
  id of the `host.confirm_pending` / `host.confirm_resolved` events.
- `host_info` (every mode): host name, jonggrang version, the running
  jonggrang binary's canonical `path`, OS, arch,
  uptime (`uptime_secs`: Linux from `/proc/uptime`, macOS from
  `sysctl kern.boottime`, `null` on other OSes); in control and full mode also this tunnel device and the names of
  the other paired devices (names only).
- The host tools (group `host`) are read-only views of the host's own
  features: `peer_list`, `peer_status`, `tunnel_status` (never the ticket),
  `tunnel_devices` (control and full only), `autostart_status`,
  `disk_status` (what `jonggrang clean` would free, and free disk space)
  and `settings_get` (`resume_agents`, `jonggrang open`'s link policy).
  Projects outside the operator's scope are left out. Pairing, revoke,
  mode, forwarding, autostart enable/disable and clean itself stay local:
  the [Feature → API](api.md#feature--api) table says why.
- [Peers](peers.md) from an operator client: `peer_list` (every mode) has
  each peer's modes, scope, agent sharing, transport, online, queued and
  state (`removing (revoke pending)` included); with `project` it adds
  that project's message counts (`queued`, `delivered`, `refused`,
  `expired`) and the agents the peer shares with us. `peer_log {limit,
  offset}` pages through `jonggrang peer log`. `link_list {project}` is
  the project's link bus roster: its agents, then one row per peer with its
  counts and its shared `<agent>@peer` rows. `link_send {to, message}`
  (control and full) queues a message from the user to `name@peer` or
  `name@peer/project`; local agents are reached with `agent_prompt`. A
  project-scoped operator sees only the peers that share one of its
  projects (either way), in all four tools, and `link_send` refuses any
  other peer. Operator clients stay operator clients: they never pair,
  revoke, or change a peer's mode or scope
  ([Peers: Security](peers.md#security)).

## The log

Every call is recorded as an operator action, with the tool, the mode, the
session, the MCP client's name, the arguments (secret-named keys hidden,
long text shortened), whether it succeeded (`ok`, and `error` with the
first 200 characters of a refusal) and its `outcome`:

| `outcome` | Meaning |
|---|---|
| `ok` / `error` | no confirm needed; the call succeeded / failed |
| `confirmed` | you allowed it once |
| `confirmed_kind` | allowed by your "this kind" answer (asked now or earlier on this connection) |
| `denied` | you denied it |
| `timed_out` | no answer within the timeout |
| `no_confirmer` | nobody attached to confirm |

Where it goes:

- in the project's event log, kind `operator.call`, agent `operator`, when
  the call is aimed at a project with a board: a team or board tool, `diff`
  and `files_read`, and a candi tool on a workspace, tab or pane of that
  project's workspace (a confirmed or denied `pane_send` included). Read it with `jonggrang events`
  in the project (NDJSON; `-f` to follow, `--since N` for newer than event
  N), for example
  `jonggrang events | grep '"operator.call"'`;
- calls that come in over a tunnel operator stream ([Client protocol](protocol.md)) also carry `device`: the tunnel device's name and id prefix, set by the host;
- else in `$XDG_STATE_HOME/jonggrang/operator.ndjson`: calls about no
  one project (`projects_list`, `session_list`, `pane_list`,
  `workspace_list`, `events_wait`) and calls refused before they named one
  (read-only mode, the secret guards, a project outside the allowlist). The file is
  `~/.local/state/jonggrang/operator.ndjson` by default, one JSON object per line
  with `at` (Unix seconds) and `project` when one was named.

## Tested

`jonggrang e2e run operator-mcp` ([e2e/36-operator-mcp.yaml](../e2e/36-operator-mcp.yaml))
drives the server with a real stdio MCP client
([e2e/operator_mcp_client.py](../e2e/operator_mcp_client.py)) in a scratch candi session.
It checks the tools per mode, `project_open`, the board and pane tools,
`task_retry`, `memory_search`, `team_get` and a read-only refusal of `team_set`,
the `events_wait` cursor, the file guards, the confirm prompt (allow once,
deny, nobody attached), full mode, the allowlist and both logs.
`jonggrang e2e run native-client-api`
([e2e/50-native-client-api.yaml](../e2e/50-native-client-api.yaml)) runs
[e2e/stdio_operator.py](../e2e/stdio_operator.py) against a real candi
session: `team_status` answered while an `events_wait` waits,
`notifications/cancelled`, a pushed `task.added` and a `pane/subscribe`
stream carrying a `pane_send`'s output.

[Over the tunnel](#over-the-tunnel-another-server) was checked by hand on
one machine: two sandboxed jonggrang homes (separate `HOME`,
`XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_RUNTIME_DIR`), `tunnel up
--no-relay`, pairing, the by-hand calls, read-only, a confirmed `pane_send`
in a sandboxed candi client, both logs and a pairing each way.
`jonggrang e2e run tunnel` ([e2e/37-tunnel.yaml](../e2e/37-tunnel.yaml))
covers pairing, modes and revoke over iroh.

## See also

- [API reference](api.md): every tool in detail; [Build a client](build-a-client.md): an SDK over the tunnel.
- [Remote teams](remote.md): `ssh host …` setups.
- [Sessions](sessions.md): candi sessions and `projects --json`.
- [Local MCP servers](local-mcp.md): MCP servers for your team's agents (the other direction).
