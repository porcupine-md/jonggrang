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
  candi_call: false    # reserved for a raw candi tool (not available yet)
```

## Modes

| Mode | Tools listed | Risky actions |
|---|---|---|
| `read-only` | only the read tools: `projects_list`, `session_list`, `team_status`, `task_list`, `task_get` | not listed, and refused if called |
| `control` (default) | all | need your confirm in candi: `team_down`, `session_move`. Until that prompt ships they are refused with "needs confirm (coming)" |
| `full` | all | run without a confirm |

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

## The log

Every call is recorded as an operator action, with the tool, the mode, the
session, the arguments (secret-named keys hidden, long text shortened) and
whether it succeeded:

- in the project's event log (`jonggrang events`, kind `operator.call`,
  agent `operator`) when the call resolved a project with a board;
- else in `$XDG_STATE_HOME/jonggrang/operator.ndjson`
  (`~/.local/state/jonggrang/operator.ndjson`).

## See also

- [Remote teams](remote.md): `ssh host …` setups.
- [Sessions](sessions.md): candi sessions and `projects --json`.
- [Local MCP servers](local-mcp.md): MCP servers for your team's agents (the other direction).
