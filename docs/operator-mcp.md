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

The transport is stdio only. Run it locally, or on another machine over SSH:

```bash
jonggrang mcp --operator                       # control mode, every project
jonggrang mcp --operator --mode read-only      # look, never touch
jonggrang mcp --operator --project ~/code/app --project ~/code/api
ssh host jonggrang mcp --operator --mode full  # a team on another machine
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
  `session X is not shared by this operator`.
- The session in scope (`--session`) must be one of them: an explicit
  `--session` outside the list is an error; without one, the default
  session is kept when allowed, else the first allowed is used. The candi
  tools act only on that session.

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

## Modes

| Mode | Tools listed | Risky actions |
|---|---|---|
| `read-only` | only the read tools: `projects_list`, `session_list`, `team_status`, `task_list`, `task_get`, `memory_search`, `memory_get`, `team_get`, `report`, `branch` (`list` and `show` only), `workspace_list`, `tab_list`, `pane_list`, `pane_read`, `events_wait`, `diff`, `files_read` | not listed, and refused if called |
| `control` (default) | all but `candi_call` | need your confirm in candi: `team_down`, `session_move`, `task_revert` (not with `dry_run`), `team_set`, `branch` `close`, `workspace_close`, `tab_close` of a tab holding a shell pane or the board, `pane_send` / `pane_keys` to a pane that is not an agent's, `pane_close` of a pane that is not an agent's. See [Confirm](#confirm) |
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
| board | `team_status` | tasks, agents, leases and tasks awaiting approval with their lanes, as JSON |
| | `task_list`, `task_get` | the board's tasks, one task in full |
| | `task_add`, `task_cancel` | add a task, drop one (its agent is told) |
| agents | `agent_add`, `agent_stop`, `agent_restart` | size the team, as the lead does |
| | `agent_prompt` | `agent`, `text`: send an agent a prompt |
| reviews | `review_approve` | a task in `approval` becomes done, with your authority (every lane counts as approved) |
| | `review_reject` | `reason`: back to its assignee, who is told |
| planning | `task_retry` | `task`: a task in review or blocked back in the queue (`task retry`) |
| | `task_revert` | `task`: revert a done task's commit (`task revert --yes`); `dry_run` only shows it. **confirm** in control mode, unless `dry_run` |
| | `task_import` | `plan`: import a plan YAML file inside the project (`task import`); `dry_run`. A file outside the project is refused |
| | `memory_search`, `memory_get` | `query` and/or `path` (`limit`); `id`: one node (`memory search`, `memory show`) |
| | `team_get` | the team config (`team show`); `global` for the global file |
| | `team_set` | `lead`, `worker` (list), `workers`, `reviewer`, `profile` (list), `max_agents`, `layout`, `global` (`team set`); **confirm** in control mode |
| | `layout` | `tab`, `preset`: apply a named layout to a team tab; `board`, `save` (writes jonggrang.yaml) (`layout <tab> <preset>`) |
| | `board_hide`, `board_show` | take the board pane out of the layout and put it back (`board hide` / `show`) |
| | `compact` | `action`: `on`, `off` or `status` (default) (`compact`) |
| | `branch` | `action`: `list` (default), `show` (`name`: one row of `branch list`), `create` (`name`: a branch team in the operator's session), `close` (`name`, `push` true/false; **confirm** in control mode) |
| | `report` | the session report since the last `up` (`report`); `since`, `all` |
| candi | `workspace_list`, `workspace_focus` | workspaces in scope (id, label, counts, project); focus one |
| | `workspace_close` | close a workspace and its panes; **confirm** in control mode |
| | `tab_list`, `tab_create`, `tab_focus` | tabs in scope; a new tab with a shell; focus one |
| | `tab_close` | **confirm** when it holds a shell pane or the board |
| | `pane_list` | panes in scope: id, workspace, tab, title, cwd, kind (`agent`, `board`, `shell`), the agent's name, role and status |
| | `pane_read` | `pane`: recent output with scrollback (`lines`, default 200, at most 2000), or `screen: true` |
| | `pane_send`, `pane_keys` | text (Enter unless `enter: false`) or key names; an agent's pane takes them, a shell pane needs a **confirm** |
| | `pane_split`, `pane_focus`, `pane_zoom` | a new shell beside a pane; focus; zoom `toggle`/`on`/`off` |
| | `pane_close` | an agent's pane closes; any other pane needs a **confirm** |
| | `layout_apply` | `tab` and `preset` (like `jonggrang layout`), or tab `apply` / `reset` |
| | `notify` | `title`, `body`: a candi toast |
| watching | `events_wait` | see [Watching](#watching) |
| files | `diff` | the working-tree diff against HEAD, or `task`: that task's changeset; `max_bytes` (default 64 KiB, at most 512 KiB) |
| | `files_read` | `path` inside the project; `max_bytes` as above. Env files, credentials, the bot store and `local-mcp.toml` are refused, also through a symlink |
| raw | `candi_call` | `method`, `params`: any candi API method without a tool of its own; see [candi_call](#candi_call) |

The candi tools see only the operator's session, and in it only the
workspaces of the projects in scope (from each project's
`.jonggrang/runtime.json`). With an empty allowlist they see every
workspace of the session, plain shell workspaces included.

Each planning tool runs the matching `jonggrang` command with `--json` as
you, at the project's root, and returns its JSON document unchanged: the
tool and the command are one contract (`jonggrang <command> --help`).

## Watching

`events_wait` is a long-poll. It returns `{cursor, events}`; pass the
cursor to the next call to get what changed since. Without a cursor it
starts now.

- `timeout`: seconds to wait for an event (default 30, at most 60; 0
  answers at once).
- candi events: `workspace.created` / `closed` / `focused` / `renamed`,
  `tab.created` / `closed` / `focused` / `renamed`, `pane.created` /
  `closed` / `focused`, `pane.agent_status_changed`.
- Board events of the projects in scope, behind the same cursor: the
  ledger's `task.*`, `review.*`, `agent.*`, `lease.*` and `operator.*`
  events (state changes, approvals, agents joining and leaving, leases
  taken and released, operator actions). `events_wait`'s own
  `operator.call` entries are left out, so a wait never wakes the next.
- Filters: `project`, `kinds` (kinds or prefixes, e.g. `["task",
  "pane.agent_status_changed"]`), `pane`, and `output` (a regular
  expression; needs `pane`): waits until that pane's output matches
  (`pane.output_matched`, through candi's `pane.wait_for_output`).

The server compares snapshots of the session and the ledgers, and keeps
the last 32 cursors in memory. A cursor it does not know (another server
process, or too old) starts over, and the answer carries `reset: true`. A
pane that appears and disappears between two looks (every half second) is
not reported.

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

## See also

- [API reference](api.md): every tool in detail; [Build a client](build-a-client.md): an SDK over the tunnel.
- [Remote teams](remote.md): `ssh host …` setups.
- [Sessions](sessions.md): candi sessions and `projects --json`.
- [Local MCP servers](local-mcp.md): MCP servers for your team's agents (the other direction).
