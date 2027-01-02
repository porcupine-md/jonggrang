# Tunnel: remote access without sshd

`jonggrang tunnel` lets your laptop reach the teams on another machine, the
host, when the host has no sshd, no open port and no public address. It
runs over [iroh](https://github.com/n0-computer/iroh): QUIC between two
public keys, with hole punching and a relay fallback that sees only
ciphertext. Through it you can attach to the host's sessions
([Attach](#attach-over-the-tunnel)) with dropped files, pasted images, the
clipboard and local MCP ([Side channels](#side-channels-over-the-tunnel));
forward ports and copy files; drive the host from an MCP client; and use
plain `ssh`, `scp`, `rsync` and `git` ([SSH](#ssh-through-the-tunnel)).
Plain SSH attach ([Remote teams](remote.md)) works as before.

![A paired device drives the host over iroh. On the device you run attach --remote, ssh, tunnel forward, tunnel cp or tunnel connect --operator; the connection is QUIC between two keys, direct after hole punching or mDNS, else through a relay that sees only ciphertext. On the host the tunnel daemon checks the device's key and mode in devices.json and serves streams by mode. Lite devices reach the operator stream over TCP or WebSocket on the LAN or a VPN. The host cannot drive the device over this pairing.](img/tunnel-overview.svg)

Control is **one way**: a device you pair can drive the host, not the other
way round. For the host to drive the device, pair a second time in the
other direction. For two-way links between jonggrang servers (messages and
delegated tasks), which ride this daemon, see [Peers](peers.md). To drive
another server's teams from an MCP client, see
[Operator MCP: over the tunnel](operator-mcp.md#over-the-tunnel-another-server).

### Limits

<a id="plan"></a>

- Tunnel machines are not part of `jonggrang machine`: hosts you join are
  saved in the tunnel's own `machines.json` and used by `attach --remote`,
  `tunnel connect`, `forward` and `cp`.
- There is no read-only attach: a `read-only` device gets only the
  operator stream's read tools.
- Browsers cannot dial iroh; they pair from the QR code and connect over
  the lite transport ([Browser and embedded clients](#browser-and-embedded-clients)).
  Native phone apps built on the Rust SDK use iroh
  ([SDK: Mobile](sdk.md#mobile-android-and-ios)).

Design background and possible future work are in the
[design note](design/tunnel.md#roadmap).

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
MCP, drops, port forwarding and file copy within limits, but no shell and
no ssh. `tunnel pair --mode full` (or later `tunnel mode laptop full`)
adds those; `read-only` gets only the operator stream's read tools
([Modes](#modes-in-practice)).

Only a human opens the host or pairs a device: `up`, `down`, `pair`,
`join`, `revoke` and `mode` refuse to run for an agent (`$JG_AGENT` set).

### As a user service

`tunnel up --service` writes and starts a systemd user unit
`jonggrang-tunnel.service` on Linux; when loginctl lingering is off it
prints a hint (`loginctl enable-linger $USER`), since otherwise the daemon
stops at logout. On macOS it installs a launchd agent
`dev.jonggrang.tunnel`. The unit keeps the flags you give `up` (relays,
scope, ports, `--no-mdns` …). `tunnel down --service` stops and removes it.

## Pairing and devices

### Pairing in practice

`tunnel pair` prints the ticket (or, with `--lite`, the host id and
addresses), the code, and both again as one
[pairing URI](protocol.md#pairing-uri)
(`jonggrang://pair?v=1&ticket=…&code=ABCD-EFGH&…`). On a terminal it also
draws that URI as a QR code in Unicode half blocks, dark on a light frame
so a phone camera reads it on a dark theme too. A phone app scans it and
pairs without typing (the SDKs parse it: [SDKs](sdk.md#pairing-from-a-qr-code)).
On the other machine, `tunnel join <ticket>` pairs and saves the host under
`--name` (default: the start of its node id); it asks for the code when
`--code` is missing.

- `--no-qr` hides the QR code; it is never drawn with `--json` or when
  stdout is not a terminal. The URI is always printed (`uri` in `--json`).
  `pair --json` prints JSON lines: the offer (ticket, code and `uri`, never
  QR art) first, then the result once the device has paired or was
  refused.
- The QR code needs about 73 columns for an iroh URI (about 420 bytes:
  QR version 13 at low error correction; medium from 85 columns up) and
  about 65 for a lite one. In a narrower terminal `pair` says so and shows
  only the URI.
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

### Managing devices

- `tunnel devices` lists the devices paired with this host (name, mode,
  expiry, connected); `tunnel machines` lists the hosts this machine
  joined.
- `tunnel mode <device> <mode>` changes a device's mode; `tunnel revoke
  <device>` removes it. A device is named by its id, a unique id prefix of
  6+ characters, or its name.
- Revoking a device, changing its mode or its expiry passing closes its
  live connections at once. QUIC close codes: 1 refused, 2 revoked, 3 mode
  changed, 4 host shutdown.
- `tunnel log [-n N]` shows the newest N events (default 50): pair,
  connect, refuse (with the reason), revoke, mode, forward, cp, port.

### Modes in practice

| Mode | candi | exec | ssh | fwd | port forwarding | file copy | operator | term |
|---|---|---|---|---|---|---|---|---|
| `read-only` | refused (candi has no read-only attach yet) | refused | refused | refused | refused | refused | read tools only | refused |
| `control` | yes | only `jonggrang runtime\|candi\|mcp-forward\|status\|--version` (argv form), and file drops | refused | yes (local MCP's reverse socket) | `-L` to the host's loopback, plus `--forward-allow` targets; `-R` on the host's loopback (any address with `--forward-allow-bind`) | the shared projects and the drop dir, protected files refused | yes, risky tools confirmed in candi | yes |
| `full` | yes | any command, argv or shell | yes, unless the daemon was started with `up --no-ssh` | yes (local MCP's reverse socket) | `-L` anywhere; `-R` as `control` | any path of the host's user | yes | yes |

The kind is checked when the stream opens, and each exec request again.
The columns are the stream kinds in [The wire](#the-wire).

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
- `--project P`: operator streams see only these projects (default:
  `operator.projects` in the global team file, else every project), and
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
- Port forwarding is not bound by the scope either
  ([Port forwarding](#port-forwarding)).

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

`attach --remote <machine>` uses the tunnel when `<machine>` is a saved
tunnel machine (name, host id or ticket in `machines.json`), else ssh;
`--transport ssh|iroh` overrides. Over the tunnel:

- the session picker lists the host's sessions (within the daemon's
  [scope](#scope-sessions-and-projects));
- the client checks the host's jonggrang version and reports a mismatch
  with this binary (update jonggrang on the host). Nothing is installed or
  copied to the host: its tunnel daemon is jonggrang itself;
- attaching starts the session's server on the host when it is stopped.

A `control` device can attach: every request is a plain `jonggrang
runtime …` command, no shell. Signals and detach behave as over ssh: the
client restores the terminal, the connection closes, and the session keeps
running on the host. The printed reattach command is `jonggrang attach
--remote <machine> --session S`. (How candi's ssh calls map onto the
tunnel, through `jonggrang tunnel ssh-shim`, is in the
[design note](design/tunnel.md#the-ssh-compatible-shim).)

`--transport ssh` for a joined machine runs real ssh through the tunnel's
ssh stream ([SSH through the tunnel](#ssh-through-the-tunnel)): candi's
normal ssh attach when your ssh config routes the machine (`tunnel join
--ssh-config`, checked with `ssh -G`), else `ssh -o
ProxyCommand='<jonggrang> tunnel connect <machine> --ssh'` as candi's ssh
program. Either way the device needs mode `full` and an ssh login on the
host.

Errors name the cause, exit status 255 as with ssh:

| Cause | Message (start) |
|---|---|
| no daemon on the host | `the host did not answer: is its tunnel daemon running (`jonggrang tunnel up`)?` |
| relay unreachable (relay-only ticket) | `the relay is unreachable from this machine` |
| not paired, pairing expired | `the host refused this device: this device is not paired …` / `… pairing expired` |
| revoked or mode changed while connected | `this device was revoked on the host` / `this device's mode changed on the host` |
| mode too low (e.g. a shell for `control`) | `the host refused the command (this device's mode is too low for it): …` |
| not joined here | `"<machine>" is not a saved tunnel machine` |

### Side channels over the tunnel

What an ssh attach carries beside the terminal works over the tunnel too,
for `control` and `full` devices:

| Side channel | How it travels |
|---|---|
| clipboard (OSC 52 writes, the clipboard policy) and pasted images | inside candi's protocol on the candi stream: nothing extra, same as over ssh |
| dropped files | requests the daemon answers itself, no shell: `jonggrang-drop dir` makes `$XDG_RUNTIME_DIR/jonggrang-drop-<uid>/` (else `/tmp/…`; 0700, a real dir owned by the user, files older than a day removed) and prints it; `jonggrang-drop put <path>` writes stdin to a new 0600 file directly in that dir (plain file names only, no overwrite, at most 50 MiB) |
| [local MCP](local-mcp.md) | `mcp-forward register\|unregister` as argv exec requests (the token on stdin), and the reverse socket as a fwd stream ([below](#fwd-streams)) |

`read-only` devices get none of these. Links a program on the host opens
come back to this machine's browser: see
[Opening links on this machine](remote.md#opening-links-on-this-machine).

#### fwd streams

Local MCP needs the host to reach a socket on your laptop, what `ssh -O
forward -R <host socket>:<local socket>` does over ssh. Over the tunnel:

1. The attach opens a control stream and asks the host to listen on a unix
   socket.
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

## Driving the host from an MCP client

`jonggrang tunnel connect <machine> --operator` pipes stdin and stdout to
the host's operator server: MCP JSON-RPC in this device's mode, so any MCP
client (or a jonggrang agent) on this machine can drive the host's teams.
It works in every mode (`read-only` gets read tools only) and falls back to
the host's lite addresses when iroh is unreachable
([Lite devices](#lite-devices)). Set-up, modes and confirms:
[Operator MCP: over the tunnel](operator-mcp.md#over-the-tunnel-another-server);
the stream itself: [Client protocol](protocol.md).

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

## Port forwarding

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
  `:PORT`, comma-separated or repeated; default none); `full` may reach
  anything. `-R` listens only on the host's loopback unless the host runs
  `tunnel up --forward-allow-bind`.
- The scope from `tunnel up --session/--project` does **not** apply to
  ports: a forward reaches whatever listens on the allowed targets.
- `tunnel log` records one `forward` event per forward a connection
  starts, and a `refuse` event per refused stream.

## File copy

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
  mode), pairing, and the term and pane streams. No exec, ssh, candi or
  fwd streams. A device that offers
  [multiplexing](protocol.md#lite-multiplexing) (the Rust SDK does)
  carries its streams on one connection: detaching a terminal or closing
  a pane stream ends that stream alone, and the operator channel stays
  up. Older devices get one stream per connection. `tunnel status` and
  `tunnel log` list each stream; a multiplexed stream is logged as
  `lite from ADDR (stream N)`.
- **Pairing:** `tunnel pair --lite` prints the one-time code, the host id
  and the addresses (TCP, or `ws://ADDRESS/jonggrang-lite/1`) to give the
  device, and a lite [pairing URI](protocol.md#pairing-uri) with its QR
  code (every address, one WebSocket URL); the device sends the usual pair
  request over lite and you approve it here or in candi. It needs a daemon
  started with `--lite`.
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

Lite is for a LAN or a VPN you trust to route it; its security properties
are in [Security model: lite](#lite-transport).

## Browser and embedded clients

- **Browsers** connect over the lite transport's WebSocket with the
  [TypeScript SDK](sdk.md#typescript-sdk). There is no TLS on lite, so a
  page served over https cannot open the host's `ws://` address; serve the
  page over http on the LAN or VPN, or use a native app.
- **Microcontrollers** use lite through the
  [C SDK](sdk.md#c-sdk-esp32-and-posix) (ESP32 and POSIX) or the `no_std`
  [`jonggrang-sdk-core`](sdk.md#core-crate-no_std). ESP32s with enough RAM
  (the C6 and the S3, on std ESP-IDF; not the C3) can run iroh itself
  through [`sdk/esp32-iroh`](../sdk/esp32-iroh)
  ([SDKs: platforms](sdk.md#platforms)).
- **Phone apps** pair by scanning the `tunnel pair` QR code
  ([SDKs: pairing from a QR code](sdk.md#pairing-from-a-qr-code)).

Pair such devices with the least mode they need (usually `read-only`) and,
for browsers, a short `--expires`.

## Networking

The device dials the host by its node id. To find it, it uses the
addresses in its saved ticket, the host's current addresses on the LAN
([mDNS](#finding-the-host-on-the-lan-mdns)), and the relays with n0's DNS
address lookup ([Relays](#relays)). Most connections move to a direct path
after hole punching.

### Relays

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
  (the e2e scenario runs this way on one machine).
- `tunnel status` shows the relay in use (`off` with `--no-relay`).

Pair again (a new ticket) after changing relays: an old ticket names the
old relay.

**The host's UDP port.** Since a saved ticket is all a client without
relay or mDNS knows, the daemon keeps its UDP port across restarts: it
saves the ports it bound in `ports.json` and binds them again on the next
start (retrying for 2 seconds while a stopped daemon lets go). When another
program took the port it binds a new one, prints a warning and logs a
`port` event; such clients then need a fresh ticket. `tunnel up --port
PORT` pins the port instead (IPv4 and IPv6, also kept by `--service`), and
fails when it is taken, which suits a firewall rule.

### Finding the host on the LAN (mDNS)

A saved ticket names the host's addresses as they were at pairing. When the
host's LAN address has changed since (DHCP, another Wi-Fi) and there is no
internet for n0's DNS lookup or the relays, the endpoint id alone has to be
enough. Local network discovery covers that: iroh's mDNS-like `irohv1`
service ([iroh-mdns-address-lookup](https://docs.rs/iroh-mdns-address-lookup),
UDP multicast on the local network) is **on by default** on both ends.

- **The host** (`tunnel up`, also as a service) announces its endpoint id
  and its current addresses (LAN addresses, and the home relay URL when
  relays are on) to the local network.
- **Clients** (`tunnel join`, `tunnel connect`, `tunnel forward`, `tunnel
  cp`, `attach --remote`, local MCP's link, and the
  [Rust SDK](sdk.md#local-network-discovery-mdns)) only listen: they
  announce nothing and look the host up by its id, next to the ticket's
  addresses, the relays and DNS.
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
  `tunnel join`, `connect`, `forward` and `cp`, or `JONGGRANG_NO_MDNS=1` in
  the environment for every client endpoint (attach and its `ssh-shim`,
  local MCP) turns the
  lookup off.

### Lite over a LAN or VPN

The lite transport has no NAT traversal and no relay: the device must
reach one of the addresses `tunnel up --lite` binds. On a LAN use the
default (every LAN/VPN address, port 7394); across networks put both ends
on a VPN and bind its address, for example a Tailscale IP with `tunnel up
--lite 100.101.1.2:9000`. Binding a public address works but prints a
warning ([Lite devices](#lite-devices)).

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

### Lite transport

Lite is for a LAN or a VPN you trust to route it. There is no NAT
traversal and no relay; anyone who can reach the port can attempt a
handshake, which proves the device key and the host key (Noise_IK,
ChaCha20-Poly1305 records), so they can still do nothing without being
paired. There is no TLS: on WebSocket, Noise is the only encryption, so a
browser page served over https cannot use `ws://`. The Hello can be
replayed (as in any IK handshake) but a replay cannot finish the
handshake; the host acts only on the first data record and drops a Hello
whose ephemeral key it saw in the last 10 minutes.

## Command reference

Every command takes `--json`; `jonggrang tunnel <command> --help` has the
details.

| Command | What |
|---|---|
| `jonggrang tunnel up [--relay URL]… [--no-relay] [--no-mdns] [--no-ssh] [--ssh-port P] [--project P]… [--session S]… [--lite [ADDR[:PORT]]] [--forward-allow TARGETS]… [--forward-allow-bind] [--port PORT] [--service]` | start the daemon in the foreground (Ctrl-C stops it); prints the node id and a ticket. `--relay` (repeatable) uses self-hosted iroh-relays and turns off n0's DNS address lookup, `--no-relay` allows direct connections only ([Relays](#relays)). `--no-mdns` stops announcing the host on the LAN ([mDNS](#finding-the-host-on-the-lan-mdns)). The ssh stream to this host's sshd (`127.0.0.1:22`, another port with `--ssh-port`) is served to devices with mode `full`; `--no-ssh` turns it off. `--session` and `--project` (repeatable) limit what the tunnel exposes to those candi sessions and projects, on every stream ([Scope](#scope-sessions-and-projects)). `--lite [ADDR[:PORT]]` also serves the lite transport for embedded devices ([Lite devices](#lite-devices)). `--forward-allow` lets `control` devices forward to more targets, `--forward-allow-bind` lets `-R` listen on non-loopback addresses ([Port forwarding](#port-forwarding)). The daemon binds the UDP port it had last time (`ports.json`) when free, so a restart keeps its direct address; `--port` pins one (IPv4 and IPv6) and fails when it is taken. `--service` installs and starts it as a user service instead ([As a user service](#as-a-user-service)) |
| `jonggrang tunnel down [--service]` | stop the daemon; with `--service` also stop and remove the user service |
| `jonggrang tunnel status` | is the daemon running: node id, relay, mDNS (`on`, `off` or `unavailable (…)`), scope, lite addresses, connected devices and their transport |
| `jonggrang tunnel pair [--mode read-only\|control\|full] [--expires 30d] [--session S] [--lite] [--no-qr]` | on the host: print a ticket and a one-time code, the same as a `jonggrang://pair` URI and, on a terminal, as a QR code for phone apps (`--no-qr` hides the QR code), then ask you to approve the device that uses it ([Pairing](#pairing-in-practice)). `--mode` defaults to `control`; `--expires` (e.g. `30d`, `12h`) defaults to no expiry; `--session` picks the candi session whose attached clients may approve. `--lite`: for a lite device, print the code, the host id and the lite addresses instead of a ticket ([Lite devices](#lite-devices)) |
| `jonggrang tunnel join <ticket> [--code C] [--name N] [--device-name D] [--ssh-config] [--no-mdns]` | on another machine: pair it with the host of `<ticket>` and save that host as a tunnel machine. The code is asked when `--code` is missing; `--name` is the host's name here (default: the start of its node id), `--device-name` this device's name shown on the host (default: the hostname). Prints the machine's `~/.ssh/config` block; `--ssh-config` writes it instead ([SSH](#ssh-through-the-tunnel)). `--no-mdns`: do not look the host up on the LAN |
| `jonggrang tunnel connect <machine> --ssh\|--operator [--no-mdns]` | pipe stdin and stdout to the machine's sshd over the ssh stream: an ssh `ProxyCommand` ([SSH](#ssh-through-the-tunnel)); `--operator`: to its operator server instead (MCP JSON-RPC in this device's mode, [Driving the host from an MCP client](#driving-the-host-from-an-mcp-client)). Exit 255 for a transport failure or refusal |
| `jonggrang tunnel machines` | the hosts this machine joined (client side) |
| `jonggrang tunnel devices` | the devices paired with this host |
| `jonggrang tunnel revoke <device>` | remove a device (id, unique id prefix of 6+ characters, or name); closes its open connections at once |
| `jonggrang tunnel mode <device> <mode>` | change a device's mode; its open connections are closed so it reconnects under the new mode |
| `jonggrang tunnel log [-n N]` | the tunnel event log (pair, connect, refuse, revoke, forward, cp …), the newest N events (default 50) |
| `jonggrang tunnel forward <machine> [-L SPEC]… [-R SPEC]… [--open PORT] [--no-mdns]` | forward TCP ports like `ssh -L/-R`, in the foreground until Ctrl-C, reconnecting with backoff ([Port forwarding](#port-forwarding)) |
| `jonggrang tunnel cp [-r] [--force] [--no-mdns] <src> <dst>` | copy files to or from a joined machine like scp, `machine:path` on either side ([File copy](#file-copy)) |
| `jonggrang tunnel ssh-shim [ssh args] <machine> <command>` | the ssh-compatible program `attach --remote` runs for a tunnel machine; not meant to be typed ([design note](design/tunnel.md#the-ssh-compatible-shim)) |

A `<machine>` is a joined host's name, its host id (or a unique prefix of
6+ characters), or a ticket.

### The wire

One connection to the host carries several streams, each of its own kind
(a QUIC ALPN), so the host refuses a kind the device's mode does not allow
before reading any of it:

| Kind | ALPN | Used by |
|---|---|---|
| candi | `jonggrang/candi/1` | `attach --remote` (candi's attach traffic) |
| exec | `jonggrang/exec/1` | `attach --remote` (session list, version check, bridge), file drops, `tunnel cp`, local MCP registration |
| fwd | `jonggrang/fwd/1` | local MCP's reverse socket, `tunnel forward` |
| ssh | `jonggrang/ssh/1` | `tunnel connect --ssh` (raw bytes to the host's sshd) |
| pair | `jonggrang/pair/1` | `tunnel join`, SDK pairing |
| operator | `jonggrang/operator/1` | `tunnel connect --operator`, the SDKs |
| term | `jonggrang/term/1` | the SDKs' terminal (`jonggrang attach --follow-size` in a pty) |

The operator, term and pair streams are a stable contract for your own
clients ([Client protocol](protocol.md)). The byte format of the others is
internal and may change; it is documented in the
[design note](design/tunnel.md#wire-format). A host older than forward/cp
ends such a stream without an answer; the client then says `this host's
jonggrang is too old for forward/cp`.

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
| `session X is not shared by this tunnel` | the daemon runs with `--session`/`--project` and this session is outside that scope: attach to a shared session, or change the host's scope ([Scope](#scope-sessions-and-projects)) |
| the attach ends with `this device's mode changed` / `was revoked` | the host changed or removed the device; reattach (mode change) or pair again (revoke) |
| a version mismatch when attaching | the host runs another jonggrang version: update jonggrang on the host |
| `this host's jonggrang is too old for forward/cp` | update jonggrang on the host |
| `tunnel up --service` stops at logout (Linux) | enable lingering: `loginctl enable-linger $USER` |
| a paired laptop cannot find the host after its IP changed, no internet | both must be on the same LAN with multicast allowed and mDNS on (`tunnel status`: `mdns: on`; no `--no-mdns`, no `JONGGRANG_NO_MDNS`); otherwise pair again for a fresh ticket ([mDNS](#finding-the-host-on-the-lan-mdns)) |
| `the host did not answer` from a device joined with `--no-relay` and no mDNS, after the host daemon restarted | the daemon could not bind its saved UDP port (`tunnel log` on the host shows a `port` event: another program took it) and the ticket names the old one: free the port and restart the daemon, pin one with `tunnel up --port PORT`, or pair again for a fresh ticket ([Relays](#relays)) |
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
untouched.

`jonggrang e2e run tunnel-forward-cp`
([e2e/42-tunnel-forward-cp.yaml](../e2e/42-tunnel-forward-cp.yaml)) covers
`tunnel forward` (`-L`, `-R`, `--open`) and `tunnel cp`, and
`jonggrang e2e run tunnel-forward-restart`
([e2e/43-tunnel-forward-restart.yaml](../e2e/43-tunnel-forward-restart.yaml))
a forward surviving a restart of the host daemon. The unit and integration
tests in `crates/jg-tunnel` and `crates/jg-cli/src/tunnel/` are listed in
the [design note](design/tunnel.md#tests).

## See also

- [Remote teams](remote.md): attach over plain ssh, and how `attach
  --remote` picks the transport.
- [Peers](peers.md): two-way links between jonggrang servers over this
  daemon.
- [Operator MCP: over the tunnel](operator-mcp.md#over-the-tunnel-another-server):
  drive another server's teams from an MCP client.
- [Client protocol](protocol.md): the operator, term and pair streams, the
  pairing URI and the lite transport, for your own clients.
- [SDKs](sdk.md): Rust, C, TypeScript and Python clients.
- [Local MCP](local-mcp.md): tools on your laptop for agents on the host.
- [Design note: the tunnel](design/tunnel.md): architecture, wire format,
  the ssh mapping, binary size, and the roadmap.
