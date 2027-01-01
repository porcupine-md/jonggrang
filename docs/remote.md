# Remote teams (SSH or the tunnel)

![jonggrang attach --remote buildbox: the picker lists the host's sessions with demo-app preselected and marked as this project, Enter opens the remote workspace, where the claude lead adds a worker that claims, finishes and commits the sort task on the board](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/remote/remote-attach.gif)

`attach --remote` from a laptop: the session picker, then the team running on the host.

A team can run on another machine and you attach to it from here over SSH,
or over the [tunnel](tunnel.md) when the host has no sshd or no open port
(`jonggrang tunnel up` there, pair this device, then the same `attach
--remote`; see [Transport](#transport-ssh-or-the-tunnel)).
Start the team there with `jonggrang up`, then:

```bash
jonggrang attach --remote me@buildbox                   # pick one of the host's sessions
jonggrang attach --remote me@buildbox --session my-proj # no picker

jonggrang machine add me@buildbox --label buildbox      # save it
jonggrang machine list
jonggrang machine rm <profile-id>                       # also: status, reconnect, rename, enable, disable
jonggrang machine install me@buildbox                   # install or update jonggrang there
jonggrang machine mcp list                              # MCP servers kept here for remote teams
```

Every `machine` subcommand takes `--json` (or the global `jonggrang --json
machine …`): one JSON document on stdout, or `{"error": "..."}` with a
non-zero exit. For example `jonggrang --json machine add me@buildbox` prints
`{id, label, target, session, enabled}`, and `machine rm` prints
`{id, removed}`. See [Agent control](agent-control.md#the---json-contract).

`jonggrang machine mcp` registers MCP servers on this machine for your remote
teams' agents; their commands and tokens stay here. See
[Local MCP servers](local-mcp.md).

Without `--session`, on a terminal, `attach --remote` first lists the host's
candi sessions. It uses the same SSH setup and the remote binary that attach
would use. With more than one session it shows the session picker from the
[guide](guide.md#start-the-team):

- running sessions come first
- the session named after this project's directory is preselected and
  marked `◂ project`
- `↵` attaches, and starts a stopped session
- `q` quits
- a remote list has no space, pane or team counts

A stopped team session comes back with its tabs, but the agent and board
panes are plain shells. To get the team back, run `jonggrang up` in the
project on the host, for example in a new tab of the attached session
(`ctrl+b c`). `up` sees that the agents are gone and starts the team again,
with the same agent names and tasks.

With one session, attach goes straight to it. The list can fail, for example
when the host has no `jonggrang` yet or one too old to list sessions. Then
`attach` prints a one-line note and attaches to the session named after this
project's directory, as it does without a terminal.

When `attach --remote` gets SIGTERM, SIGHUP (its terminal window closed) or
SIGINT, it passes the signal to its client. The client restores the terminal
like a detach does. The SSH bridge is cleaned up and the remote session keeps
running. `attach` exits with 128 + the signal number (143, 129, 130). A local
`jonggrang attach` does the same.

### Transport: ssh or the tunnel

`attach --remote <machine>` goes over the [tunnel](tunnel.md) (iroh, no
sshd on the host) when `<machine>` is a host this machine joined with
`jonggrang tunnel join` (its name, host id or ticket; see `jonggrang tunnel
machines`), and over ssh otherwise. `--transport ssh|iroh` overrides that:

```bash
jonggrang attach --remote buildbox                    # a joined tunnel machine: iroh
jonggrang attach --remote buildbox --transport ssh    # force ssh (an ssh config host)
```

Over the tunnel the session picker, the version check, signals and detach
work as over ssh. The differences:

- nothing is installed or seeded on the host: its tunnel daemon is
  jonggrang itself and serves the attach. A version mismatch is reported
  (update jonggrang on the host); it never blocks the attach;
- the host must run `jonggrang tunnel up`, and this device must be paired
  with mode `control` or `full` ([Quick start](tunnel.md#quick-start));
- on the same LAN the host is found by its node id even when its address
  changed since pairing and there is no internet (local network discovery,
  on by default; `JONGGRANG_NO_MDNS=1` turns the lookup off for the attach:
  [mDNS](tunnel.md#finding-the-host-on-the-lan-mdns));
- [local MCP forwarding](local-mcp.md#over-the-tunnel), dropped files,
  pasted images and the clipboard work too, carried by tunnel streams
  instead of ssh ([Side channels](tunnel.md#side-channels-over-the-tunnel));
- errors name the cause: the daemon not running, the device not paired or
  revoked, its mode too low, the relay unreachable
  ([Troubleshooting](tunnel.md#troubleshooting)). Revoking the device or
  changing its mode on the host ends a live attach at once;
- plain `ssh`, `scp` and `git` reach the host through the tunnel too, for
  devices with mode `full` ([SSH through the tunnel](tunnel.md#ssh-through-the-tunnel));
- a host started with `tunnel up --session S` or `--project P` shows only
  those sessions in the picker and refuses the others
  ([Scope](tunnel.md#scope-sessions-and-projects)).

From a phone there is no local jonggrang: SSH in with a phone terminal app
and run `jonggrang attach` on the host. [Using jonggrang from a phone](phone.md)
covers the apps, compact mode and the keys.

### Version mismatch warning

Before attaching, `attach --remote` compares this binary's jonggrang release
with the one installed on the host. It also checks whether the session's
running server is on the same build. When they differ, in either direction,
it prints one block on stderr and shows a "Version mismatch" toast once in
the attached session:

```text
warning: jonggrang versions differ: this machine 0.30.0, me@buildbox 0.31.0
  This machine is older: run `jonggrang update` here.
```

| Case | What attach says |
|---|---|
| this machine is older | run `jonggrang update` here |
| the host is older | run `ssh <host> jonggrang update`. The remote session then upgrades in place on the next attach |
| same release, different build (a dev build on one side) | a softer one-line note |
| the host's version cannot be checked (its jonggrang is too old to report it, or it did not answer) | a note saying so |

Builds are compared only when both sides are the same platform (OS and CPU),
or when both binaries carry a build id. So a macOS laptop and a Linux server
on one release stay silent. The warning never blocks the attach.
`JONGGRANG_NO_VERSION_WARNING=1` turns it off.

### The binary on the host

The remote side runs the same `jonggrang` binary, as `jonggrang runtime …`.

- attach looks for a compatible `jonggrang` on the host's PATH, in
  `~/.local/bin` and in `~/.cargo/bin`.
- When there is none, the first interactive attach offers to copy this
  binary to `~/.local/bin/jonggrang`. Nothing is downloaded.
- Nothing named `candi` or `herdr` is needed or installed.
- The host must have the same OS and CPU architecture as this machine.
  Otherwise set `CANDI_REMOTE_BINARY` to a matching `jonggrang` build.
- SSH uses your own keys, `~/.ssh/config` and ssh-agent to log in. The
  agent is not forwarded to the host. See [Security](#security).

### Installing jonggrang on the host

`jonggrang machine install <ssh-target>` installs or updates jonggrang on a
host without attaching, so `ssh host jonggrang mcp --operator` (the
[operator server](operator-mcp.md)), `ssh host jonggrang up` and scripts work
there on a fresh machine:

```bash
jonggrang machine install me@buildbox                  # this binary's version
jonggrang machine install me@buildbox --version v0.52.0
jonggrang machine install me@buildbox --json
```

It runs three plain `ssh <target>` commands with your own keys and config:

1. It reads the host's OS and CPU (`uname`) and its jonggrang:
   `~/.local/bin/jonggrang`, else the one on its PATH, with its `--version`.
2. When the host already has the wanted version it stops: `already up to
   date`. Without `--version` the wanted version is this binary's, and a
   newer one on the host is kept. `--version` installs exactly that release,
   older or newer.
3. Otherwise it picks the binary. This very binary is used when the host has
   the same OS and CPU and the wanted version is this one's. Otherwise it
   downloads the release for the host (`jonggrang-<os>-<arch>.tar.gz` from
   the same place as [`jonggrang update`](update.md), `JONGGRANG_DOWNLOAD_BASE`
   included) and checks it against the release's `SHA256SUMS`.
4. It streams the binary over ssh into a temporary file next to
   `~/.local/bin/jonggrang` and checks its SHA256 there too (with
   `sha256sum` or `shasum`, when the host has one). Then it renames the file
   into place and runs its `--version`. A failed check leaves the old binary.

`--json` prints `{target, installed, version, path, was, source, platform}`:
`installed` is false when the host was already up to date, `was` is the
version found before (or null), `source` is `local` or `release` (null when
nothing was copied). Hosts are Linux or macOS on x86_64 or arm64.
`~/.local/bin` must be on the host's PATH for a plain `ssh host jonggrang …`.

It is a command on this machine only. It is not in the operator API: it
copies a binary to another machine and runs it there over your own ssh. The
Rust SDK has no ssh transport of its own (`OperatorCommand` wraps `ssh host
jonggrang mcp --operator`), so a client runs `jonggrang machine install
<host> --json` before it starts that command.

### Dropping files and pasting images

![In attach --remote, ctrl+b c opens a shell tab on the host, `file ` is typed and screenshot.png is dropped onto the terminal: the line shows a path under jonggrang-drop-1001 on the host, and Enter prints PNG image data, 480 x 200](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/remote/remote-drop.gif)

A local file dropped into a remote pane: the pane gets its path on the host.

In `attach --remote` the panes run on the host, so a local file path means
nothing to them. Two bridges move the bytes over the attach's own SSH
connection.

**Drop a file.** Drag one or more files from Finder or your file manager
onto the terminal. The terminal sends their local paths as a bracketed
paste. When that paste holds only absolute paths of existing local files:

1. Each file is uploaded to a private directory on the host:
   `$XDG_RUNTIME_DIR/jonggrang-drop-<uid>/`, else `/tmp/…`. The directory is
   mode 700 and the files are 600.
2. The pane gets the host paths instead, quoted the way the terminal quoted
   them.
3. Files there older than a day are deleted on the next drop.

Terminals write dropped paths in one of four forms. All four are understood:

| Form | Terminals |
|---|---|
| backslash-escaped | iTerm2, Terminal.app, Ghostty, WezTerm's default |
| single-quoted | GNOME Terminal and other VTE terminals |
| double-quoted | Windows Terminal |
| `file://` URIs | some others |

The e2e scenarios drop escaped and single-quoted paths. Unit tests cover all
four.

Limits: at most 32 files, 50 MiB each, 30 seconds for the whole drop. In
these cases the original paste reaches the pane unchanged:

- a limit is exceeded
- an upload fails
- the paste is anything else: text, a relative path or a missing path

When the paste named local files, a toast says why.

A pasted path counts as a drop too, with or without a trailing space.
An image file path is uploaded like any other file. It does not go to the
clipboard image directory below, which is only for image data on the
clipboard.

**Paste an image.** Put an image on this machine's clipboard, for example a
screenshot. In the remote pane, press Ctrl+V, or ⌘V or your terminal's paste
key. The paste key sends an empty bracketed paste when the clipboard holds
no text.

1. The client reads the image: the macOS pasteboard, `wl-paste` on Wayland,
   `xclip` on X11, PowerShell under WSL.
2. It sends the image to the host. The host stores it as
   `$TMPDIR/candi-clipboard-images-<uid>/client-…-clipboard-….png`
   (directory 700, file 600).
3. The host pastes that path into the pane, so an agent such as Claude Code
   can read it.

Images can be up to 16 MiB. The staged files are removed when this client
disconnects. Any left older than 24 hours are removed at the next paste.
When the clipboard has no image, Ctrl+V reaches the pane as a normal Ctrl+V.
To rebind or turn off the key, set `remote_image_paste = "ctrl+v"` under
`[keys]` in candi's config. An empty value turns it off.

To try both:

1. Run `jonggrang attach --remote me@buildbox`.
2. In a pane's shell, type `ls -l ` and drop a file onto the terminal. The
   line shows a path under `jonggrang-drop-…`. Press Enter to see the file
   on the host.
3. Take a screenshot to the clipboard. Type `file `, press Ctrl+V, then
   Enter. The output says `PNG image data`.

The `remote-drop` and `remote-image-paste` [e2e scenarios](e2e.md) cover
both.

### Opening links on this machine

A program on the host that opens a browser normally tries to open it on the
host, where there is none. Examples: `claude` login, `gh auth login --web`,
`npm login`, docs links. In a candi pane, links open on the machine you
attached from instead:

- `jonggrang open <URL|FILE>...` opens a link for you. Inside a candi pane, an
  http(s) URL goes to your attached client. Outside candi, with no client
  attached, or when the server is too old to forward links, it opens with this
  machine's opener (xdg-open or wslview, `open`, or the Windows URL handler)
  and says so. It exits non-zero when nothing could open the link.
- Every pane gets `BROWSER` pointing at a small script that runs
  `jonggrang open`, so tools that honour `$BROWSER` go through it. Panes also
  get `JONGGRANG_OPEN=1`. candi keeps your own `BROWSER` if you set it under
  candi's pane env config.
- Only `http://` and `https://` URLs travel to the client. A file opens on the
  machine that has it, which is the host for a remote pane. Other schemes are
  refused.
- URLs longer than 2048 bytes are refused. Each pane can send at most 5 links
  a minute.
- With several clients attached, only the most recently active one opens the
  link.

The open policy works like the clipboard policy (see [Security](#security)):

| Policy | What happens |
|---|---|
| `allow` | the link opens in your browser |
| `ask` | a prompt shows the full URL and the pane or agent that asked. `y` opens it, `n` or Esc drops it; Enter does nothing |
| `off` | the link is dropped |

The default is `ask` for remote sessions and `allow` for local ones. When
another dialog is open, an `ask` link is dropped. The client checks the URL
again before it opens anything and never passes it through a shell.

| Scope | How |
|---|---|
| one attach | `jonggrang attach --open allow` (or `ask`, `off`), local or with `--remote` |
| always | `remote = "ask"` and `local = "allow"` under `[open]` in candi's config |

```toml
[open]
local = "allow"
remote = "ask"
```

An older client ignores the request, so nothing opens. An older server makes
`jonggrang open` fall back to the host's own opener.

### Security

The host runs programs you did not write, agents included. Two things stop
them from reaching back into this machine.

**No agent or X11 forwarding.** attach's SSH config includes your
`~/.ssh/config`. A `ForwardAgent yes` there would let any program on the host
sign with your SSH keys. So every ssh and scp that attach runs gets
`-o ForwardAgent=no -o ForwardX11=no`. Command-line options win over every
config file. To forward the agent anyway:

| Scope | How |
|---|---|
| one attach | `jonggrang attach --remote me@buildbox --forward-agent` |
| always | `forward_agent = true` under `[remote]` in candi's config |

X11 is never forwarded.

**Clipboard writes from panes.** A program in a pane can set your clipboard
with an OSC 52 escape. If you then paste a command it planted, the command
runs on this machine. The clipboard policy decides what happens:

| Policy | What happens |
|---|---|
| `allow` | the clipboard is set |
| `ask` | a prompt shows where the text came from and a preview. `y` copies it, `n` or Esc drops it |
| `off` | the write is dropped |

The default is `ask` for remote sessions and `allow` for local ones. Remote
means `attach --remote` and saved SSH machines. In the prompt, Enter does
nothing, so a key typed for the pane cannot approve it. When another dialog
is open, an `ask` write is dropped.

| Scope | How |
|---|---|
| one attach | `jonggrang attach --clipboard allow` (or `ask`, `off`), local or with `--remote` |
| always | `remote = "ask"` and `local = "allow"` under `[clipboard]` in candi's config |

Copying with the mouse or copy mode is your own action and is never asked
about.

**Local MCP servers.** With servers registered in `jonggrang machine mcp`,
attach also opens a reverse unix-socket forward to a local bridge, on its own
ssh connection (agent and X11 forwarding off), or over a
[tunnel](tunnel.md) machine on its own iroh link. The server learns only names
and allowed tool names; every stream must present a random token kept in a
0600 file in a 0700 dir, and your bridge enforces the tools allowlist itself.
With no servers registered, attach does none of this. Details:
[Local MCP servers](local-mcp.md#how-forwarding-works).
