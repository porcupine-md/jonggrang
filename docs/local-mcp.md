# Local MCP servers for remote teams

When you attach to a team on another machine (`jonggrang attach --remote`,
see [Remote teams](remote.md)), its agents only see the MCP servers set up on
that machine. `jonggrang machine mcp` keeps a list of MCP servers on **your
own machine**, meant for your remote teams' agents while you are attached.
Nobody else on the server can use them.

> **Status.** The registry and the commands on this page work today.
> Forwarding the servers to a remote team's agents on attach (the reverse
> SSH socket, `local-<name>` in the agents' MCP config) is still being built:
> until it lands, attach forwards nothing.

```bash
jonggrang machine mcp add github --env GITHUB_TOKEN=ghp_… -- npx -y @modelcontextprotocol/server-github
jonggrang machine mcp add docs --url https://example.com/mcp --header "Authorization=Bearer …"
jonggrang machine mcp import            # copy your Claude Code MCP servers (asks first)
jonggrang machine mcp list
jonggrang machine mcp test github       # start it here, list its tools, stop it
```

## Where it is kept

The list lives in `~/.config/jonggrang/local-mcp.toml`
(`$XDG_CONFIG_HOME/jonggrang/local-mcp.toml` when that is set). The file is
mode 0600, its directory 0700, and every change writes a temp file and
renames it over the old one.

The file holds commands, environment values, URLs and headers (tokens). None
of that ever leaves your machine: your jonggrang runs each server itself, and
a remote team only learns a server's name and its allowed tool names.

## Commands

| Command | What it does |
|---|---|
| `list [--json]` | the registered servers. Env and header values are never shown, only their keys (`GITHUB_TOKEN=***`) |
| `add <name> [--env K=V]… [--cwd DIR] -- <command> [args…]` | a stdio server: a command started on this machine |
| `add <name> --url <url> [--header K=V]…` | an http (streamable HTTP) server, called from this machine |
| `rm <name>` | remove a server |
| `enable <name>`, `disable <name>` | forward it or not; a disabled server stays registered |
| `scope <name> --all` | forward it to every machine and session (the default for `add`) |
| `scope <name> [--machine LABEL]… [--session NAME]…` | forward it only to the given saved machines (labels from `jonggrang machine list`) and remote session names. No flag: show the scope |
| `tools <name> --allow t1,t2` / `--all` | which tools agents may call (default: all). No flag: show them |
| `confirm <name> [on\|off]` | whether agents' calls of its tools wait for your approval (see [Security](#security)). No value: show it |
| `import [--from claude] [--yes]` | copy your Claude Code MCP servers, disabled (see below) |
| `test <name> [--timeout SECS]` | start a stdio server here, run `initialize` and `tools/list`, print the tool names, stop it. Tools outside the allowlist are marked `(not allowed)` |

`--json` works on every command. Names use `a-z`, `0-9` and `-` (at most 48
characters); agents will see a server's tools as `mcp__local-<name>__<tool>`.
`add` refuses a name that exists; `--force` replaces it, `--disabled` adds it
switched off.

A server is forwarded only when it is enabled **and** in scope for the
session you attach to.

`test` runs stdio servers only for now. The server gets your environment plus
its `--env` values, in its `--cwd`, and is stopped after the tool list (or
after `--timeout`, 30 seconds by default). When it fails, the last lines of
its stderr are shown.

## Security

- Nothing is forwarded by default: a server must be enabled **and** in
  scope for the session.
- The server only learns names, allowed tool names and which names need
  confirm. Commands, env values, URLs, headers and tokens stay on your
  machine.
- Every `mcp__local-<name>__<tool>` call goes through the agents' hook on
  the server. The hook refuses a name your session has not registered and a
  tool outside its allowlist. It records each allowed call as a
  `localmcp.call` event: agent, task, server, tool and an argument summary of
  at most 120 characters with secrets masked, never the full arguments.
  The board shows these calls in RECENT (`worker-1 → local-chrome.navigate`)
  and next to the agent. Details: [Guards](guards.md#local-mcp-calls).
- **Confirm.** `jonggrang machine mcp confirm <name> on` makes each call of
  that server's tools wait for your answer: allow once, allow this tool for
  the rest of the agent's task (until you detach), or deny. The hook sends
  the request (agent, server, tool, argument summary) to your machine
  through the attach's forwarded socket, using its token. No answer within
  60 seconds, or not attached, means deny. A server with confirm on is
  marked `confirm: on` in `list`.

> The prompt on your machine needs the attach-side bridge, which is still
> being built (see the Status note above). Until it answers, every call of a
> confirm server is denied.

## Importing from Claude Code

`jonggrang machine mcp import` reads your user-scope Claude Code servers:
`mcpServers` in `~/.claude.json`, and in `~/.claude/settings.json` when it has
one. Project-scope servers are not read. It lists each one:

```
  + git-hub  stdio  npx gh  (was Git_Hub)
  - old  skipped: sse transport is not supported (use http)
```

On a terminal it then asks before importing; elsewhere it imports only with
`--yes`. Imported servers are **disabled**: enable each one you want with
`jonggrang machine mcp enable <name>`. Names are lowercased and other
characters become `-`. A name that is registered already is skipped.

## Testing

`jonggrang __fake-mcp [--tools a,b]` is a hidden stdio MCP server for tests
and [e2e scenarios](e2e.md) only. Its tools echo their arguments; `env`
returns the value of the variable named by its `name` argument.
