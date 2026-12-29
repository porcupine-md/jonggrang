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
characters); agents will see a server's tools as `mcp__local-<name>__<tool>`
(opencode: `local-<name>_<tool>`, Pi: `mcp__local_<name>__<tool>`; see
[Which agents get them](#which-agents-get-them)).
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
- **Agents on your machine cannot read the registry.** A team running on the
  same machine as `local-mcp.toml` would otherwise see its env values and
  headers. The agents' hook denies the Read, Edit, Write, Grep and Glob
  tools, Bash commands and the scripts they run when they name the file or
  its temp siblings (`local-mcp.toml*`, `.local-mcp.toml.<pid>.tmp`),
  resolve into it (`~`, `$HOME`, `$XDG_CONFIG_HOME`, symlinks, globs,
  brace lists, `cd`), or search a directory that holds it (`grep -r ~/.config`,
  `rg`, `find`, `tar`). The reply names it as "the local MCP registry (your
  MCP servers' env and tokens)". jonggrang itself (`machine mcp …`, the
  bridge) is not an agent tool call and reads it as usual; `jonggrang.yaml`
  and `projects.json` next to it stay readable. Same guard as the bot's
  credential store: [Guards](guards.md#credential-stores).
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
  countdown. The agent is named as the board shows it (`worker-2`, not its
  id `a3`), looked up by the host in the project's ledger (`$JG_ROOT`, else
  the project around the proxy's directory); a caller the host cannot place
  in a project shows its id, and `no task` when it has none. Keys: `↵` allow once, `t` allow this tool for 10 minutes, `a`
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

![The confirm prompt in the local candi: local-conf.echo, requested by a2 (no task, reported by server), the argument {"word":"confirm-me"}, "denied in 59s unless you answer" and the keys ↵ allow once, t this tool 10 min, a until detach, esc deny](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/local-mcp/confirm.png)

## How forwarding works

`jonggrang attach --remote <target>` does this only when your registry has
entries; with an empty registry attach is unchanged.

1. It picks the servers that are enabled and in scope for the session (the
   machine label comes from `jonggrang machine list`, matched by target).
2. It starts a **bridge** on your machine: a unix socket in a fresh 0700 dir
   under `$XDG_RUNTIME_DIR/jonggrang/mcp/` (else
   `~/.local/state/jonggrang/mcp/`). Everything one attach keeps on your
   machine (the bridge, the confirm socket, the ssh control socket and an
   `owner` file with its pid) is in that one dir.
3. It opens its own ssh connection to the target (a control master, with
   agent and X11 forwarding off; it may ask for your password once), and runs
   `jonggrang mcp-forward register` there with the names, tool allowlists
   and confirm names (for display only) on the command line, and on stdin a
   fresh random token and each server's tool list. The tool lists are asked
   through the bridge first (`initialize` + `tools/list`, 5 seconds per
   server) and cut down to the allowlisted tools with only their `name`,
   `description` and `inputSchema`, at most 256 tools and 256 KiB per server.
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

### Over the tunnel

When the target is a machine joined with [`jonggrang tunnel join`](tunnel.md)
(an `attach --remote` over iroh), steps 3 and 4 use the tunnel instead of
ssh, with the same security properties:

- attach opens its own iroh link to the host (no ssh, no password);
- `jonggrang mcp-forward register|unregister` runs there as an argv exec
  request with the token and tool lists on stdin, which a device paired
  with mode `control` or `full` may run (`read-only`: refused);
- the reverse forward is a [fwd stream](tunnel.md#fwd-streams): the host's
  daemon listens on the socket path `register` returned, only inside its
  local MCP runtime dir, in a 0700 dir, with the socket 0600, and opens a
  stream back per agent connection, which attach connects to the bridge.
  The token check, the allowlist and the confirm prompts stay in your
  bridge; the host learns no command, env or header;
- on detach (or when the link breaks, or the device is revoked) the host
  removes the socket, and `unregister` removes the token.

### Which agents get them

| Agent | How it gets `local-<name>` | Tool names | Forwarded |
|---|---|---|---|
| `claude` | one more `--mcp-config` value | `mcp__local-<name>__<tool>` | yes |
| `codex` | `-c mcp_servers.local-<name>={command=…,args=[…]}` | `mcp__local-<name>__<tool>` | yes |
| `opencode` | a `local` MCP server under `mcp.servers` (opencode V2's shape, with `codemode: false` so every tool call reaches the hook) in the pane's `OPENCODE_CONFIG_CONTENT` (an inline config opencode merges over its other configs) | `local-<name>_<tool>` | yes |
| `pi` (1.8 or later) | jonggrang's Pi extension registers it for the session (`pi.registerMcpServer`) from the pane's `JG_PI_LOCAL_MCP` | `mcp__local_<name>__<tool>` | yes |
| `antigravity` | a `local-<name>` server in the project's `.agents/mcp_config.json`, rewritten at each launch to the current set (the only place it reads workspace MCP servers from; your own servers there stay) | `call_mcp_tool` with ServerName `local-<name>` (the hook reads it as `mcp__local-<name>__<tool>`), or `mcp_local-<name>_<tool>` when eager | yes |
| other kinds | | | no |

For every agent but antigravity the entries are built for each launch and
never written to a file, so a restart onto a new set has exactly the new
names, and your own
`opencode.json` and `.opencode/` are left alone. For opencode the hook reads
`local-<name>_<tool>` (server name, one `_`, then the tool) and matches
the allowlist after opencode's renaming of tool names (characters other than
letters, digits, `_` and `-` become `_`, so an allowed `browser.open` is
`local-chrome_browser_open`); the bridge checks the real name again.

Pi uses its built-in MCP support (no file and no proxy tool): the
extension jonggrang loads into every Pi agent (`--extension`) reads
`JG_PI_LOCAL_MCP`, a JSON object of `local-<name>` entries set in the pane
for that launch, and registers each one. Registrations live only in that
Pi session, so `~/.pi/agent/mcp.json` and the project's `.pi/mcp.json` are
never written. A same-named `local-<name>` entry in one of those files
takes precedence over the registration (Pi's rule): leave the `local-`
names to jonggrang. Pi reaches the tools from `codemode` scripts (its
default exposure; see `/mcp` in the agent). Pi names them
`mcp__local_<name>__<tool>`, turning every character other than letters,
digits and `_` into `_`, the server name's `-` too (`local-my-docs` becomes
`mcp__local_my_docs__…`). The hook reads the name back against the names
registered for the session (the longest match wins, so `a--b` is not
read as `a`) and matches the allowlist after the same renaming; each call
inside a codemode script reaches the hook as its own tool call. Pi adds a
hash suffix to tools whose renamed names collide; with an allowlist the
hook refuses those names. A pi older
than 1.8 has no `registerMcpServer`: its agents start without them.

**Live changes.** While you are attached, attach re-reads the registry every
second (the candi `MCP servers…` menu and `jonggrang machine mcp` edit it).
When the forwarded names, allowlists or confirm settings change it registers
again with the same token (and fresh tool lists); a changed command, env or
header reaches the bridge only. Open connections of a removed, disabled or
changed server are closed. Agents load MCP servers only at start, so when
names are added or removed the server restarts idle agents of the session
onto the new set and tells the lead. A new allowlist or tool list restarts
nobody: each agent's `mcp-proxy` sees the registration change and sends
`notifications/tools/list_changed`.

**Lifetime.** On detach, attach unregisters (the token and socket go), closes
its ssh connection, stops the bridge and removes its dir. An attach ended by
a signal does the same before it exits with 128+signal: SIGTERM (`pkill`),
SIGHUP (the terminal window closed, or the ssh session dropped) and SIGINT.
The unregister then waits at most 5 seconds and each ssh control command 3,
so a dead network cannot hold the exit. A SIGKILL leaves the dir behind; the
next attach removes every dir whose owner process is gone (and closes an ssh
master still running there).

Agents keep their `local-<name>`
entries: while you are away their calls fail with "local MCP <name> is not
connected: the user who registered it is not attached", and work again when
you attach. `tools/list` still answers while you are away, from the tool
list your last attach registered, so an agent whose harness starts while you
are detached (a worker restarted after its task, an overnight detach) still
has the `local-<name>` tools. A request still in flight when the connection
drops is answered the same way (a `tools/list` from the cache, a call "not
connected"). `mcp-proxy` advertises
`capabilities.tools.listChanged` and sends `notifications/tools/list_changed`
when it connects after having answered offline and when the session's
registration changes for its name (it checks the state file's mtime every
second), so the harness re-lists the live tools. Re-attaching with the same
names restarts no agent. "Connected" on the server means the socket answers, never just
that its file exists: `mcp-forward status` connects and says hello with a
name nobody forwards, which the bridge refuses (2-second limit), and
`mcp-proxy` says hello for its own name before it forwards anything. A socket
file nobody listens on (the ssh connection died, sshd leaves the file) is
removed and counts as not connected. Problems after candi has taken
over the terminal are written to `attach.log` in the runtime dir above.

**What the server stores**, in its own 0700 runtime dir: per session a 0600
JSON file with the names, tool allowlists, confirm names and the cached tool
lists (allowlisted tools; name, description and input schema only, cut down
again on the server), and while you are attached a 0700 dir with the 0600
token file and the socket. Never a command, an env value, a URL or a header.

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

| | |
|---|---|
| ![MCP servers on this machine, attached to team on l4: demo (stdio, scope all, 2 tools, forwarded) with its command and env masked as E2E_MARK=***, second (disabled), conf (forwarded), then Add… and Import from Claude Code… and the keys](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/local-mcp/mcp-menu.png) | ![Add MCP server: name github, run npx -y @modelcontextprotocol/server-github, a K=V row GITHUB_TOKEN with its value masked; values stay on this machine](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/local-mcp/mcp-add.png) |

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

The e2e scenario `local-mcp` (`e2e/35-local-mcp.yaml`) runs the whole path
against a real SSH host (`$JG_E2E_REMOTE`, default `l4`; skipped without key
auth): the registry and the client on this machine (sandbox XDG dirs, the
client in a private tmux), the team in one private dir on the host. It checks
that the agent's launch has `local-<name>` and nothing else of the entry, that a
call runs on this machine, the hook's allowlist deny and its `localmcp.call`
event, that batches and disallowed calls sent straight to `mcp-proxy` are
refused, that a second user dir with a wrong token cannot use the socket (dir
0700, token 0600), confirm (one prompt; allow once, esc and the 60-second
timeout), a live registry change (the lead is told, the idle worker restarts
onto the new name), detach ("not connected"; an agent started while
detached gets `tools/list` from the cache and, after re-attach,
`tools/list_changed` and a working call) and re-attach, SIGTERM and
SIGHUP of the attach (no local dir or ssh master left, the host says not
connected), a SIGKILL (the host's probe says not connected, the next attach
sweeps the dead dir), and that no
command, env key or value reaches the host's disk. The fake harness on the host
reports itself idle to candi (`pane.report_agent`), as a real harness's state
hooks do, so the board can restart it. Run with `--keep` and the screen
captures behind the screenshots on this page stay in the sandbox's `shots/`
dir (`capture-pane -e -p`; render them with `scripts/demo/frames2cast.py
--still`).
