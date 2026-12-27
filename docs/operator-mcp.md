# Operator MCP

`jonggrang mcp --operator` is an MCP server for an **outside agent**, such as
a personal assistant or any MCP client, that drives jonggrang and candi
**the way you do**. It is not a team member. It opens, starts and stops
project teams, moves them between candi sessions, and plans and steers a
team's board with the lead's authority.

The plain `jonggrang mcp` (without `--operator`) is the team members' server
(`task_*`, `lease_*`, `link_*` tools). Don't give it to an outside agent.

## Run it

The transport is stdio only. Run it locally, or on another machine over SSH:

```bash
jonggrang mcp --operator                       # control mode, every project
jonggrang mcp --operator --mode read-only      # look, never touch
jonggrang mcp --operator --project ~/code/app --project ~/code/api
ssh host jonggrang mcp --operator --mode full  # a team on another machine
```

Register it in your MCP client as a stdio server with that command line.

| Flag | What |
|---|---|
| `--operator` | serve the operator tools instead of a team member's |
| `--mode read-only\|control\|full` | authority (default `control`, see [Modes](#modes)) |
| `--session S` | the candi session in scope (default: `$CANDI_SESSION`, else the shared `default` session) |
| `--project PATH` | allow only this project root; repeatable. Other projects are invisible and refused |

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
  candi_call: false    # true: list the raw candi_call tool (full mode only)
  confirm_timeout: 120 # seconds a confirm waits for your answer, then denies
```

## Modes

| Mode | Tools listed | Risky actions |
|---|---|---|
| `read-only` | only the read tools: `projects_list`, `session_list`, `team_status`, `task_list`, `task_get`, `workspace_list`, `tab_list`, `pane_list`, `pane_read`, `events_wait`, `diff`, `files_read` | not listed, and refused if called |
| `control` (default) | all but `candi_call` | need your confirm in candi: `team_down`, `session_move`, `workspace_close`, `tab_close` of a tab holding a shell pane or the board, `pane_send` / `pane_keys` to a pane that is not an agent's, `pane_close` of a pane that is not an agent's. See [Confirm](#confirm) |
| `full` | all (`candi_call` only with `candi_call: true`) | run without a confirm |

The secret guards are on in every mode. The operator never returns env,
tokens, the bot credential store or the local MCP registry
(`local-mcp.toml`). Arguments that name one of them are refused, and every
result passes through the secret redactor.

## Tools

Team tools take `project`, a name as `projects_list` shows it or a root
path. You can leave it out when only one project is in scope: the only
allowlisted project, else the only one running in the operator's session.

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

## Watching

`events_wait` is a long-poll. It returns `{cursor, events}`; pass the
cursor to the next call to get what changed since. Without a cursor it
starts now.

- `timeout`: seconds to wait for an event (default 30, at most 60; 0
  answers at once).
- candi events: `workspace.created` / `closed` / `focused` / `renamed`,
  `tab.created` / `closed` / `focused` / `renamed`, `pane.created` /
  `closed` / `focused`, `pane.agent_status_changed`.
- Board events of the projects in scope: the ledger's `task.*`,
  `review.*` and `agent.*` events (state changes, approvals, agents
  joining and leaving).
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
  the call resolved a project with a board. Read it with `jonggrang events`
  in the project (NDJSON; `-f` to follow, `--since N` for newer than event
  N), for example
  `jonggrang events | grep '"operator.call"'`;
- else in `$XDG_STATE_HOME/jonggrang/operator.ndjson`
  (`~/.local/state/jonggrang/operator.ndjson`), one JSON object per line
  with `at` (Unix seconds) and `project` when one was named.

## See also

- [Remote teams](remote.md): `ssh host …` setups.
- [Sessions](sessions.md): candi sessions and `projects --json`.
- [Local MCP servers](local-mcp.md): MCP servers for your team's agents (the other direction).
