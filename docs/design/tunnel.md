# Design note: the tunnel

This note records how `jonggrang tunnel` is built and why: the stream
model, the wire format, the `jg-tunnel` crate, how candi's ssh-based remote
attach maps onto the tunnel, the pairing design, the browser and embedded
client analysis, and the roadmap. It is for contributors. To use the
tunnel, read [Tunnel](../tunnel.md).

## Contents

- [Architecture](#architecture)
- [Wire format](#wire-format)
- [The crate: crates/jg-tunnel](#the-crate-cratesjg-tunnel)
- [Binary size and build time](#binary-size-and-build-time)
- [How remote attach uses ssh](#how-remote-attach-uses-ssh)
- [The ssh-compatible shim](#the-ssh-compatible-shim)
- [Pairing and auth](#pairing-and-auth)
- [Decision: saved hosts stay out of candi's machine catalog](#decision-saved-hosts-stay-out-of-candis-machine-catalog)
- [Browser client (wasm)](#browser-client-wasm)
- [Embedded clients](#embedded-clients)
- [Tests](#tests)
- [Roadmap](#roadmap)

## Architecture

One daemon on the host, `jonggrang tunnel`, owns an
[iroh](https://github.com/n0-computer/iroh) endpoint: QUIC between two
public keys, with hole punching and a relay fallback, encrypted end to end
(relays forward ciphertext only). A client dials the host by its endpoint id
(an ed25519 public key) and opens streams of several kinds over that one
connection:

| Kind | ALPN | What it carries |
|---|---|---|
| candi | `jonggrang/candi/1` | candi attach traffic, the protocol candi speaks over `ssh … <remote command>` stdio |
| exec | `jonggrang/exec/1` | run a command as the daemon's user: stdin, stdout, stderr and the exit status |
| fwd | `jonggrang/fwd/1` | a forwarded unix socket or TCP port (local MCP's reverse socket, `tunnel forward`) |
| ssh | `jonggrang/ssh/1` | raw bytes to the host's `localhost:22`, for `ssh -o ProxyCommand=…` (mode `full`; `up --no-ssh` turns it off) |
| pair | `jonggrang/pair/1` | a new device asks to be paired ([Pairing and auth](#pairing-and-auth)) |
| operator | `jonggrang/operator/1` | the [operator MCP](../operator-mcp.md) as JSON-RPC lines, one server per stream in the device's mode ([Client protocol](../protocol.md)) |
| term | `jonggrang/term/1` | `jonggrang attach` in a pty, with resize and exit frames (control or full; [Client protocol](../protocol.md)) |

Each kind is its own ALPN, so the host refuses a kind a device may not use
at the QUIC handshake, before any byte of it is read. Every stream starts
with the 4-byte header `JGT\x01` written by the side that opened it: a QUIC
peer only sees a new stream once bytes arrive on it, and the header makes
`accept` return even when the opener waits for the other side to speak
first.

## Wire format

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
- **fwd**: `{"listen": "<unix socket>"}` (local MCP, see
  [fwd streams](../tunnel.md#fwd-streams)),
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
- **operator** and **term**: the streams for your own clients, specified
  in [Client protocol](../protocol.md).

A host older than forward/cp ends such a stream without an answer; the
client then says `this host's jonggrang is too old for forward/cp`.

These formats are internal to jonggrang and may change between releases.
Only the operator, term and pair streams and the lite transport are a
stable client contract ([Client protocol](../protocol.md)).

## The crate: crates/jg-tunnel

| Module | What | Depends on iroh |
|---|---|---|
| `proto` | `StreamKind` (name, ALPN), `STREAM_HEADER` | no |
| `keys` | load or create the ed25519 key file (hex, `0600`, its dir `0700`; refuses a file others can read) | no |
| crate root | `Tunnel` (an iroh `Endpoint`): `bind(key, Config)`, `open(addr, kind)`, `open_on(conn, kind)`, `accept()`, `accept_on(conn, kind)`, `ticket()`; `Relay` (`Default` / `Custom(urls)` / `Disabled`); `Ticket` | yes |

A ticket is what a client needs to dial: the endpoint id plus a relay URL
and/or direct addresses. Text form: `jgt1` followed by lowercase base32 of
iroh's `EndpointAddr` as JSON. With `Config::address_lookup` on, the
endpoint also publishes its addresses through n0's DNS (pkarr), so a bare
endpoint id is enough to dial.

The protocol layer (`proto`, `keys`, the pairing messages and the exec/fwd
framing) stays separate from the iroh transport, so the lite transport for
embedded clients carries the same streams ([Embedded clients](#embedded-clients)).
The lite listener is its own tokio TCP listener (`jg-tunnel/src/lite.rs`)
beside the iroh endpoint; iroh 1.7's `unstable-custom-transports` was not
used, being unstable.

### iroh version

`iroh = "1.7"` (1.7.0, the latest on crates.io when written; MIT OR
Apache-2.0, MSRV 1.91, our toolchain is 1.100). iroh is past 1.0, so the
API is semver-stable; it changed a lot before 1.0 (`NodeId` → `EndpointId`,
`NodeAddr` → `EndpointAddr`, discovery → `address_lookup`, quinn → n0's
fork `noq`), so examples from 0.x blog posts do not compile. Its default
TLS backend is ring (`tls-ring-ml-kem`), no aws-lc/cmake build step.
Endpoints are built from presets: `presets::N0` (n0 relays plus pkarr/DNS
address lookup) or `presets::Minimal` (crypto only; we add the relay mode).

### iroh gotchas

- `RecvStream::read_to_end(limit)` and `write_all` are inherent methods and
  shadow the tokio `AsyncReadExt`/`AsyncWriteExt` ones of the same name.
- A connection on an ALPN the host does not list waits in the accept queue
  until the host calls `accept()`; only then is it refused. A host must
  keep an accept loop running or clients hang until the 30 s handshake
  timeout.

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

jg-tunnel is always linked today; there is no `tunnel` cargo feature. +14
MB stripped is a large share of the binary. Proposal: link jg-tunnel into
jg-cli behind a cargo feature `tunnel`, on by default (release builds and
`cargo install` get it), so `cargo build -p jg-cli --no-default-features`
stays small for development and for anyone who does not want it. The
release workflow builds with default features and would need no change.

## How remote attach uses ssh

Every ssh feature candi's remote code uses, and how the tunnel maps it:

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
| attach.rs `upload_file` (and `drop_upload.rs`, through `RemoteSsh`) | `ssh … -T host "umask 077 && cat > '<path>'"` with the file on stdin | exec, as `jonggrang-drop dir\|put <path>` (`TunnelDropUploader`) |
| `crates/jg-cli/src/remote/localmcp.rs` `Ssh::master_args` | `ssh -f -N -M -S ctl -o ControlPersist=no -o StreamLocalBindUnlink=yes -o ExitOnForwardFailure=yes -o ForwardAgent=no -o ForwardX11=no host`: the master | the attach's own in-process iroh link (`localmcp::Tunnel`), no shim |
| localmcp.rs `run_args` | `ssh -S ctl -o ControlMaster=no -o BatchMode=yes -T host <script>` (token on stdin) | exec on the master's connection |
| localmcp.rs `control_args` | `ssh -S ctl -O forward -R <remote sock>:<local sock> host`, `-O cancel -R …`, `-O exit` | fwd: the host listens on the remote unix socket (unlinking a stale one) and opens a fwd stream per accepted client back to the laptop, which connects it to the local socket |

All of it is `Command::new("ssh")` (and one `Command::new("scp")`), never a
configurable program.

## The ssh-compatible shim

`jonggrang tunnel ssh-shim` (`crates/jg-tunnel/src/client.rs`) is an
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

Hook point: `candi::set_remote_tunnel_program(argv)` sets the
ssh-compatible program for the process. With it set, candi's remote attach
(`candi/src/remote/attach/tunnel.rs`) runs that program instead of `ssh`
for the session list, the version check and the bridge, and skips the
ssh-only setup (managed ssh config, control master, login check, platform
detection, binary discovery and seeding), because the discovery scripts
need a shell that a `control` device may not run and the host already runs
jonggrang. Putting a fake `ssh` first on `PATH` would also hit the user's
own ssh use, so that alternative was rejected.

Through the shim, candi's remote attach sends exactly these host commands
(`candi/src/remote/attach/tunnel.rs`; all start with `jonggrang`, so they
go out as argv, not `sh -c`, and a `control` device may run them):

| Command | What for |
|---|---|
| `jonggrang runtime session list --json` | the session list (picker and `--session` check) |
| `jonggrang runtime status client --json` | the version check: compare this binary's release and build with the host's |
| `jonggrang runtime [--session S] remote-client-bridge` | the attach bridge: candi's client protocol over the exec stream's stdio; `--session S` is left out for the default session |

`is_remote_bridge` in `crates/jg-cli/src/runtime.rs` recognises the bridge
form, and `crates/jg-cli/src/tunnel/attach_test.rs` runs all three through
the shim.

The shim keeps the attach change small, but it carries ssh's quirks (shell
quoting of the remote command, `-T`). The candi stream can later replace
the exec bridge for attach itself.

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
  user approves it; only then is the device added. No code, wrong code or
  no approval: refused, and too many tries close pairing.
- **Modes.** The same words as the [operator MCP](../operator-mcp.md#modes):
  `read-only`, `control` (candi with input, exec of jonggrang commands
  only, fwd for local MCP), `full` (every kind, any exec, `ssh` if
  enabled). The host checks the mode per stream kind at the ALPN and again
  per exec request. The design gives `read-only` a candi stream with input
  dropped; candi has no read-only attach yet, so today `read-only` gets
  only the operator stream's read tools.
- **Revoke and expiry.** `jonggrang tunnel devices` lists, `revoke <id>`
  removes and closes that device's open connections; an optional
  `--expires 30d` on pairing.
- **Key files.** A `tunnel/` dir in the jonggrang config dir (`0700`):
  `host.key` (the daemon's key), `device.key` (this machine as a client),
  `devices.json`, `machines.json` (saved hosts and their tickets); files
  `0600`. The key loader refuses a key file group or others can read.

## Decision: saved hosts stay out of candi's machine catalog

`join` saves hosts in `tunnel/machines.json` (transport `"iroh"`), not in
candi's machine catalog. That catalog is read with `deny_unknown_fields`
and its connect paths are ssh-only, so adding a transport field there would
break older binaries reading the same file. A later step merges the two
into `jonggrang machine` ([Roadmap](#roadmap)).

## Browser client (wasm)

iroh builds for `wasm32-unknown-unknown` (the `wasm_browser` cfg in its
build script). In the browser there are no UDP sockets, so:

- **Relay only.** The IP transports are compiled out; every byte goes
  through a relay. No hole punching, so a browser session is as fast as its
  relay.
- **Relay protocol: WebSocket.** The relay protocol runs over a WebSocket
  (the `Sec-WebSocket-Protocol` header names `iroh-relay-v1|v2|v3`); the
  browser opens it with the WebSocket API. Auth tokens go in a `token`
  query parameter because browsers cannot set headers. A self-hosted relay
  needs TLS on a name the browser trusts.
- **Address lookup.** Pkarr works over HTTPS; the DNS lookup is compiled
  out. A browser client dials with a ticket.
- **Keys.** The device key would live in browser storage (IndexedDB), so a
  browser device should be paired as `read-only` or `control` by default,
  with a short expiry.

The QUIC session is still end to end between the browser and the host
daemon: the relay does not terminate it. This still needs a check with a
real wasm build (bundle size, crypto provider in wasm). Browsers already
reach the host today over lite WebSocket with the
[TypeScript SDK](../sdk.md#typescript-sdk).

## Embedded clients

Both paths exist. Small chips use lite through the
[C SDK](../sdk.md#c-sdk-esp32-and-posix) or
[`jonggrang-sdk-core`](../sdk.md#core-crate-no_std). ESP32s with enough RAM
(the C6 and the S3, on std ESP-IDF; not the C3, which has no atomics) run
iroh itself through [`sdk/esp32-iroh`](../../sdk/esp32-iroh), since
`jonggrang-sdk` no longer needs ring (`tls-rustcrypto`,
[SDKs: platforms](../sdk.md#platforms)).

The original analysis, kept for the record: iroh needs `std`, tokio and
rustls with ring, has no `no_std` support, and its working set (QUIC state,
the relay actor, net-report, buffers) is in the megabytes, against
320-520 KB of SRAM on an ESP32 (8 MB PSRAM on some boards). ESP-IDF offers
a `std` Rust target, but tokio's networking and iroh's UDP/netlink code
were not supported there, so iroh was judged not viable on ESP-IDF. That
turned out to be too pessimistic for the C6 and S3.

The lightweight transport designed for them carries the same `proto` layer:

- plain TCP or WebSocket with a Noise handshake on the same ed25519 device
  keys, converted to X25519 (`Noise_IK` was chosen; `Noise_XX` and TLS 1.3
  with raw public keys were the alternatives);
- one stream at a time or a tiny mux (stream id + length frames), each
  stream opened with the kind's ALPN string as its first frame followed by
  `STREAM_HEADER`;
- the same pairing messages and allowlist; such devices would mostly get
  `read-only`.

It was built in three steps, all done: `jonggrang-sdk-core` (`no_std`)
carries the protocol types and the lite handshake,
`Noise_IK_25519_ChaChaPoly_SHA256` over plain TCP on the LAN or a VPN, no
relay ([Lite transport](../protocol.md#lite-transport-embedded-clients),
[SDKs: core crate](../sdk.md#core-crate-no_std)); the daemon serves lite on
TCP and WebSocket with `tunnel up --lite`
([Lite devices](../tunnel.md#lite-devices)); and the C SDK, then the
TypeScript and Python SDKs use the same transport ([SDKs](../sdk.md)).

A rough budget for the device side: Noise with ChaCha20-Poly1305 plus a TLS
WebSocket client fits in tens of KB of RAM.

## Tests

- `two_endpoints_pipe_bytes_both_ways` (jg-tunnel) runs two endpoints in
  one process with relays and address lookup off (direct `127.0.0.1`
  addresses), pipes bytes both ways over two streams on one connection, and
  checks that a kind the host does not accept fails at the handshake on
  both sides.
- `tunnel_attach_bridges_a_sandbox_session_over_iroh` (jg-cli) runs the
  daemon in-process (relays off), the built `jonggrang tunnel ssh-shim` as
  the client, and a sandbox candi session (private session name, sandbox
  XDG dirs) on the host side: unpaired refused, the version and session
  list probes, a shell refused for `control`, the bridge starting the
  session, detach leaving it running, and a revoked device refused.
- `ssh_proxy_reaches_the_local_sshd_for_full_devices_only` and
  `ssh_proxy_refused_when_the_host_has_ssh_off` (jg-tunnel, relays off) run
  the proxy against a TCP echo server standing in for sshd; `tunnel_ssh_*`
  (jg-cli) cover the ssh config block and the Include handling.
- `daemon::tests::a_paired_device_finds_the_host_by_id_alone_over_mdns`
  dials a paired host by endpoint id only (no relay, no DNS, no addresses):
  it fails without mDNS and connects with it. It first probes multicast and
  skips with a message where multicast does not work (CI containers, some
  sandboxes).

The end-to-end scenarios are described in [Tunnel: testing](../tunnel.md#testing).

## Roadmap

Built, in order: the `jg-tunnel` prototype; the daemon with the host key,
allowlist, accept loop, exec, candi and ssh streams, pairing, modes and the
device commands; `tunnel ssh-shim`, candi's ssh-program hook and `attach
--remote` over iroh with `--transport`; the ssh stream as a ProxyCommand
with the ssh config block from `tunnel join`; fwd streams for local MCP and
file drops; the e2e scenario and self-hosted relays; the lite transport;
port forwarding and file copy; mDNS.

Not built yet:

| Item | Notes |
|---|---|
| tunnel machines in `jonggrang machine` | `machine add --tunnel <ticket>`, merging `tunnel/machines.json` into the catalog ([decision](#decision-saved-hosts-stay-out-of-candis-machine-catalog)) |
| read-only candi attach | so `read-only` devices can watch a session |
| browser client over iroh in wasm | relay only ([Browser client](#browser-client-wasm)) |
| a phone path | phone apps pair from the QR code today and use lite or the SDKs |
| a `tunnel` cargo feature | [Binary size and build time](#binary-size-and-build-time) |
