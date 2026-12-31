# Tunnel: remote access without sshd

**Status: done.** `jonggrang tunnel` lets a laptop reach the teams on
another machine (the host) with no sshd, no open port and no public
address on the host. It runs over [iroh](https://github.com/n0-computer/iroh):
QUIC between two public keys, hole punching, and a relay fallback that
sees only ciphertext. On top of it you get `jonggrang attach --remote
<machine>` ([Attach](#attach-over-the-tunnel)) with dropped files, pasted
images, the clipboard and local MCP ([Side channels](#side-channels-over-the-tunnel)),
and plain `ssh`, `scp`, `rsync` and `git` through it
([SSH](#ssh-through-the-tunnel)). Plain SSH attach ([Remote teams](remote.md))
stays exactly as it is. Not built yet: tunnel machines in `jonggrang
machine`, and browser or embedded clients ([Plan](#plan)).

To drive another server's teams from an MCP client over the tunnel, see
[Operator MCP: over the tunnel](operator-mcp.md#over-the-tunnel-another-server).
Two-way links between jonggrang servers (messages and delegated tasks) ride this daemon: see [Peers](peers.md).

## Quick start

```bash
# on the host (the machine that runs the team)
jonggrang tunnel up              # foreground; or `tunnel up --service` to keep it running
jonggrang tunnel pair            # in another terminal: prints a ticket and a code, then asks y/n

# on the laptop
jonggrang tunnel join <ticket> --code ABCD-EFGH --name buildbox
jonggrang attach --remote buildbox            # pick a session, attach over iroh
ssh buildbox                                  # after adding the printed ~/.ssh/config block (mode full)

# later, on the host
jonggrang tunnel devices         # who is paired, and connected
jonggrang tunnel revoke laptop   # cut a device off at once
jonggrang tunnel down
```

Pairing grants mode `control` by default: attach, drive the session, local
MCP and drops, but no shell and no ssh. `tunnel pair --mode full` (or
later `tunnel mode laptop full`) adds those; `read-only` is refused
everything for now ([Modes](#modes-in-practice)).

## Commands

| Command | What |
|---|---|
| `jonggrang tunnel up [--relay URL]… [--no-relay] [--no-mdns] [--no-ssh] [--ssh-port P] [--project P]… [--session S]… [--lite [ADDR[:PORT]]] [--port PORT] [--service]` | start the daemon in the foreground (Ctrl-C stops it); prints the node id and a ticket. `--relay` (repeatable) uses self-hosted iroh-relays and turns off n0's DNS address lookup, `--no-relay` allows direct connections only. `--no-mdns` stops announcing the host on the LAN ([mDNS](#finding-the-host-on-the-lan-mdns)). The ssh stream to this host's sshd (`127.0.0.1:22`, another port with `--ssh-port`) is served to devices with mode `full`; `--no-ssh` turns it off. `--session` and `--project` (repeatable) limit what the tunnel exposes to those candi sessions and projects, on every stream ([Scope](#scope-sessions-and-projects)). `--lite [ADDR[:PORT]]` also serves the lite transport for embedded devices ([Lite devices](#lite-devices)). The daemon binds the UDP port it had last time (`ports.json`) when free, so a restart keeps its direct address; `--port` pins one (IPv4 and IPv6) and fails when it is taken ([Relays](#relays)). `--service` installs and starts it as a user service instead ([below](#as-a-user-service)) |
| `jonggrang tunnel down [--service]` | stop the daemon; with `--service` also stop and remove the user service |
| `jonggrang tunnel status` | is the daemon running: node id, relay, mDNS (`on`, `off` or `unavailable (…)`), connected devices |
| `jonggrang tunnel pair [--mode read-only\|control\|full] [--expires 30d] [--session S] [--lite] [--no-qr]` | on the host: print a ticket and a one-time code, the same as a `jonggrang://pair` URI and, on a terminal, as a QR code for phone apps (`--no-qr` hides the QR code), then ask you to approve the device that uses it ([Pairing](#pairing-in-practice)). `--mode` defaults to `control`; `--expires` (e.g. `30d`, `12h`) defaults to no expiry. `--lite`: for a lite device, print the code, the host id and the lite addresses instead of a ticket ([Lite devices](#lite-devices)) |
| `jonggrang tunnel join <ticket> [--code C] [--name N] [--device-name D] [--ssh-config] [--no-mdns]` | on another machine: pair it with the host of `<ticket>` and save that host as a tunnel machine. The code is asked when `--code` is missing; `--name` is the host's name here (default: the start of its node id), `--device-name` this device's name shown on the host (default: the hostname). Prints the machine's `~/.ssh/config` block; `--ssh-config` writes it instead ([SSH](#ssh-through-the-tunnel)). `--no-mdns`: do not look the host up on the LAN ([mDNS](#finding-the-host-on-the-lan-mdns)) |
| `jonggrang tunnel connect <machine> --ssh\|--operator [--no-mdns]` | pipe stdin and stdout to the machine's sshd over the ssh stream: an ssh `ProxyCommand` ([SSH](#ssh-through-the-tunnel)); `--operator`: to its operator server instead (MCP JSON-RPC in this device's mode, [Client protocol](protocol.md)). Exit 255 for a transport failure or refusal. `--no-mdns` as for `join` |
| `jonggrang tunnel machines` | the hosts this machine joined (client side) |
| `jonggrang tunnel devices` | the devices paired with this host |
| `jonggrang tunnel revoke <device>` | remove a device (id, unique id prefix of 6+ characters, or name); closes its open connections at once |
| `jonggrang tunnel mode <device> <mode>` | change a device's mode; its open connections are closed so it reconnects under the new mode |
| `jonggrang tunnel log [-n N]` | the tunnel event log (pair, connect, refuse, revoke, forward, cp …), the newest N events (default 50) |
| `jonggrang tunnel forward <machine> [-L SPEC]… [-R SPEC]… [--open PORT] [--no-mdns]` | forward TCP ports like `ssh -L/-R`, in the foreground until Ctrl-C, reconnecting with backoff ([Port forwarding](#port-forwarding)) |
| `jonggrang tunnel cp [-r] [--force] <src> <dst>` | copy files to or from a joined machine like scp, `machine:path` on either side ([File copy](#file-copy)) |
| `jonggrang tunnel ssh-shim [ssh args] <machine> <command>` | the ssh-compatible program candi's attach runs for a tunnel machine ([below](#the-ssh-compatible-shim)); not meant to be typed |

Every command takes `--json`. `pair --json` prints JSON lines: the offer
(ticket, code and `uri`, never QR art) first, then the result once the device has paired or was
refused.

`up`, `down`, `pair`, `join`, `revoke` and `mode` refuse to run for an agent
(`$JG_AGENT` set): only a human opens the host or pairs a device.

There is no `tunnel` cargo feature yet: jg-tunnel is always linked (see
[Binary size](#binary-size-and-build-time) for the proposal).

### Files

Everything lives in `tunnel/` in the jonggrang config dir
(`$XDG_CONFIG_HOME/jonggrang/tunnel/`, else `~/.config/jonggrang/tunnel/`).
The dir is `0700`, every file `0600`, and files are written atomically
(a temp file, then a rename), so a reader never sees half a file.

| File | What |
|---|---|
| `host.key` | the daemon's ed25519 key (its node id) |
| `device.key` | this machine's key as a client (`join`) |
| `devices.json` | the allowlist: paired devices, their name, mode, added and expiry time |
| `machines.json` | the hosts this machine joined, with their tickets (`transport: "iroh"`), and optionally `lite`: the same host's lite addresses, tried by `tunnel connect --operator` when iroh is unreachable. An SDK may also save a `transport: "lite"` host there (its lite address in `ticket`): only `tunnel connect --operator` dials it ([Lite devices](#lite-devices)) |
| `ports.json` | the daemon's UDP ports from its last start (`{"v4": P, "v6": P}`), bound again on restart when free |
| `tunnel.log` | the event log `tunnel log` reads |
| `ctl.sock` | the daemon's control socket (`status`, `pair`, `revoke`, `mode`, `down` talk to it) |

Agents cannot read this dir: it is a [credential store](guards.md#credential-stores).

### The wire

After the stream header (`JGT\x01`) the opener sends one JSON request line:

- **exec**: `{"argv": [...]}` (a program and its arguments, no shell;
  `jonggrang` runs the daemon's own binary) or `{"shell": "..."}` (a
  command line for `sh -c`, mode `full` only). Then stdin follows raw. The
  reply is frames `[tag u8][len u32 big-endian][payload]`: tag 1 stdout,
  2 stderr, 3 exit (an `i32`), 4 refusal (the reason as text).
- **candi**: `{"args": [...]}`; the host runs `jonggrang runtime <args>` with
  its stdin and stdout piped raw over the stream.
- **ssh**: no request line; raw bytes to the host's `127.0.0.1:22` (or
  `--ssh-port`).
- **fwd**: `{"listen": "<unix socket>"}` (local MCP, [fwd streams](#fwd-streams)),
  `{"tcp_connect": {"host": H, "port": P}}` (`forward -L`, one stream per
  local connection) or `{"tcp_listen": {"addr": A, "port": P}}` (`forward
  -R`, a control stream). The host answers one JSON line `{"ok": bool,
  "error"?, "port"?}` (`port`: what `-R` bound), then raw bytes both ways.
  Per client of a `-R` the host opens a stream back: the header, a line
  `{"socket": "", "tcp": "A:P"}`, then raw bytes.
- **exec, file copy**: `{"copy_get": {"path", "recursive"}}` (host to
  here) and `{"copy_put": {"path", "name", "dir", "force"}}` (here to host),
  answered by the daemon itself. Besides the exec tags, copy frames: `0x20`
  an entry (JSON `{"path", "dir", "mode", "size"}`, the path relative to
  the copied root), `0x21` the host accepted a put (JSON `{"target"}`),
  `0x22` the end of a file; file bytes travel as tag 1 (data) chunks.
  A get ends with exit 0 or a refusal; a put sends its tree after `0x21`,
  finishes the stream, and reads exit 0 or a refusal.

A host older than forward/cp ends such a stream without an answer; the
client then says
`this host's jonggrang is too old for forward/cp`.
- **operator** and **term**: the streams for your own clients, specified
  in [Client protocol](protocol.md).

### Modes in practice

| Mode | candi | exec | ssh | fwd | port forwarding | file copy | operator | term |
|---|---|---|---|---|---|---|---|---|
| `read-only` | refused (candi has no read-only attach yet) | refused | refused | refused | refused | refused | read tools only | refused |
| `control` | yes | only `jonggrang runtime\|candi\|mcp-forward\|status\|--version` (argv form), and file drops | refused | yes (local MCP's reverse socket) | `-L` to the host's loopback, plus `--forward-allow` targets; `-R` on the host's loopback (any address with `--forward-allow-bind`) | the shared projects and the drop dir, protected files refused | yes, risky tools confirmed in candi | yes |
| `full` | yes | any command, argv or shell | yes, unless the daemon was started with `up --no-ssh` | yes (local MCP's reverse socket) | `-L` anywhere; `-R` as `control` | any path of the host's user | yes | yes |

The kind is checked when the stream opens, and each exec request again.

### Scope: sessions and projects

By default a tunnel exposes every candi session of the host's user. Started
with `--session S` (repeatable) and/or `--project P` (repeatable), it
exposes only those; `tunnel status` (and `--json`, field `scope`) shows the
scope, and a service unit keeps the flags.

- `--session S`: only these sessions. `jonggrang runtime session list`
  through the tunnel (candi's attach picker) lists only them; attaching,
  `session attach|stop|delete`, and every `jonggrang runtime` request
  (candi stream or exec) that names another session, or names none while
  `default` is not shared, is refused with `session X is not shared by
  this tunnel`. Requests the daemon cannot pin to one session are refused:
  more than one `--session`, `--`, `--machine`/`--remote`, and `config`,
  `machine` and `integration`. `mcp-forward` is checked against its
  `--session`. A term stream without a session means `default`.
- `--project P`: operator streams see only these projects (as before), and
  attach, `runtime` requests and term streams reach a session only if it
  holds at least one shared project's space and no other project's
  (`jonggrang projects --json` on the host). A session that mixes shared
  and other projects, like a `default` holding several, is refused with
  that explanation: share it with `--session`, or move the project to a
  session of its own (`jonggrang session move`). Plain workspaces that
  belong to no project are not checked.
- Both: a session must pass both (intersection). Operator streams start in
  `default` when it is shared, else in the first `--session`, and see only
  the shared sessions and the projects whose space lives in them,
  intersected with `--project` ([Client protocol](protocol.md#operator-stream)).
- Mode `full` is **not** bound by the scope: such a device can still run
  any command (shell exec) and use the ssh stream. `tunnel up` warns when a
  scope is set; use `--no-ssh` and pair devices with mode `control` to keep
  them inside it. Per-device scopes do not exist: the scope is the daemon's.

### Pairing in practice

`tunnel pair` prints the ticket (or, with `--lite`, the host id and
addresses), the code, and both again as one
[pairing URI](protocol.md#pairing-uri)
(`jonggrang://pair?v=1&ticket=…&code=ABCD-EFGH&…`). On a terminal it also
draws that URI as a QR code in Unicode half blocks, dark on a light frame
so a phone camera reads it on a dark theme too. A phone app scans it and
pairs without typing (the SDKs parse it: [SDKs](sdk.md#pairing-from-a-qr-code)).

- `--no-qr` hides the QR code; it is never drawn with `--json` or when
  stdout is not a terminal. The URI is always printed (`uri` in `--json`).
- The QR code needs about 73 columns for an iroh URI (about 420 bytes:
  QR version 13 at low error correction; medium from 85 columns up) and
  about 65 for a lite one. In a narrower terminal
  `pair` says so and shows only the URI.
- The URI's ticket is compact: the relay URL and at most two direct
  addresses (LAN/VPN IPv4 first). The device still finds the host by its
  id through the relay, or on the LAN by [mDNS](#finding-the-host-on-the-lan-mdns).
- A photographed QR code alone does not pair anything: its code is
  one-time and expires with the offer, and you still approve the device
  here (y/n) or in candi.

| What | Lasts |
|---|---|
| the one-time code (in the text and the QR code) | 10 minutes, one use; `expires` in the URI is this time |
| a pairing | forever, unless `pair --expires 30d` (or `tunnel mode`/`revoke` changes it) |
| the ticket and the host id | as long as the host key (`host.key` in the tunnel dir) stays |

- Codes look like `ABCD-EFGH`, are one-time and valid 10 minutes. 5 wrong
  codes close the offer.
- 5 failed attempts from one device key, or 20 in total, within 10 minutes:
  further attempts are refused.
- Approval is asked at the `tunnel pair` terminal (y/n) and in an attached
  candi client through the operator confirm broker, in the session given by
  `--session`, else `$CANDI_SESSION`, else `default`. The first answer wins.
  Nobody to approve (no terminal and no attached client): refused. The
  daemon gives up after 120 s.
- Revoking a device, changing its mode or its expiry passing closes its
  live connections at once. QUIC close codes: 1 refused, 2 revoked, 3 mode
  changed, 4 host shutdown.

### As a user service

`tunnel up --service` writes and starts a systemd user unit
`jonggrang-tunnel.service` on Linux; when loginctl lingering is off it
prints a hint (`loginctl enable-linger $USER`), since otherwise the daemon
stops at logout. On macOS it installs a launchd agent
`dev.jonggrang.tunnel`. `tunnel down --service` stops and removes it.

### Decision: saved hosts stay out of candi's machine catalog

`join` saves hosts in `tunnel/machines.json` (transport `"iroh"`), not in
candi's machine catalog. That catalog is read with `deny_unknown_fields` and
its connect paths are ssh-only, so adding a transport field there would
break older binaries reading the same file. A later step merges the two
into `jonggrang machine`.

## Attach over the tunnel

```bash
# on the host
jonggrang tunnel up            # or: tunnel up --service
jonggrang tunnel pair          # mode control by default

# on the laptop
jonggrang tunnel join <ticket> --name buildbox
jonggrang attach --remote buildbox            # iroh: buildbox is a joined machine
jonggrang attach --remote buildbox --transport ssh   # force ssh
```

`attach --remote <machine>` picks iroh when `<machine>` is a saved tunnel
machine (name, host id or ticket in `machines.json`), else ssh;
`--transport ssh|iroh` overrides. For iroh, jonggrang hands candi an
ssh-compatible program, `<this binary> tunnel ssh-shim`, which candi runs
where it would run `ssh`:

- the session picker runs `jonggrang runtime session list --json` on the
  host;
- the version check runs `jonggrang runtime status client --json` and
  reports a mismatch with this binary (update jonggrang on the host). There
  is no platform detection, binary discovery or seeding: the host's tunnel
  daemon is jonggrang itself, and `jonggrang` in an exec request is the
  daemon's own binary;
- the bridge runs `jonggrang runtime [--session S] remote-client-bridge`
  with stdin and stdout piped over an exec stream; the bridge starts the
  session's server when it is stopped.

Every one of these is a plain `jonggrang runtime …` command, which the shim
sends as argv, so a `control` device can attach. Signals and detach behave
as over ssh: the client restores the terminal, the shim's exit closes its
QUIC connection, the host's bridge sees end of input and exits, and the
session keeps running. The printed reattach command is `jonggrang attach
--remote <machine> --session S`.

Errors name the cause, exit status 255 as with ssh:

| Cause | Message (start) |
|---|---|
| no daemon on the host | `the host did not answer: is its tunnel daemon running (`jonggrang tunnel up`)?` |
| relay unreachable (relay-only ticket) | `the relay is unreachable from this machine` |
| not paired, pairing expired | `the host refused this device: this device is not paired …` / `… pairing expired` |
| revoked or mode changed while connected | `this device was revoked on the host` / `this device's mode changed on the host` |
| mode too low (e.g. a shell for `control`) | `the host refused the command (this device's mode is too low for it): …` |
| not joined here | `"<machine>" is not a saved tunnel machine` |

Not yet over the tunnel: saved machines in `jonggrang machine`.

### Side channels over the tunnel

What an ssh attach carries beside the terminal works over the tunnel too,
for `control` and `full` devices:

| Side channel | How it travels |
|---|---|
| clipboard (OSC 52 writes, the clipboard policy) and pasted images | inside candi's protocol on the candi stream: nothing extra, same as over ssh |
| dropped files | exec requests the daemon answers itself, no shell: `jonggrang-drop dir` makes `$XDG_RUNTIME_DIR/jonggrang-drop-<uid>/` (else `/tmp/…`; 0700, a real dir owned by the user, files older than a day removed) and prints it; `jonggrang-drop put <path>` writes stdin to a new 0600 file directly in that dir (plain file names only, no overwrite, at most 50 MiB) |
| [local MCP](local-mcp.md) | `mcp-forward register\|unregister` as argv exec requests (the token on stdin), and the reverse socket as a fwd stream ([below](#fwd-streams)) |

`read-only` devices get none of these. Links a program on the host opens
come back to this machine's browser: see
[Opening links on this machine](remote.md#opening-links-on-this-machine).

#### fwd streams

What `ssh -O forward -R <host socket>:<local socket>` does, on a connection
with the fwd ALPN (`crates/jg-tunnel/src/fwd.rs`):

1. The attach opens a control stream and asks the host to listen on a unix
   socket (`{"listen": "<path>"}`).
2. The host listens only inside its local MCP runtime dir (the dir
   `mcp-forward register` uses, see [Local MCP](local-mcp.md#how-forwarding-works)),
   in a parent dir that is a real dir owned by the host's user with mode
   0700. A stale socket there is replaced (ssh's `StreamLocalBindUnlink`),
   any other file refused. The socket is made 0600.
3. For each client that connects, the host opens a stream back; the attach
   connects it to the local bridge socket. The host never learns what is
   on the other end: the token check, the tool allowlist and the confirm
   prompts stay in the local bridge.
4. When the control stream ends (the server is removed from the registry)
   or the connection closes (detach, lost network, revoke), the host
   removes the socket.

A daemon started without a local MCP runtime dir refuses unix-socket
forwards (`fwd streams are off on this host`); TCP forwards
([Port forwarding](#port-forwarding)) do not need it.

### Port forwarding

`jonggrang tunnel forward <machine>` forwards TCP ports over the fwd
stream, like `ssh -L/-R`, without mode `full` or an sshd:

```bash
jonggrang tunnel forward box -L 8080:127.0.0.1:3000      # laptop:8080 -> box's 127.0.0.1:3000
jonggrang tunnel forward box -R 9000:127.0.0.1:9000      # box's 127.0.0.1:9000 -> laptop:9000
jonggrang tunnel forward box -L 5432:db.lan:5432 -R 8081:localhost:8081
jonggrang tunnel forward box --open 5173                 # a free local port -> box's 5173, opened in the browser
```

- `-L [LADDR:]LPORT:RHOST:RPORT`: a port here (default address
  127.0.0.1) leads to `RHOST:RPORT` as the host reaches it.
  `-R [RADDR:]RPORT:LHOST:LPORT`: a port on the host (default 127.0.0.1)
  leads to `LHOST:LPORT` as this machine reaches it. IPv6 goes in brackets.
  Both repeat; `--open PORT` adds `-L 0:127.0.0.1:PORT` and opens
  `http://127.0.0.1:<local port>/` in this machine's browser.
- It runs in the foreground with a status line until Ctrl-C; run it in a
  pane to keep it going (there is no `--background`). When the connection
  drops (sleep, a network or relay change, the host daemon restarting) it
  reconnects with backoff (1 s up to 30 s): `-L` ports stay bound, `-R`
  listeners are asked for again. A policy refusal of a `-R`, a revoked
  device or a host too old for forwarding ends it.
- The host checks every stream against the device's mode at that moment
  ([Modes](#modes-in-practice)): `read-only` is refused; `control` may reach
  only the host's loopback (`127.0.0.1`, `::1`, names resolving there)
  unless the host allows more with `tunnel up --forward-allow
  10.0.0.0/8,db.lan:5432` (CIDRs, IPs or names, each with an optional
  `:PORT`; default none); `full` may reach anything. `-R` listens only on
  the host's loopback unless the host runs `tunnel up --forward-allow-bind`.
- The scope from `tunnel up --session/--project` does **not** apply to
  ports: a forward reaches whatever listens on the allowed targets.
- `tunnel log` records one `forward` event per forward a connection
  starts, and a `refuse` event per refused stream.

### File copy

`jonggrang tunnel cp [-r] [--force] <src> <dst>` copies like scp; one side
is `machine:path` (a path whose first `:` comes before any `/`; write a
local path with a colon as `./a:b`). A relative host path starts at the
host user's home; a target that is a dir receives the source by name.

```bash
jonggrang tunnel cp build.tar.gz box:~/proj/        # here -> host
jonggrang tunnel cp -r box:proj/out ./out           # host -> here
```

- Bytes stream in 64 KiB chunks (binary and large files are fine) with a
  progress line; mode bits are kept, not the owner; each file is written to
  a temp file and renamed into place; an existing target is refused unless
  `--force`; symlinks inside a `-r` copy are skipped with a warning.
- `control` devices reach only the projects the daemon serves (`tunnel up
  --project`, else every project `jonggrang projects` lists) and the drop
  dir, and never a protected file, by the same rules as the operator's
  `files_read`: env files, credentials, the tunnel dir, the bot store,
  `local-mcp.toml`, also through a symlink. `full` devices reach any path
  of the host's user; `read-only` devices nothing.
- `tunnel log` records `cp` events and refusals.

`--transport ssh` for a joined machine runs real ssh through the tunnel's
ssh stream ([below](#ssh-through-the-tunnel)): candi's normal ssh attach
when your ssh config routes the machine (`tunnel join --ssh-config`, checked
with `ssh -G`), else `ssh -o ProxyCommand='<jonggrang> tunnel connect
<machine> --ssh'` as candi's ssh program. Either way the device needs mode
`full` and an ssh login on the host.

The test `tunnel_attach_bridges_a_sandbox_session_over_iroh` runs the
daemon in-process (relays off), the built `jonggrang tunnel ssh-shim` as the
client, and a sandbox candi session (private session name, sandbox XDG
dirs) on the host side: unpaired refused, the version and session list
probes, a shell refused for `control`, the bridge starting the session,
detach leaving it running, and a revoked device refused.

## SSH through the tunnel

The ssh stream carries plain ssh to the host's sshd, so `ssh`, `scp`,
`rsync`, `git` over ssh and VS Code Remote-SSH work through the tunnel with
no open port or public address on the host. iroh only replaces the network
path: sshd still authenticates you as usual (your keys, `authorized_keys`).

- On the host the stream is on by default (`tunnel up --no-ssh` turns it
  off, `--ssh-port 2222` points it at another local port) and only devices
  with mode `full` may open it; others are refused with `the ssh stream
  needs mode full` (`tunnel mode <device> full` on the host raises it).
- On the client, `jonggrang tunnel connect <machine> --ssh` is the
  `ProxyCommand`. `tunnel join` prints the block for `~/.ssh/config`:

  ```
  Host buildbox
      ProxyCommand jonggrang tunnel connect buildbox --ssh
  ```

  then `ssh buildbox`, `scp f buildbox:`, `git clone buildbox:repo` work
  (add `User` or anything else in your own config).
- `tunnel join --ssh-config` writes that block to `~/.ssh/jonggrang.conf`,
  a file jonggrang owns (one block per machine, rewritten on each join;
  0600). It then offers, on a terminal only, to add one line,
  `Include jonggrang.conf`, at the top of `~/.ssh/config` (an Include
  before the first `Host` applies to every host). It never edits your
  config without that yes, writes nothing else into it, keeps the rest of
  it byte for byte, writes through a symlinked config, and asks nothing
  once the line is there. Without a terminal it prints the line to add.
  `--name` must then be a plain host name (letters, digits, `.`, `-`, `_`).

A refusal or an unreachable host ends `tunnel connect` with exit 255 and
the cause on stderr, which ssh shows as `kex_exchange_identification` or
`Connection closed by UNKNOWN` after it.

The tests `ssh_proxy_reaches_the_local_sshd_for_full_devices_only` and
`ssh_proxy_refused_when_the_host_has_ssh_off` (jg-tunnel, relays off) run
the proxy against a TCP echo server standing in for sshd;
`tunnel_ssh_*` (jg-cli) cover the config block and the Include handling.

## Lite devices

Devices that cannot run iroh (ESP32-class boards) reach the daemon over
the lite transport: plain TCP, or WebSocket on the same port, with a
`Noise_IK` handshake on the device's ed25519 key
([Client protocol: Lite transport](protocol.md#lite-transport-embedded-clients)).

```bash
# on the host
jonggrang tunnel up --lite                    # this machine's LAN/VPN addresses, port 7394
jonggrang tunnel up --lite 100.101.1.2:9000   # one address (e.g. a Tailscale IP)
jonggrang tunnel pair --lite --mode read-only # code, host id, addresses, QR code; then approve as usual
```

- **Off by default.** Bare `--lite` binds each of this machine's IPv4
  addresses on a LAN or VPN range (RFC 1918, 100.64/10, link-local),
  never `0.0.0.0`; with none it refuses and asks for an address. An
  explicit `0.0.0.0`, `::` or public address is accepted with a warning.
  `tunnel status` lists the lite addresses and each connection's
  transport (`iroh` or `lite`).
- **What a lite device may open:** the operator stream (JSON-RPC, in its
  mode) and pairing. No term, exec, ssh, candi or fwd streams.
- **Pairing:** `tunnel pair --lite` prints the one-time code, the host id
  and the addresses (TCP, or `ws://ADDRESS/jonggrang-lite/1`) to give the
  device, and a lite [pairing URI](protocol.md#pairing-uri) with its QR
  code (every address, one WebSocket URL); the device sends the usual pair request over lite and you
  approve it here or in candi. It needs a daemon started with `--lite`.
- **In the iroh pairing URI too:** while the daemon serves lite, plain
  `tunnel pair` adds up to two lite addresses (`addr`) to its iroh URI
  (and `--json` output carries `host_id` and `lite`), so an app without
  iroh, or one that cannot reach the host over iroh, pairs over lite and
  keeps both ([Pairing URI](protocol.md#pairing-uri)).
- **From the CLI:** `jonggrang tunnel connect <machine> --operator` dials
  a saved machine's lite addresses (a `lite` machine, or an iroh one's
  `lite` list when iroh is unreachable), over TCP or WebSocket. Other
  commands (`ssh-shim`, attach, ssh, fwd) need iroh.
- **Same rules as iroh:** the device allowlist, modes, expiry, pairing
  rate limits and `tunnel log` events (refusals are marked `lite:`);
  `revoke`, `mode` and expiry close live lite connections at once.
- **One identity:** a device's id is its ed25519 public key on both
  transports (the same lowercase hex in `devices.json`, `tunnel devices`
  and the log), so a key paired over iroh may connect over lite, and the
  other way round, without pairing again.

Security model of lite: it is for a LAN or a VPN you trust to route it.
There is no NAT traversal and no relay; anyone who can reach the port can
attempt a handshake, which proves the device key and the host key
(Noise_IK, ChaCha20-Poly1305 records), so they can still do nothing
without being paired. There is no TLS: on WebSocket, Noise is the only
encryption, so a browser page served over https cannot use `ws://`. The
Hello can be replayed (as in any IK handshake) but a replay cannot finish
the handshake; the host acts only on the first data record and drops a
Hello whose ephemeral key it saw in the last 10 minutes.

## Security model

- **Who can connect.** Only devices on the host's allowlist
  (`tunnel/devices.json`), identified by their ed25519 key (the iroh
  endpoint id). There are no passwords and no accounts. A key not on the
  list may open only the `pair` stream, and pairing needs a one-time code
  and a yes from someone at the host ([Pairing](#pairing-in-practice)).
- **What they can do.** The device's mode, checked at the QUIC handshake
  (one ALPN per stream kind) and again per exec request
  ([Modes](#modes-in-practice)). `control` cannot run a shell: exec is
  limited to plain `jonggrang runtime|candi|mcp-forward|status|--version`
  argv. `full` is a shell as the daemon's user, and the ssh stream (sshd
  still asks for your ssh login on top).
- **Agents.** `tunnel up`, `down`, `pair`, `join`, `revoke` and `mode`
  refuse to run when `$JG_AGENT` is set, and the `tunnel/` dir is a
  [credential store](guards.md#credential-stores) agents cannot read: an
  agent cannot open the host or pair a device. `status`, `devices`,
  `machines` and `log` only read.
- **The wire.** QUIC with TLS 1.3 end to end between the two keys; a relay
  forwards ciphertext and learns endpoint ids, IP addresses and timing,
  nothing else ([Relays](#relays)).
- **Keys at rest.** `host.key` and `device.key` are `0600` in a `0700` dir;
  the loader refuses a key file group or others can read. Anyone who copies
  `device.key` is that device: revoke it on the host if a laptop is lost.
- **Cutting off.** `revoke`, `mode` and an expired pairing (`pair --expires
  30d`) close the device's live connections at once. `tunnel log` keeps the
  pair, connect, refuse, revoke and mode events.
- **Not covered.** A `full` device is as powerful as an ssh login without
  the password; give it only to your own machines, and know that its
  shell and ssh stream ignore the tunnel's scope. Without `--session` /
  `--project` a `control` device may attach to every candi session of the
  host's user; with them, only to the shared sessions
  ([Scope](#scope-sessions-and-projects)). The scope is per daemon, not
  per device.

## Relays

Default: n0's public relays, so the tunnel works behind NAT with no setup;
relays see only encrypted traffic, endpoint ids and timing, and most
connections move to a direct path after hole punching. Pkarr address
lookup through n0's DNS is on with the default relays, so a bare node id is
enough to dial.

- `tunnel up --relay https://relay.example.com` (repeatable) uses your own
  [iroh-relay](https://github.com/n0-computer/iroh/tree/main/iroh-relay)
  servers instead, and turns off n0's DNS lookup, so a self-hosted setup
  does not talk to n0 at all: the ticket carries the relay URL. Run
  `iroh-relay` (from the iroh repository, `cargo install iroh-relay`) on a
  server with a public name and TLS; both ends must reach it over HTTPS.
  A service keeps the flags: `tunnel up --service --relay URL`.
- `tunnel up --no-relay` allows direct connections only: same LAN, VPN, or
  a reachable address. The ticket then lists the host's direct addresses
  (the e2e scenario runs this way on one machine). Since a saved ticket
  is all such a client knows, the daemon keeps its UDP port across
  restarts: it saves the ports it bound in `ports.json` and binds them
  again on the next start (retrying for 2 seconds while a stopped daemon
  lets go). When another program took the port it binds a new one, prints
  a warning and logs a `port` event; such clients then need a fresh ticket.
  `tunnel up --port PORT` pins the port instead (also kept by
  `--service`), and fails when it is taken, which suits a firewall rule.
- `tunnel status` shows the relay in use (`off` with `--no-relay`).

Pair again (a new ticket) after changing relays: an old ticket names the
old relay.

## Finding the host on the LAN (mDNS)

A saved ticket names the host's addresses as they were at pairing. When the
host's LAN address has changed since (DHCP, another Wi-Fi) and there is no
internet for n0's DNS lookup or the relays, the endpoint id alone has to be
enough. Local network discovery covers that: iroh's mDNS-like `irohv1`
service ([iroh-mdns-address-lookup](https://docs.rs/iroh-mdns-address-lookup),
UDP multicast on the local network) is **on by default** on both ends.

- **The host** (`tunnel up`, also as a service) announces its endpoint id
  and its current addresses (LAN addresses, and the home relay URL when
  relays are on) to the local network.
- **Clients** (`tunnel join`, `tunnel connect`, the `ssh-shim` behind
  `attach --remote`, local MCP's link, and the [Rust SDK](sdk.md#local-network-discovery-mdns))
  only listen: they announce nothing and look the host up by its id, next
  to the ticket's addresses, the relays and DNS.
- It works with `--no-relay` (it is the main LAN aid there) and with a
  self-hosted `--relay`; it is independent of n0's DNS lookup.
- **What it exposes.** Anyone on the same LAN can see that a jonggrang host
  with this endpoint id is at these addresses. That is all: connecting
  still needs a paired device key ([Security model](#security-model)), and
  the connection is the same QUIC with TLS 1.3 between the two keys.
- **Networks that block multicast** (many guest and corporate Wi-Fis,
  containers, some VPNs) just fall back to the ticket's addresses, the
  relays and DNS. `tunnel status` says `mdns: unavailable (…)` when the
  host could not open a multicast socket at all.
- **Turning it off.** `tunnel up --no-mdns` (kept in the service unit with
  `--service`) stops the host from announcing itself: use it on public
  Wi-Fi or any network you do not trust. On a client, `--no-mdns` on
  `tunnel join` and `tunnel connect`, or `JONGGRANG_NO_MDNS=1` in the
  environment for every client endpoint (attach, ssh-shim, local MCP)
  turns the lookup off.

## Troubleshooting

| Symptom | Cause and fix |
|---|---|
| `the host did not answer: is its tunnel daemon running` | start it on the host (`tunnel up`, or `tunnel up --service`); `tunnel status` there says whether it runs |
| `the relay is unreachable from this machine` | the ticket has only a relay and this machine cannot reach it: check the network or the self-hosted relay; with `--no-relay` both ends need a direct path |
| `pairing refused: …` | wrong or expired code (10 minutes, one use), denied or nobody answered at the host (`tunnel pair` must run in a terminal, or a candi client must be attached), or too many attempts: run `tunnel pair` again |
| `the host refused this device: this device is not paired` | it was revoked or never paired on this host (or the host's `host.key` changed): pair again |
| `the host refused the command (this device's mode is too low …)` | a shell or ssh needs mode `full`: `tunnel mode <device> full` on the host |
| `the ssh stream needs mode full` / `the ssh stream is off on this host` | raise the mode, or restart the daemon without `--no-ssh` |
| `"<machine>" is not a saved tunnel machine` | `tunnel machines` lists the joined names; join first, or use `--transport ssh` for an ssh host |
| the attach ends with `this device's mode changed` / `was revoked` | the host changed or removed the device; reattach (mode change) or pair again (revoke) |
| `tunnel up --service` stops at logout (Linux) | enable lingering: `loginctl enable-linger $USER` |
| a paired laptop cannot find the host after its IP changed, no internet | both must be on the same LAN with multicast allowed and mDNS on (`tunnel status`: `mdns: on`; no `--no-mdns`, no `JONGGRANG_NO_MDNS`); otherwise pair again for a fresh ticket ([mDNS](#finding-the-host-on-the-lan-mdns)) |
| `the host did not answer` from a device joined with `--no-relay` and no mDNS, after the host daemon restarted | the daemon could not bind its saved UDP port (`tunnel log` on the host shows a `port` event: another program took it) and the ticket names the old one: free the port and restart the daemon, pin one with `tunnel up --port PORT`, or pair again for a fresh ticket |
| `fwd streams are off on this host` | the host has no local MCP runtime dir (`XDG_RUNTIME_DIR` unset and no `~/.local/state`); local MCP is not forwarded, the attach still works |

`tunnel log` on the host shows each refusal with its reason; `tunnel
status` lists the connected devices.

## Testing

`jonggrang e2e run tunnel` ([e2e/37-tunnel.yaml](../e2e/37-tunnel.yaml),
about 10 s) runs the whole flow on one machine, relays off, both sides in
the sandbox: `tunnel up` with a TCP echo server standing in for sshd,
`pair` in a pty with the approval typed at its terminal, `join`, the
session driven through `ssh-shim` as a `control` device (workspace create,
pane run, pane read), a shell and the ssh stream refused for `control`,
`attach --remote` over iroh in a private tmux with a local MCP server
called from the host through the fwd stream, a mode change closing that
attach, `full` reaching the stand-in sshd, `read-only` refused, revoke
closing a live attach, and `tunnel down` leaving no daemon or control
socket while `~/.ssh` and the real `~/.config/jonggrang/tunnel` stay
untouched. Unit and integration tests in `crates/jg-tunnel` and
`crates/jg-cli/src/tunnel/` cover the pieces (named in the sections above).
`daemon::tests::a_paired_device_finds_the_host_by_id_alone_over_mdns`
dials a paired host by endpoint id only (no relay, no DNS, no addresses):
it fails without mDNS and connects with it. It first probes multicast and
skips with a message where it does not work (CI containers, some
sandboxes); run it in a container to see it pass there.

## Design

The rest of this page is the design and its notes: how the streams work,
the ssh mapping, the crate, binary size, and what comes next.

## The idea

One daemon on the host, `jonggrang tunnel`, owns an
[iroh](https://github.com/n0-computer/iroh) endpoint: QUIC between two
public keys, with hole punching and a relay fallback, encrypted end to end
(relays forward ciphertext only). A laptop dials the host by its endpoint id
(an ed25519 public key) and opens streams of several kinds over that one
connection:

| Kind | ALPN | What it carries |
|---|---|---|
| candi | `jonggrang/candi/1` | candi attach traffic, the protocol candi speaks over `ssh … <remote command>` stdio today |
| exec | `jonggrang/exec/1` | run a command as the daemon's user: stdin, stdout, stderr and the exit status |
| fwd | `jonggrang/fwd/1` | a forwarded unix socket or port (the `-R` reverse forwards [local MCP](local-mcp.md) uses) |
| ssh | `jonggrang/ssh/1` | raw bytes to the host's `localhost:22`, for `ssh -o ProxyCommand=…` (mode `full`; `up --no-ssh` turns it off) |
| pair | `jonggrang/pair/1` | a new device asks to be paired (see [Pairing](#pairing-and-auth)) |
| operator | `jonggrang/operator/1` | the [operator MCP](operator-mcp.md) as JSON-RPC lines, one server per stream in the device's mode ([Client protocol](protocol.md)) |
| term | `jonggrang/term/1` | `jonggrang attach` in a pty, with resize and exit frames (control or full; [Client protocol](protocol.md)) |

Each kind is its own ALPN, so the host refuses a kind a device may not use at
the QUIC handshake, before any byte of it is read. Every stream starts with
the 4-byte header `JGT\x01` written by the side that opened it: a QUIC peer
only sees a new stream once bytes arrive on it, and the header makes
`accept` return even when the opener waits for the other side to speak first.

## The crate: `crates/jg-tunnel`

| Module | What | Depends on iroh |
|---|---|---|
| `proto` | `StreamKind` (name, ALPN), `STREAM_HEADER` | no |
| `keys` | load or create the ed25519 key file (hex, `0600`, its dir `0700`; refuses a file others can read) | no |
| crate root | `Tunnel` (an iroh `Endpoint`): `bind(key, Config)`, `open(addr, kind)`, `open_on(conn, kind)`, `accept()`, `accept_on(conn, kind)`, `ticket()`; `Relay` (`Default` / `Custom(urls)` / `Disabled`); `Ticket` | yes |

A ticket is what a client needs to dial: the endpoint id plus a relay URL
and/or direct addresses. Text form: `jgt1` followed by lowercase base32 of
iroh's `EndpointAddr` as JSON. With `Config::address_lookup` on, the endpoint
also publishes its addresses through n0's DNS (pkarr), so a bare endpoint id
is enough to dial.

The protocol layer (`proto`, `keys`, and later the pairing messages and the
exec/fwd framing) stays separate from the iroh transport, so a lightweight
transport for embedded clients can carry the same streams (see
[Embedded clients](#embedded-clients)).

The test `two_endpoints_pipe_bytes_both_ways` runs two endpoints in one
process with relays and address lookup off (direct `127.0.0.1` addresses),
pipes bytes both ways over two streams on one connection, and checks that a
kind the host does not accept fails at the handshake on both sides.

### iroh version

`iroh = "1.7"` (1.7.0, the latest on crates.io when written; MIT OR
Apache-2.0, MSRV 1.91, our toolchain is 1.100). iroh is past 1.0, so the
API is semver-stable; it changed a lot before 1.0 (`NodeId` → `EndpointId`,
`NodeAddr` → `EndpointAddr`, discovery → `address_lookup`, quinn → n0's
fork `noq`), so examples from 0.x blog posts do not compile. Its default TLS
backend is ring (`tls-ring-ml-kem`), no aws-lc/cmake build step. Endpoints
are built from presets: `presets::N0` (n0 relays plus pkarr/DNS address
lookup) or `presets::Minimal` (crypto only; we add the relay mode).

### Gotchas found

- `RecvStream::read_to_end(limit)` and `write_all` are inherent methods and
  shadow the tokio `AsyncReadExt`/`AsyncWriteExt` ones of the same name.
- A connection on an ALPN the host does not list waits in the accept queue
  until the host calls `accept()`; only then is it refused. A host must keep
  an accept loop running or clients hang until the 30 s handshake timeout.

## Binary size and build time

Measured on Linux x86_64, toolchain 1.100.1, `cargo build --release -p
jg-cli` with jg-tunnel linked and called from `main` (so nothing is
dead-stripped):

| Build | `jonggrang` size | stripped | clean release build (32 cores) |
|---|---|---|---|
| before (v0.43.0) | 54.2 MB | 42.6 MB | 176 s |
| with jg-tunnel, iroh default features | 73.8 MB (+19.6) | 56.5 MB (+13.9, +33 %) | 186 s (+10 s) |
| with jg-tunnel, `default-features = false, features = ["tls-ring"]` | 71.4 MB | 54.9 MB (+12.3) | — |

The build time barely moves because iroh's tree compiles in parallel with
candi; on fewer cores expect more. The lean feature set (no metrics,
portmapper, post-quantum key exchange) saves only 1.6 MB and loses UPnP/
NAT-PMP port mapping, which helps direct connections, so jg-tunnel keeps
iroh's defaults.

+14 MB stripped is a large share of the binary. Proposal: link jg-tunnel
into jg-cli behind a cargo feature `tunnel`, on by default (release builds
and `cargo install` get it), so `cargo build -p jg-cli --no-default-features`
stays small for development and for anyone who does not want it. The
release workflow builds with default features and needs no change.

## How remote attach uses ssh today

Every ssh feature the remote code uses, and what a tunnel needs for it:

| Where | ssh use | Tunnel mapping |
|---|---|---|
| `candi/src/remote/attach.rs` `bridge_connection` | `ssh -C [-F cfg] [-S ctl -o ControlMaster=auto -o ControlPersist=600] -o ForwardAgent=no -o ForwardX11=no [noninteractive -o …] -T host <remote command>`, stdio piped: the attach bridge | exec stream (or candi stream) |
| attach.rs `sh_output` | `ssh … -T host '/bin/sh -s'` with a script on stdin | exec |
| attach.rs `framed_user_shell_output` | `ssh … -T host -n <command>` (probe, paths, version) | exec, stdin closed |
| attach.rs `authentication_command_with_config` | `ssh -o BatchMode=no -o StrictHostKeyChecking=yes -o NumberOfPasswordPrompts=3 -T host exit` with `SSH_ASKPASS_REQUIRE=never`: the interactive login before the bridge | no-op: the device key is the login |
| attach.rs `prepare_shared_transport` | `ssh -G host` (read `controlpath`), `ssh -S ctl -o ControlMaster=no -o ProxyCommand=false -T host exit` (mux probe), `ssh -S ctl -O stop host` | `-G`: print a fixed config; probe: exec `exit`; `-O stop`: no-op |
| attach.rs `apply_noninteractive_ssh_options` | `-o BatchMode=yes NumberOfPasswordPrompts=0 StrictHostKeyChecking=yes ConnectTimeout=10 ConnectionAttempts=1 ServerAliveInterval=15 ServerAliveCountMax=4` | accepted and ignored (QUIC keep-alive and idle timeout instead) |
| attach.rs `write_managed_ssh_config` | a generated `-F` config that `Include`s `~/.ssh/config` | ignored |
| attach.rs `scp_command` / `copy_windows_file` | `scp -C -F cfg -o ControlPath=… src host:path` (Windows install only) | out of scope: Windows hosts keep ssh |
| attach.rs `upload_file` (and `drop_upload.rs`, through `RemoteSsh`) | `ssh … -T host "umask 077 && cat > '<path>'"` with the file on stdin | exec; built for drops as `jonggrang-drop dir\|put <path>` (`TunnelDropUploader`) |
| `crates/jg-cli/src/remote/localmcp.rs` `Ssh::master_args` | `ssh -f -N -M -S ctl -o ControlPersist=no -o StreamLocalBindUnlink=yes -o ExitOnForwardFailure=yes -o ForwardAgent=no -o ForwardX11=no host`: the master | built: the attach's own in-process iroh link (`localmcp::Tunnel`), no shim |
| localmcp.rs `run_args` | `ssh -S ctl -o ControlMaster=no -o BatchMode=yes -T host <script>` (token on stdin) | exec on the master's connection |
| localmcp.rs `control_args` | `ssh -S ctl -O forward -R <remote sock>:<local sock> host`, `-O cancel -R …`, `-O exit` | fwd: the host listens on the remote unix socket (unlinking a stale one) and opens a fwd stream per accepted client back to the laptop, which connects it to the local socket |

All of it is `Command::new("ssh")` (and one `Command::new("scp")`), never a
configurable program.

## The ssh-compatible shim

`jonggrang tunnel ssh-shim` (step 3, `crates/jg-tunnel/src/client.rs`) is an
ssh-compatible program that accepts exactly the argv subset above and maps
it to iroh streams:

- `[-C] [-F f] [-S ctl] [-o K=V]… [-T] [-n] host command…`: an exec
  stream; stdin (none with `-n`), stdout, stderr and the exit status
  relayed, exit code 255 for a transport failure or refusal, like ssh.
  `host` is a saved tunnel machine (name, host id or a unique prefix of 6+
  characters, or a ticket), not a DNS name. The words after `host` are
  joined with spaces as ssh does. A command that is plain words with
  quoting only and starts with `jonggrang` or `<path>/jonggrang`
  (optionally after `exec`) is sent as argv `["jonggrang", …]`; anything
  else (operators, `$`, globs, newlines, another program) as `sh -c`,
  which only a `full` device may run. No command: refused (no interactive
  shells).
- `-G host`: prints `hostname <host>` and, with `-S ctl`, `controlpath
  <ctl>`. `-O check|exit|stop`: no-op, exit 0 (there is no control master).
- `-o` options in the list above are accepted and ignored; any other flag
  (and `-O forward|cancel`) is refused with a clear error, so a new ssh use
  in candi shows up in tests instead of being silently dropped.
- `jonggrang-drop dir` and `jonggrang-drop put <path>` (exactly these
  words) become the daemon's drop requests, so candi's drop upload needs
  no shell on the host.
- Local MCP does not go through the shim: `attach --remote` opens its own
  iroh link in-process (exec and fwd streams) instead of an ssh master
  (`-f -N -M -S ctl`, `-O forward|cancel -R`), which the shim does not
  emulate.

Hook point (built): `candi::set_remote_tunnel_program(argv)` sets the
ssh-compatible program for the process. With it set, candi's remote attach
(`candi/src/remote/attach/tunnel.rs`) runs that program instead of `ssh`
for the session list, the version check and the bridge, and skips the
ssh-only setup (managed ssh config, control master, login check, platform
detection, binary discovery and seeding), because the discovery scripts
need a shell that a `control` device may not run and the host already runs
jonggrang. The alternative of putting a fake `ssh` first on `PATH` would
also hit the user's own ssh use and is rejected.

The shim keeps step 2 small, but it carries ssh's quirks (shell quoting of
the remote command, `-T`). Once the tunnel works, the candi stream can
replace the exec bridge for attach itself.

## Pairing and auth

- **Device keys.** Every client device has its own ed25519 key (the iroh
  endpoint key). The host authorizes endpoint ids, never passwords.
- **Allowlist.** `tunnel/devices.json` on the host: endpoint id, label,
  mode, added and expiry time. The daemon re-reads it on change; a peer not
  on it can open only the `pair` kind.
- **Pairing.** `jonggrang tunnel pair` on the host prints a ticket plus a
  short one-time code (expires in 10 minutes). The device dials with the
  ticket, opens a `pair` stream and sends the code, its label and the mode
  it asks for. The host shows the request (CLI prompt, candi toast) and the
  user approves it; only then is the device added. No code, wrong code or no
  approval: refused, and too many tries close pairing.
- **Modes.** The same words as the [operator MCP](operator-mcp.md#modes):
  `read-only` (candi stream with input dropped, no exec, no fwd), `control`
  (candi with input, exec of jonggrang commands only, fwd for local MCP),
  `full` (every kind, any exec, `ssh` if enabled). The host checks the mode
  per stream kind at the ALPN and again per exec request.
- **Revoke and expiry.** `jonggrang tunnel devices` lists, `revoke <id>`
  removes and closes that device's open connections; an optional
  `--expires 30d` on pairing.
- **Key files.** A `tunnel/` dir in the jonggrang config dir
  (`~/.config/jonggrang/tunnel/`, `0700`): `host.key` (the daemon's key),
  `device.key` (this machine as a client), `devices.json`, `machines.json`
  (saved hosts and their tickets); files `0600`. The key loader refuses a
  key file group or others can read.

## Browser client (wasm)

iroh builds for `wasm32-unknown-unknown` (the `wasm_browser` cfg in its
build script). In the browser there are no UDP sockets, so:

- **Relay only.** The IP transports are compiled out; every byte goes
  through a relay. No hole punching, so a browser session is as fast as its
  relay.
- **Relay protocol: WebSocket.** The relay protocol runs over a WebSocket
  (the `Sec-WebSocket-Protocol` header names `iroh-relay-v1|v2|v3`); the
  browser opens it with the WebSocket API. Auth tokens go in a `token` query
  parameter because browsers cannot set headers. A self-hosted relay needs
  TLS on a name the browser trusts.
- **Address lookup.** Pkarr works over HTTPS; the DNS lookup is compiled out.
  A browser client dials with a ticket.
- **Keys.** The device key would live in browser storage (IndexedDB), so a
  browser device should be paired as `read-only` or `control` by default,
  with a short expiry.

The QUIC session is still end to end between the browser and the host
daemon: the relay does not terminate it. This needs a check, in a later step, with a
real wasm build (bundle size, crypto provider in wasm).

## Embedded clients

Status: both paths exist now. Small chips use lite through the
[C SDK](sdk.md#c-sdk-esp32-and-posix) or
[`jonggrang-sdk-core`](sdk.md#core-crate-no_std). ESP32s with enough RAM
(the C6 and the S3, on std ESP-IDF; not the C3, which has no
atomics) run iroh itself through
[`sdk/esp32-iroh`](../sdk/esp32-iroh), since `jonggrang-sdk` no longer needs
ring (`tls-rustcrypto`, [SDKs: platforms](sdk.md#platforms)). The analysis
below is the original design note; its view that iroh is not viable on
ESP-IDF turned out to be too pessimistic.

Goal: a client SDK for ESP32-class devices. iroh cannot run there: it needs
`std`, tokio and rustls with ring, it has no `no_std` support, and its
working set (QUIC state, the relay actor, net-report, buffers) is in the
megabytes, against 320-520 KB of SRAM on an ESP32 (8 MB PSRAM on some
boards). ESP-IDF offers a `std` Rust target, but tokio's networking and
iroh's UDP/netlink code are not supported there; treat it as not viable.

Plan: a lightweight transport that carries the same `proto` layer:

- plain TCP or WebSocket (through a relay-like rendezvous on the host or a
  server the host also dials) with a Noise handshake (`Noise_IK` or
  `Noise_XX` on the same ed25519 device keys, converted to X25519) or TLS 1.3
  with raw public keys;
- one stream at a time or a tiny mux (stream id + length frames), each
  stream opened with the kind's ALPN string as its first frame followed by
  `STREAM_HEADER`;
- the same pairing messages and allowlist; such devices would mostly get
  `read-only`.

Step 1 is done: `jonggrang-sdk-core` (`no_std`) carries the protocol
types and the lite handshake, `Noise_IK_25519_ChaChaPoly_SHA256` over plain
TCP on the LAN or a VPN, no relay ([Lite transport](protocol.md#lite-transport-embedded-clients),
[SDKs: core crate](sdk.md#core-crate-no_std)). Step 2 is done: the daemon
serves lite on TCP and WebSocket with `tunnel up --lite`
([Lite devices](#lite-devices)). Step 3 is done: the C SDK, then the
TypeScript and Python SDKs over the same lite transport ([SDKs](sdk.md)).

A rough budget for the device side: Noise with ChaCha20-Poly1305 plus a TLS
WebSocket client fits in tens of KB of RAM. The host-side listener is its
own tokio TCP listener (`jg-tunnel/src/lite.rs`) beside the iroh endpoint;
iroh 1.7's `unstable-custom-transports` was not used, being unstable.

## Plan

| Step | What |
|---|---|
| 1 | research, `crates/jg-tunnel` prototype, this page (done) |
| 2 | the daemon (`tunnel up` / `down` / `status`, `--service`) with the host key, allowlist and accept loop; exec, candi and ssh streams; pairing (`tunnel pair` / `join`, approval on the host, `devices`, `revoke`, `mode`, expiry, `machines`, `log`) and the modes (done) |
| 3 | merged into step 2 |
| 4 | `jonggrang tunnel ssh-shim`, the ssh-program hook in candi, `attach --remote` over iroh with `--transport` (done, as task step 3); the ssh stream as a ProxyCommand (`tunnel connect --ssh`), the ssh config block from `tunnel join` and `attach --transport ssh` through it (done, as task step 4) |
| 5 | fwd streams for local MCP (the in-process link in `localmcp.rs`), file drops over the tunnel (done) |
| 6 | the e2e scenario `tunnel`, this page as the user page, [Relays](#relays) with a self-hosted iroh-relay (done) |
| later | tunnel machines in `jonggrang machine` (`machine add --tunnel <ticket>`); a read-only candi attach for `read-only` devices; the browser client over iroh in wasm (relay only, see above; browsers already reach the host over lite WebSocket with the [TypeScript SDK](sdk.md#typescript-sdk)) and a phone path; a `tunnel` cargo feature ([Binary size](#binary-size-and-build-time)) |
