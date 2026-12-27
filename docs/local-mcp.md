# Local MCP servers for remote teams

When you attach to a team on another machine (`jonggrang attach --remote`,
see [Remote teams](remote.md)), its agents only see the MCP servers set up on
that machine. `jonggrang machine mcp` keeps a list of MCP servers on **your
own machine**, meant for your remote teams' agents while you are attached.
Nobody else on the server can use them.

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
- **Your bridge has the last word.** It applies the tools allowlist and
  refuses JSON-RPC batches and lines that are not one JSON object itself, so
  an agent that runs `jonggrang mcp-proxy` from its shell gets no more than
  the hook allows.
- **Your machine decides confirm**, too: see [Confirm](#confirm).
- **What the server can and cannot do.** Agents run as the server's OS user,
  so anything the server side does (the hook, its registration file, the
  token next to the socket) can be bypassed by an agent on that host. It can
  therefore open a stream with the right token and call an allowed tool of a
  server without confirm, exactly as its `local-<name>` entry could. It
  cannot call a tool outside the allowlist, reach a server that is not
  forwarded, see a command, env value, URL or header, or get a confirm
  server's call through without your answer: those checks run on your
  machine.

## Confirm

`jonggrang machine mcp confirm <name> on` makes each tool call of that
server wait for your answer. A server with confirm on is marked
`confirm: on` in `list`.

- **The bridge holds the call.** Each `tools/call` of a confirm server is
  kept on your machine, not passed to the local server, until you answer.
  Other messages (`initialize`, `tools/list`, notifications) pass as usual.
  A call outside the allowlist is refused before it is asked.
- **The prompt is in your local candi** (the client of `jonggrang attach
  --remote`): `local-chrome.navigate — requested by worker-2 (task foo,
  reported by server)`, a short argument summary (secrets masked) and a
  countdown. Keys: `↵` allow once, `t` allow this tool for 10 minutes, `a`
  allow this tool until you detach, `esc` deny ([keybindings](keybindings.md)).
  Several requests queue; one whose connection closed disappears.
- **No answer within 60 seconds means deny**, whether candi is focused or
  not. A denied or timed-out call gets the JSON-RPC error "denied by the
  user" and never reaches the local server.
- **Grants stay on your machine**, in the attach's memory, keyed on (server,
  tool): never by agent or task, which come from the server and are only
  shown. They end when you detach; changing or removing a server drops its
  grants. Nothing the server writes (a grants file, a forged agent name) can
  make a call pass.
- The prompt reaches the bridge through a private unix socket on your
  machine (0600, in a 0700 dir, with its own token), never forwarded to the
  server. Each call is asked exactly once: the server's hook no longer asks.

## How forwarding works

`jonggrang attach --remote <target>` does this only when your registry has
entries; with an empty registry attach is unchanged.

1. It picks the servers that are enabled and in scope for the session (the
   machine label comes from `jonggrang machine list`, matched by target).
2. It starts a **bridge** on your machine: a unix socket in a fresh 0700 dir
   under `$XDG_RUNTIME_DIR/jonggrang/mcp/` (else
   `~/.local/state/jonggrang/mcp/`).
3. It opens its own ssh connection to the target (a control master, with
   agent and X11 forwarding off; it may ask for your password once), and runs
   `jonggrang mcp-forward register` there with the names, tool allowlists
   and confirm names (for display only) on the command line and a fresh random token on stdin.
   When the binary is not on the host yet (candi installs it), it retries in
   the background for two minutes.
4. It adds a reverse forward from the server's socket to the bridge
   (`ssh -O forward -R`).

Each agent launched in that session gets one MCP server per name,
`local-<name>`, which runs `jonggrang mcp-proxy <name>` on the server. Every
connection presents the token; a wrong token is closed without a word and a
name that is not forwarded is refused. For each connection the bridge starts
the server here: a fresh process for a stdio server (its command, args, env
and cwd), or, for an http server, one `curl` POST per message with the URL
and headers in a 0600 config file, never on a command line (`Mcp-Session-Id`
is kept between posts).

`mcp-forward` and `mcp-proxy` are internal commands, hidden from `--help`.

**Live changes.** While you are attached, attach re-reads the registry every
second (the candi `MCP servers…` menu and `jonggrang machine mcp` edit it).
When the forwarded names or allowlists change it registers again with the
same token; a changed command, env or header reaches the bridge only. Open
connections of a removed, disabled or changed server are closed. Agents load
MCP servers only at start, so the server restarts idle agents of the session
onto the new set and tells the lead.

**Lifetime.** On detach, attach unregisters (the token and socket go), closes
its ssh connection and stops the bridge. Agents keep their `local-<name>`
entries: while you are away their calls fail with "local MCP <name> is not
connected: the user who registered it is not attached", and work again when
you attach. Problems after candi has taken over the terminal are written to
`attach.log` in the runtime dir above.

**What the server stores**, in its own 0700 runtime dir: per session a 0600
JSON file with the names, tool allowlists and confirm names, and while you
are attached a 0700 dir with the 0600 token file and the socket. Never a
command, an env value, a URL or a header.

## From candi: MCP servers…

**MCP servers…** opens a centered dialog with the servers kept on this
machine. It is in the global menu (the launcher), and in the space menu of a
team reached with `jonggrang attach --remote`. Each row shows the server's
transport, whether it is enabled, its scope, its tool allowlist and its
status for this connection:

| Status | Meaning |
|---|---|
| `forwarded` | enabled and in scope here |
| `not in scope` | enabled, but not for this machine or session |
| `disabled` | switched off |
| `error` | its last test failed |
| `enabled` | on a client that is not attached to a remote team |

The dialog's actions: **Add…** (a name, then a command line or an
`http(s)://` URL, then env or header rows, whose values are masked), **Import
from Claude Code…** (checkboxes), **Enable**/**Disable**, **Scope…** (all
machines and sessions, this machine, or this session), **Tools…** (starts the
server here, lists its tools with checkboxes, saves the allowlist), **Test**
and **Remove** (asks first).

The dialog always runs on your own machine, also when you are attached
remotely. It runs your local `jonggrang machine mcp` and changes only the
local registry; the attach bridge reloads it. The server never sees commands,
env values or headers. The keys are listed in
[Keybindings](keybindings.md#local-mcp-servers). They are fixed and cannot
be rebound.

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
