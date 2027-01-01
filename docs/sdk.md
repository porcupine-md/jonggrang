# SDKs

An SDK lets you write your own jonggrang client, such as a bot, a dashboard,
a phone app or a script that watches a team. It speaks
[client protocol 1](protocol.md) to a host's tunnel daemon
(`jonggrang tunnel up`, see [Tunnel](tunnel.md)). Through it you can pair a
device, drive projects, boards, reviews and candi through the
[operator API](operator-mcp.md), and open the candi UI as a terminal.

| SDK | Language | Transports | Platforms | Full API | Status | Install and build |
|---|---|---|---|---|---|---|
| [`jonggrang-sdk`](../crates/jonggrang-sdk) ([quick start](#rust-quick-start)) | Rust | iroh, lite, stdio (local child) | Linux, macOS, Windows; Linux on RISC-V and ARM ([platforms](#platforms)) | yes, plus the terminal stream | available | git dependency |
| [`jonggrang-sdk-core`](../crates/jonggrang-sdk-core) ([below](#core-crate-no_std)) | Rust, `no_std` | lite | microcontrollers (RP2350 experimental) | protocol types and the lite handshake | available | git dependency |
| [`sdk/c`](../sdk/c) ([below](#c-sdk-esp32-and-posix)) | C99 | lite | ESP32 (ESP-IDF, Arduino), POSIX, small MCUs | yes (`jg_op_<tool>`) | available | `make -C sdk/c`; ESP-IDF component; Arduino library |
| [`sdk/esp32-iroh`](../sdk/esp32-iroh) ([platforms](#platforms)) | Rust firmware | iroh | ESP32-C6 (RISC-V) and ESP32-S3 (Xtensa); std ESP-IDF; not the C3 | board and events (the SDK under it has every tool) | builds; its host test and the e2e run it on a PC; not yet run on hardware | `cargo run --release` with espup's `esp` toolchain |
| [`sdk/ts`](../sdk/ts) ([below](#typescript-sdk)) | TypeScript | lite (WebSocket, TCP); stdio (local child, Node); no iroh (it does not run in the browser) | browsers, Node >= 20, Bun, Deno | yes | available, not on npm yet | `npm ci && npm run build` in `sdk/ts` |
| [`sdk/python`](../sdk/python) ([below](#python-sdk)) | Python 3.9+ | lite (TCP, WebSocket), stdio (local child) | anywhere `cryptography` installs | yes (asyncio and sync) | available, not on PyPI yet | `pip install ./sdk/python` |

![SDK family. Over iroh: the Rust jonggrang-sdk, the same SDK on Linux RISC-V and ARM, and the ESP32 firmware sdk/esp32-iroh (all available); TypeScript in the browser cannot use iroh. Over lite: the TypeScript, Python and C SDKs and the Rust SDK's lite client (available). One host daemon serves both; jonggrang-sdk-core holds the shared protocol types.](img/sdk-family.svg)

iroh or lite? iroh reaches the host from anywhere through a relay with no
open port. lite needs the host's lite port
(`tunnel up --lite`, 7394) reachable over a LAN or VPN, and runs where iroh
cannot: browsers, small chips, plain Python.

To write an SDK in another language, follow [Build a client](build-a-client.md).
Every operator tool, with its parameters and result, is in the
[API reference](api.md). Its machine-readable twin,
[docs/api/jonggrang-api.json](api/jonggrang-api.json), is the source for
the generated typed methods: the Rust, C, TypeScript and Python SDKs cover every tool in it
([API coverage](#api-coverage)).

## Rust quick start

Add the crate. Until it is on crates.io, use a git dependency:

```toml
[dependencies]
jonggrang-sdk = { git = "https://github.com/porcupine-md/jonggrang" }
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

Pair once. On the host, run `jonggrang tunnel pair --mode control`. It
prints a ticket and a one-time code, and someone at the host approves the
request:

```rust
use jonggrang_sdk::{Client, FileStore, Ticket};

#[tokio::main]
async fn main() -> jonggrang_sdk::Result<()> {
    let store = FileStore::new("/home/me/.config/my-bot/jonggrang");
    let client = Client::new(store.load_or_create_key()?);

    let ticket: Ticket = "jgt1…".parse()?;
    let machine = client.pair(&ticket, "ABCD-EFGH", "my bot").await?;
    store.save_machine(&machine)?;
    Ok(())
}
```

Every time after that:

```rust
let session = client.connect(&store.machine("work")?).await?;
let op = session.operator().await?.with_project("my-app");
println!("{:#}", op.team_status().await?);

let mut events = op.events(Default::default());
while let Some(ev) = events.next().await {
    println!("{}", ev?);
}
```

### The pieces

- **`DeviceKey`**: the device's ed25519 key. Its public half is the device
  id that the host allowlists, so keep the key private and reuse it.
  Where you store it is up to you (`to_bytes`, `from_bytes`).
- **`FileStore`**: a helper that keeps the key (`device.key`, 0600) and the
  paired hosts (`machines.json`, 0600) in one directory. Its layout matches
  jonggrang's tunnel dir. `FileStore::jonggrang_default()` therefore
  shares the device and machines of `jonggrang tunnel join`. Any other
  directory is a separate device.
- **`Client::pair(ticket, code, name)`** returns a `Machine` (host id,
  ticket and the granted mode). **`Client::connect(machine)`** returns a
  `Session`.
- **`Session::operator()`** returns an `Operator`, the
  [operator MCP](operator-mcp.md) server for this stream, running in the
  device's mode. **`op.api()`** has a typed method for every operator tool
  ([API coverage](#api-coverage)). The shortcuts of earlier releases stay
  and return each tool's JSON document unchanged:

  | Area | Methods |
  |---|---|
  | projects | `projects`, `sessions` |
  | board | `team_status`, `tasks`, `task`, `task_add`, `task_cancel` |
  | reviews | `reviews`, `review_approve`, `review_reject` |
  | candi | `workspaces`, `tabs`, `panes`, `pane_read`, `pane_send`, `pane_keys` |
  | files | `diff`, `files_read` |
  | watching | `events_wait` (one long-poll), `events` (an async `Stream`) |
  | raw | `call(tool, json)` for any other tool, `call_raw`, `request(method, params)`, `tools` |

  `with_project(p)` names the project on every project-scoped call.
  Calls may run at the same time on one stream.
- **Events.** `op.events(filter)` is an async `Stream` of event objects
  until you drop it. `EventFilter` has `project`, `projects` (a list),
  `kinds`, `pane`, `session`, `output` and `timeout`.
- **Other candi sessions.** One operator reaches the panes of every
  session in its scope ([Panes in other sessions](operator-mcp.md#panes-in-other-sessions)).
  `PaneListArgs` has `session`, `project` and `all_sessions`; each
  `PaneInfo` carries `session` and `qualified_id` (`<session>/<pane>`), and
  its `id` is qualified outside the operator's own session. Pass that id to
  `pane_read`, `pane_send`, `pane_keys` or `pane_stream` as it is.
  `EventFilter.session` (TypeScript `events({session})`, Python
  `events(session=...)`) watches another session's candi events.
  - **Push or long-poll.** `initialize` offers the push extension
    (`capabilities.experimental["jonggrang/events"] = {}`). When the
    server's answer advertises `{"push": true}` (`op.pushes_events()`),
    the stream holds one `events/subscribe` subscription. Its id is chosen
    by the SDK (`sdk-<n>`) and registered before the request, so no early
    notification is lost. The stream sends `events/unsubscribe` when
    dropped. The server allows at most 8 subscriptions per connection; a
    stream past that ends with the server's error. An older server, or a
    filter with `output`, long-polls
    `events_wait` instead. `stream.is_push()` says which path a stream uses.
  - **Reset.** When the server did not know the cursor and started over,
    the stream yields `{"kind": "reset", "cursor": "..."}`. Events may have
    been missed: re-read the state you show (`team_status`, `pane_list`).
  - **Resume.** `stream.cursor()` is the cursor after the last event
    returned (mid-page it stays at the page before). Pass it to
    `op.events_from(filter, cursor)` after a reconnect to continue without
    gaps or repeats. The server keeps the last 32 cursors per process.
  - **Notifications.** `op.notifications()` is a broadcast of every
    server notification (`Notification {method, params}`): push events
    (`EVENTS_NOTIFICATION`), confirm notices (`CONFIRM_PENDING`, also typed
    in `op.confirms()`) and anything newer.
- **`Session::terminal(cols, rows)`** (or `terminal_with` for a candi
  session and `$TERM`) returns a `Terminal`. Use `write` for keyboard bytes,
  `read` for `TermEvent::Output` and `TermEvent::Exit`, and `resize`. Use
  `split` to get halves for two tasks, and `detach` to leave. The candi
  session keeps running.
- **`Session::pane_stream(pane_id)`** (or `pane_stream_with(PaneOptions::new(id).scrollback_lines(n))`)
  watches one candi pane ([pane stream](protocol.md#pane-stream)): a
  `PaneStream`, an async `Stream` of `PaneEvent` (or call `next()`):
  `Snapshot` first (size, cursor, alternate screen, ANSI scrollback and
  screen, title), then `Data` (raw output for your terminal emulator),
  `Resize`, and last `Exit` (the pane is gone) or `Lagged` (fell behind:
  open a new stream). A pane outside the host's scope is
  `Error::Refused`. Viewing only and allowed in every mode: it never
  resizes the pane; type with `op.pane_send` / `op.pane_keys`. Drop the
  stream to stop watching. Over iroh; on lite once the host serves the
  pane kind there.

  ```rust,no_run
  # async fn demo(session: jonggrang_sdk::Session) -> jonggrang_sdk::Result<()> {
  use jonggrang_sdk::PaneEvent;
  let mut panes = session.pane_stream("w1:p2").await?;
  while let Some(ev) = panes.next().await {
      match ev? {
          PaneEvent::Snapshot(s) => println!("{}x{}\n{}", s.cols, s.rows, s.screen),
          PaneEvent::Data(bytes) => { /* feed your VT emulator */ let _ = bytes; }
          PaneEvent::Resize { cols, rows } => println!("now {cols}x{rows}"),
          _ => break, // Exit or Lagged
      }
  }
  # Ok(()) }
  ```

- **`Operator::pane_stream(pane_id)`** (or `pane_stream_with(opts)`)
  watches a pane through the operator connection itself (`pane/subscribe`,
  [Pane streams](operator-mcp.md#pane-streams-panesubscribe)): the same
  `PaneStream` and `PaneEvent`s, built from `pane/output` notifications;
  dropping it sends `pane/unsubscribe`. It needs a server that advertises
  `capabilities.experimental["jonggrang/pane"]`
  (`Operator::streams_panes()`; otherwise `Error::Refused`). It is the
  way to watch a pane over the [stdio transport](#stdio-transport).

### Stdio transport

A client on the host itself needs no tunnel, pairing or network: it can
run the operator server as a child process and speak to it on stdin and
stdout (`jonggrang mcp --operator`, [Operator MCP](operator-mcp.md)). The
child runs as your user, in the mode and scope you give it.

```rust,no_run
# async fn demo() -> jonggrang_sdk::Result<()> {
use jonggrang_sdk::{EventFilter, Mode, OperatorCommand};

let op = OperatorCommand::new()        // `jonggrang` on PATH; .binary(path) for another
    .mode(Mode::ReadOnly)              // --mode (default: the server's, control)
    .project("/home/me/code/app")      // --project, repeatable
    .spawn()
    .await?;
println!("{:#}", op.team_status().await?);
let mut events = op.events(EventFilter::default()); // push, as over the tunnel
let mut pane = op.pane_stream("w1:p2").await?;      // pane/output notifications
# let _ = (&mut events, &mut pane);
op.close().await; // kills the child
# Ok(()) }
```

- **`Operator::stdio(cmd)`** takes any `std::process::Command` that speaks
  the operator protocol on stdio (`stdio_named(cmd, client_name)` sets
  `clientInfo.name`). **`OperatorCommand`** builds the usual one:
  `binary`, `mode`, `project`, `session`, `arg`, `env`, `current_dir`,
  `client_name`, or `args([...])` to replace the whole argument list
  (e.g. `ssh box jonggrang mcp --operator`); `command()` returns the
  `std::process::Command`, `spawn()` opens it.
- The child's stdin, stdout and stderr are pipes. Replies may come back
  out of order (the server answers calls concurrently); the SDK matches
  them by id, as over the tunnel. `Operator::events` uses push
  (`events/subscribe`), and `Operator::pane_stream` watches panes.
- `Operator::close` (or dropping the last handle) kills the child. If the
  child exits on its own, pending and later calls fail with
  `Error::Closed` naming its exit status and the last lines of its
  stderr. A binary that cannot start is `Error::Unreachable`.
- A server that could not start and printed its reason line
  (`{"jonggrang_error": …}`, [Startup failures](operator-mcp.md#startup-failures))
  is `Error::Startup { code, message, hint, exit_code }`, with
  `Error::code()` set to its code (`no_project`, `version`, `mode`,
  `config`, … in `jonggrang_sdk::STARTUP_CODES`, each with its exit
  status). `jonggrang_sdk::startup_error(line, exit_code)` parses one
  stderr line yourself. The TypeScript and Python stdio transports do not
  parse it yet: they report the stderr text.
- Feature `stdio` (in the default set). It spawns processes, so it is
  not part of `mobile` or the embedded feature sets.

### Lite transport

A host on the LAN or a VPN that runs `jonggrang tunnel up --lite` also
serves the lite transport: plain TCP (or WebSocket on the same port) with a
`Noise_IK` handshake on the device key, no iroh
([Client protocol: Lite transport](protocol.md#lite-transport-embedded-clients),
[Tunnel: lite devices](tunnel.md#lite-devices)). The same client code works
over it:

```rust
use jonggrang_sdk::{Client, FileStore, LiteAddr};

# async fn demo() -> jonggrang_sdk::Result<()> {
let store = FileStore::new("/home/me/.config/my-app/jonggrang");
let client = Client::new(store.load_or_create_key()?);
// The host ran `jonggrang tunnel pair --lite`: a code, its host id, addresses.
let addr: LiteAddr = "192.168.1.5:7394".parse()?; // or "ws://192.168.1.5:7394/jonggrang-lite/1"
let machine = client.pair_lite(&addr, "<host id>", "ABCD-EFGH", "my bot").await?;
store.save_machine(&machine)?; // transport "lite", the address in `ticket`
let op = client.connect(&machine).await?.operator().await?;
println!("{:#}", op.team_status().await?);
# Ok(()) }
```

- **`LiteAddr`**: `HOST[:PORT]` or `tcp://HOST[:PORT]` for TCP,
  `ws://HOST[:PORT]/jonggrang-lite/1` for WebSocket; the port defaults to
  7394.
- **`Client::pair_lite(addr, host_id, code, name)`** returns a `Machine`
  with `transport: "lite"`; its `ticket` field holds the lite address
  (`Machine::lite_addr()`; `Machine::ticket()` is an error for it).
  **`Client::connect`** dials such a machine over lite;
  **`Client::connect_lite(addr, host_id)`** does it without a `Machine`.
- The **operator**, **terminal** (`Session::terminal`, mode control or
  full) and **pane** (`Session::pane_stream`) streams work over lite
  exactly as over iroh. `TermWriter::detach` over lite ends the whole
  connection (lite has no half-close), so no exit event follows it. The
  same allowlist, modes and errors apply: an unknown
  device is `NotPaired` (refused in the handshake), a write tool on a
  `read-only` device is `ModeTooLow`, a revoke closes the connection with
  `Revoked`.
- `Session::transport()` says `iroh` or `lite`; `Session::ticket()` is
  `None` over lite.
- **Fallback:** an iroh `Machine` may list the same host's lite addresses
  in `Machine::lite` (from a pairing URI, or set by you; `lite` in
  `machines.json`, left out when empty, so older files still parse).
  `Client::connect` then dials lite when the iroh dial is unreachable,
  trying the addresses in order, and stays on lite for the rest of that
  session (`Session::transport()` turns to `lite`). Without the `iroh`
  feature it connects over them directly. `Machine::lite_addrs()` lists
  every lite address to try.
- The jonggrang CLI dials lite machines for `jonggrang tunnel connect
  <machine> --operator` only (lite serves no exec or ssh stream), so a
  lite machine in jonggrang's tunnel dir works there; the ssh shim and
  attach refuse it with a message.

### Pairing from a QR code

`jonggrang tunnel pair` (and `--lite`) prints a `jonggrang://pair?v=1&…`
URI and draws it as a QR code ([Pairing URI](protocol.md#pairing-uri),
[Tunnel: pairing in practice](tunnel.md#pairing-in-practice)). A mobile
app scans it with any QR reader, then hands the text to the SDK:

| SDK | Parse | Scan, then pair |
|---|---|---|
| Rust | `PairUri::parse(text)` → `target` (`PairTarget::Iroh { ticket, addrs, ws }` or `PairTarget::Lite { host, addrs, ws }`), `code`, `mode`, `name`, `expires` | `client.pair_from_uri(text, "my phone").await?` |
| TypeScript | `parsePairUri(text)` → `{ host, addrs, ws, code, mode?, name?, expires? }` | `await client.pairFromUri(text, "my phone")` |
| Python | `parse_pair_uri(text)` → `PairUri(host, code, addrs, ws, mode, name, expires)` | `await client.pair_from_uri(text, "my phone")` (or `SyncClient`) |
| C | `jg_pair_uri_parse(text, &u)` → `u.host_id`, `u.code`, `u.addrs[i].host`/`.port` | `jg_pair` with each address in turn |

```rust
# async fn demo(client: jonggrang_sdk::Client, store: jonggrang_sdk::FileStore, scanned: &str) -> jonggrang_sdk::Result<()> {
let uri = jonggrang_sdk::PairUri::parse(scanned).map_err(|e| jonggrang_sdk::Error::Invalid(e.to_string()))?;
println!("pair with {}?", uri.name.as_deref().unwrap_or("this host")); // ask the user first
let machine = client.pair_from_uri(scanned, "my phone").await?;
store.save_machine(&machine)?;
# Ok(()) }
```

- `pair_from_uri` tries a lite URI's TCP addresses, then its WebSocket
  URLs, moving on only while one is unreachable; a refusal (wrong or used
  code, denied) ends it, since the code is one-time.
- An iroh URI may carry the host's lite addresses (`tunnel pair` adds up
  to two when the daemon also runs `--lite`). `pair_from_uri` keeps them
  in `Machine::lite`, and pairs over them when iroh is unreachable or the
  crate has no `iroh` feature; the machine is still saved as an iroh one.

### Pairing progress and cancel

`Client::pair_with`, `pair_lite_with` and `pair_from_uri_with` take a
progress callback and a `PairCancel` handle (the plain calls pass
neither):

```rust
# async fn demo(client: jonggrang_sdk::Client, scanned: &str) -> jonggrang_sdk::Result<()> {
use jonggrang_sdk::{Error, PairCancel, PairProgress};
let cancel = PairCancel::new(); // clone it into the "Cancel" button
let on = |p: PairProgress| match p {
    PairProgress::Connecting => println!("connecting…"),
    PairProgress::WaitingForApproval => println!("approve this device on the host"),
    PairProgress::Approved => println!("approved"),
    PairProgress::Denied(why) | PairProgress::Expired(why) => println!("not paired: {why}"),
    _ => {}
};
match client.pair_from_uri_with(scanned, "my phone", &on, &cancel).await {
    Err(Error::Cancelled) => println!("cancelled"),
    r => { r?; }
}
# Ok(()) }
```

- `Connecting` (once per address tried), `WaitingForApproval` once the
  request (code and name) is written, then `Approved`, `Denied(reason)`
  or `Expired(reason)` (the host's reason mentions `timed out` or
  `expired`; note that the host's wrong-code refusal reads "wrong or
  expired pairing code"). A refusal still returns `PairRefused`.
- `PairCancel::cancel()` (from any task or thread) closes the connection
  with close code `DONE` ("pairing cancelled") and the call returns
  `Error::Cancelled` (code `cancelled`). A handle that already fired
  stops the call before it dials. No wire change: the host sees the
  connection close and drops the request.
- The TypeScript and Python SDKs mirror this: `pairLite(…, {onProgress,
  signal})` and `pairFromUri` (TypeScript; aborting the `AbortSignal`
  throws a `Cancelled` error) and `pair_lite(…, on_progress=cb,
  cancel=event)` and `pair_from_uri` (Python; `cb(state, detail)`, setting
  the `asyncio.Event` raises `Cancelled`). The states are the strings
  `connecting`, `waiting_for_approval`, `approved`, `denied` and `expired`.
- The TypeScript, Python and C SDKs speak lite. TypeScript and Python pair
  from an iroh URI over its `addr`/`ws` addresses (host id from its `host`
  parameter or the ticket) and return an iroh `Machine` with them in
  `lite`, which `connect` / `operator` then try in order. An iroh URI
  without lite addresses fails with a "needs an iroh client" error
  (`Invalid`, `InvalidError`, `JG_EIROH`): ask the user to run
  `tunnel pair --lite`, or to run the daemon with `--lite`.
- `expires` is when the code expires: show a "this QR code expired, run
  `tunnel pair` again" message instead of dialing after it.
- Every SDK checks the same vectors,
  [`docs/api/pair-uri-vectors.json`](api/pair-uri-vectors.json).

### Errors

Every call returns `jonggrang_sdk::Error`. Show its text to the user.

| Variant | When |
|---|---|
| `NotPaired` | the host does not know this device, or its pairing expired: pair again |
| `Revoked` | the host revoked the device, or its pairing expired while connected |
| `ModeTooLow` | a write tool or the terminal on a `read-only` device |
| `ModeChanged` | the host changed the mode: reconnect |
| `HostStopped` | the host daemon stopped |
| `PairRefused` | wrong or used code, denied, or no answer in time |
| `VersionMismatch` | the host does not offer this ALPN or MCP version |
| `Unreachable` | dial failed: daemon down, relay unreachable, timeout |
| `Tool` | an operator tool refused (`isError`), such as a denied confirm or a project outside the scope |
| `Cancelled` | a `PairCancel` fired ([Pairing progress and cancel](#pairing-progress-and-cancel)) |
| `Startup` | a stdio operator server could not start and said why ([Stdio transport](#stdio-transport)) |
| `Rpc`, `Protocol`, `Closed`, `Invalid`, `Io` | JSON-RPC error, bad data, stream ended, bad argument, local I/O |

`Error::is_retryable()` is true for `ModeChanged`, `Closed` and
`Unreachable`.

`Error` is `Clone`. `Error::code()` gives a stable machine-readable code
for every variant (`not_paired`, `revoked`, `mode`, `mode_changed`, ...).
For `Error::Tool` and `Error::Rpc` it is the host's code, its `data.code`
(one of `jonggrang_sdk::HOST_CODES`: `not_found`, `refused`,
`confirm_denied`, `confirm_timeout`, `confirm_nobody`, `not_running`,
`unsupported`, `mode`, `invalid_args`, `conflict`, `busy`, `internal`;
[Operator MCP](operator-mcp.md#granted-mode-error-codes-and-pending-confirms)
says when each occurs), carried in `Tool`'s `code` and `Rpc`'s `host_code`
field. `Tool`'s `detail` is the older, finer `jonggrang.code`
(`project_not_found`, `out_of_scope` …); from an older host that sends
only that, `code` is it mapped onto the same set
(`host_code_of_detail`). Without any host code `code()` is `failed`
(`Tool`) or `rpc` (`Rpc`). After a
`ModeChanged` close, `Error::new_mode()` has the new mode when the host
named it.

`Operator::grant()` / `Operator::mode()` give the mode and scope the host
granted (`initialize`). `Operator::confirms()` is a broadcast receiver of
`ConfirmPending {id, request, tool, why, secs}`: a control-mode call that
waits for the host user's confirm announces itself there before it
returns. `op.api().host_info()` describes the host; the `host` group
(`peer_list`, `tunnel_status`, `autostart_status`, `disk_status`,
`settings_get` …) reads its peers, tunnel, autostart, disk use and settings.
Peers: `peer_list` (with `project`: message counts and shared agents),
`peer_log`, `link_list` and, in control mode, `link_send` to `name@peer`
are generated methods in every SDK (Rust
`op.api().peer_list().project("app")`, TypeScript `peerList`, Python
`peer_list`, C `jg_op_peer_list`). A client reads peer state and messages peers' agents;
it never pairs, revokes or changes a peer's mode or scope
([Peers: Operator API](peers.md#operator-api)).

The TypeScript and Python SDKs have the same pieces:

| | TypeScript | Python |
|---|---|---|
| stable code | `err.errorCode`; the host's `data.code` in `err.hostCode` for `Tool` and `Rpc` (`err.code` stays the numeric close code, `err.toolCode` the older `jonggrang.code`) | `e.error_code`; a `ToolError`'s host code also in `e.code` (the older code in `e.detail`), an `RpcError`'s in `e.host_code` |
| host codes | `HOST_CODES`, `hostCodeOfDetail` | `HOST_CODES`, `host_code_of_detail` |
| latency / keep-alive | `await op.ping()` (the ping tool: `{server_time_ms, version}`), `await op.keepalive()` (the JSON-RPC `ping`) | `await op.ping()`, `await op.keepalive()` |
| new mode after `ModeChanged` | `err.newMode` | `e.new_mode` |
| pairing cancelled | kind `Cancelled` (code `cancelled`) | `Cancelled` |
| granted mode and scope | `op.mode`, `op.grant` | `op.mode`, `op.grant` |
| confirm notices | `op.onConfirmPending(cb)` | `op.on_confirm_pending(cb)` (both return an unsubscribe function) |
| host description | `await op.hostInfo()` | `await op.host_info()` |

The granted mode and scope are undefined (`None`) from a host older than
the `initialize` grant. A tool error without a host code has the code
`failed`.

## API coverage

Both SDKs have a typed call for **every tool** in the
[API reference](api.md), generated from
[docs/api/jonggrang-api.json](api/jonggrang-api.json) by
`python3 crates/jonggrang-sdk/gen/gen_api.py` (`make -C sdk/c api` runs
it too; `--check` exits 1 when the generated files are stale). The
generated files are checked in: `crates/jonggrang-sdk/src/api/generated.rs`,
`sdk/c/src/jg_api.h` and `sdk/c/src/jg_api.c`.

| Group | Tools |
|---|---|
| projects | `projects_list`, `project_open`, `project_clone`, `project_new`, `team_up`, `team_down` |
| sessions | `session_list`, `session_move` |
| board | `team_status`, `task_list`, `task_get`, `task_add`, `task_cancel` |
| agents | `agent_add`, `agent_stop`, `agent_restart`, `agent_prompt` |
| reviews | `review_approve`, `review_reject` |
| planning | `task_retry`, `task_revert`, `task_import`, `memory_search`, `memory_get`, `team_get`, `team_set`, `layout`, `board_hide`, `board_show`, `compact`, `branch`, `report` |
| candi | `workspace_list`, `workspace_focus`, `workspace_close`, `tab_list`, `tab_create`, `tab_close`, `tab_focus`, `tab_rename`, `tab_move`, `layout_get`, `split_resize`, `pane_list`, `pane_read`, `pane_send`, `pane_keys`, `pane_split`, `pane_close`, `pane_focus`, `pane_zoom`, `layout_apply`, `notify`, `notifications`, `mark_seen` |
| watching | `events_wait` |
| files | `diff`, `files_read` |
| raw | `candi_call` (full mode, when the host enables it) |

**Rust.** `op.api().<tool>(required…)` returns a `Call`. Optional
arguments are setters on it, and awaiting it runs the call:

```rust
use jonggrang_sdk::api::{Preset, TaskCancelArgs};

let board = op.api().team_status().await?;               // BoardStatus
let tasks = op.api().task_list().status("review").await?; // Vec<TaskSummary>
op.api().agent_prompt("worker-1", "run the tests").wait(30).await?;
op.api().layout(Preset::Grid, "w1:t1").save(true).await?;
let diff: String = op.api().diff().task("login-form").max_bytes(65536).await?;
// The argument structs work on their own too:
op.run(TaskCancelArgs::new("duplicate", "t7").replaced_by("t3")).await?;
```

- Every tool has an argument struct `<Tool>Args` (`new` takes the required
  arguments, setters the optional ones) that implements `api::Tool`;
  `op.run(args)` calls it. `with_project(p)` fills `project` when it is
  not set.
- Enumerated arguments are enums: `Preset`, `BoardPlacement`,
  `SplitDirection`, `ZoomMode`, `CompactAction`, `BranchAction`.
- Results: a typed struct where the spec gives the shape (`ProjectList`,
  `SessionList`, `BoardStatus`, `Vec<TaskSummary>`, `TaskDetail`,
  `WorkspaceList`, `TabList`, `PaneList` (each pane's `agent` a typed
  `PaneAgent`: id, name, role, harness, status, project), `LayoutInfo`
  (`layout_get`, `split_resize`: a tree of `LayoutNode`s and the preset),
  `EventsPage`, `ReviewQueue` (`review_list`: `Approval`s with their
  `LaneStatus` lanes and reviewer per lane, and the `ReviewerInfo`s),
  `Vec<MemoryHit>` / `MemoryView` (`memory_search`, `memory_get`),
  `AgentLaunch` (`agent_add`, `agent_restart`), `AgentStopped`,
  `PromptResult`, `TaskDetail` (`task_retry`), `TeamConfig` (`team_get`);
  `BoardStatus::approvals` are `Approval`s; `AgentSummary` has the agent's
  pane, current `task`, `harness`, `model`, `effort`, `profile`, `focus`
  and `usage` (`AgentUsage`: tokens and cost); fields the SDK does not know
  yet land in `extra`), `String` for tools that answer plain
  text (`task_add`, review approve/reject, `pane_read`, `diff`, `files_read`, the
  `(ok)` tools), and `serde_json::Value` for the rest.
- Results generated from the spec's `result.schema` (the JSON Schema a
  tool's result has; every object's `title` names its type in all SDKs):
  `files_list` → `FilesList` (`FileEntry`s), `grep` → `GrepResult`
  (`GrepMatch`es), `git_status` → `GitStatus` (`GitFileChange`s),
  `git_log` → `GitLog` (`GitCommit`s), `git_branches` → `GitBranches`
  (`GitBranch`es), `git_diff` → `GitDiff` (`GitDiffFile`s with
  `GitDiffHunk`s), `host_info` → `HostInfo` (`uptime_secs`: null on an OS
  other than Linux and macOS), `session_list` → `SessionList`,
  `session_move` → `SessionMove` (`moved` is a `Value`: true, false or
  `"started"`), `session_create` → `SessionCreated`, `session_rename` →
  `SessionRenamed`, `session_kill` → `SessionKilled`. Optional keys are
  `Option`s; unknown keys land in `extra`. A field of mixed type is a
  `Value`.
- `api::TOOLS` lists every tool with its group, modes, confirm rule and
  arguments (`ToolInfo::get("team_down")`).
- Refusals are errors: `Error::ModeTooLow` for a write tool on a
  read-only device, `Error::Tool` for the rest, such as
  `team_down denied: nobody attached to confirm (…)` when a control-mode
  confirm has nobody to answer it.

**C.** `jg_op_<tool>(c, &args, &text, &len)` for every tool (in
`jg_api.h`, included by `jonggrang.h`), with an args struct
`jg_<tool>_args` (tools without arguments take none). Zero the struct
first: NULL strings and zero fields are not sent.

```c
jg_agent_prompt_args a = {0};
a.agent = "worker-1";
a.text = "run the tests";
a.wait = 30;                  /* integers: sent when nonzero or has_wait is set */
r = jg_op_agent_prompt(&c, &a, &text, &len);

static const char *const keys[] = {"ctrl+c", NULL};   /* string arrays: NULL-terminated */
jg_pane_keys_args k = {0};
k.pane = "w1:p2";
k.keys = keys;
r = jg_op_pane_keys(&c, &k, &text, &len);
```

- Booleans are `JG_TRUE` / `JG_FALSE` (0 is not sent); enumerated
  arguments are strings (the allowed values are in the header comment);
  `candi_call`'s `params_json` is raw JSON.
- A required field left NULL gives `JG_EARG`; a refusal gives `JG_ETOOL`
  with the reason in `text` and the host's `data.code` in
  `c.error_code` ("" from an older host).
- The request is built in the line buffer, so `line_cap` bounds both the
  request and the answer. Still no malloc.
- Long calls raise the receive timeout for that call: `events_wait` and
  `agent_prompt` by their wait, tools that start teams or agents up to
  600 s, and confirm tools to 150 s (the host's `operator.confirm_timeout`
  is 120 s by default).
- `jg_call_begin` / `jg_call_end` build a call with the `jg_jw_*` writer
  for a tool of your own; `jg_op_tool_names` lists every tool.

**Coverage tests.** `crates/jonggrang-sdk/tests/api_coverage.rs` and
`sdk/c/tests/test_api.c` fail when the spec has a tool (or, in Rust, an
argument, mode or confirm rule) the SDK lacks. The Rust test also decodes
every result example in the spec as its typed result and checks that the
generated files match the generator.

Typed results for the agent tools: `agent_transcript` → `TranscriptPage`
(`TranscriptEvent`s), `agent_prompt_list` → `PromptQueue`
(`QueuedPrompt`s), `harness_status` → `HarnessList` (`HarnessInfo`);
`AgentSummary` carries `state`, `state_since` and `needs_input`
(`NeedsInput`: `kind`, `text`, `tool`, `target`, `options`
(`PromptOption`s), `options_source`, `dialog`, `answer_keys` and
`pending`, how many tool calls wait on a permission answer when parallel
calls stack their prompts; `None` before 0.53 or when the hooks name no
tool call ids). `NeedsInput` and `PromptOption` keep fields this SDK does
not know yet in `extra`, as every typed result does. The TypeScript and
Python SDKs return `team_status` as plain JSON, so `pending` (and any newer
field) is there as is. `PromptResult` carries `queued`, `queued_id` and
`position` for a queued `agent_prompt`.

## Examples

The examples live in
[`crates/jonggrang-sdk/examples`](../crates/jonggrang-sdk/examples). They use
jonggrang's own tunnel dir, so a machine that `jonggrang tunnel join`
paired works as is.

```bash
cargo run -p jonggrang-sdk --example status -- pair <ticket> <code> "my laptop"
cargo run -p jonggrang-sdk --example status -- <machine> [project]   # print the board
cargo run -p jonggrang-sdk --example watch -- <machine> task review  # stream events
cargo run -p jonggrang-sdk --example term -- <machine> [session]     # the candi UI
cargo run -p jonggrang-sdk --example lite -- pair <addr> <host-id> <code>  # pair over lite
cargo run -p jonggrang-sdk --example lite -- <machine> [project]     # team_status over lite
cargo run -p jonggrang-sdk --example native -- <machine> <project> info   # grant, push, host_info
cargo run -p jonggrang-sdk --example native -- <machine> <project> stream <pane> <match> [text]  # pane stream
cargo run -p jonggrang-sdk --example native -- stdio <project> info  # a local `jonggrang mcp --operator` child
```

`native` makes the calls a desktop client makes (`info`, `call TOOL
[JSON]`, `raw METHOD [JSON]`, `stream`, `push KINDS WANT…`). The
`native-client-api` e2e scenario drives it. The machine `stdio` uses the
[stdio transport](#stdio-transport) instead of a paired machine:
`$JONGGRANG_BIN` (default `jonggrang` on PATH) in mode `$NATIVE_MODE`
(default the server's), with pane streams over the operator connection.

## Platforms

Pick the transport and the TLS crypto provider with cargo features. The
defaults suit desktops and servers and need nothing but a Rust toolchain on
every target below, with no C cross compiler.

| Platform | Transport | Crate and features | Status |
|---|---|---|---|
| Desktop and server: Linux, macOS and Windows on x86_64, macOS on Apple silicon | iroh, lite | `jonggrang-sdk` (defaults: `tls-auto`, `desktop`, `mdns`, `stdio`) | tested in CI |
| Linux on RISC-V (`riscv64gc`) and ARM (`aarch64`, `armv7`) | iroh, lite | `jonggrang-sdk` (defaults; `tls-auto` uses the pure-Rust provider there), or `default-features = false, features = ["tls-rustcrypto", "mdns"]` on a small board | `cargo check` in CI |
| Android (`aarch64-linux-android`, `x86_64-linux-android`) and iOS (`aarch64-apple-ios`, `aarch64-apple-ios-sim`) | iroh, lite | `jonggrang-sdk`, `default-features = false, features = ["mobile"]` ([below](#mobile-android-and-ios)) | builds in CI (Android with the NDK, iOS on macOS); not yet run on a device |
| ESP32 with ESP-IDF (std), through iroh | iroh, lite | `jonggrang-sdk`, `default-features = false, features = ["tls-rustcrypto"]`; firmware example [`sdk/esp32-iroh`](../sdk/esp32-iroh) | builds for ESP32-C6 and ESP32-S3, not yet run on hardware |
| ESP32 and other microcontrollers, through lite | lite | [`jonggrang-sdk-core`](#core-crate-no_std) (no_std) or the [C SDK](#c-sdk-esp32-and-posix) | available |
| RP2350 (Cortex-M33 or Hazard3 RISC-V) | lite | [`jonggrang-sdk-core`](#core-crate-no_std) (no_std) | experimental |

The features of `jonggrang-sdk`:

| Feature | What it does |
|---|---|
| `tls-auto` (default) | iroh transport. Uses ring as the TLS crypto provider on x86, x86_64, Apple, Windows and Android, as iroh's defaults do, and the pure-Rust provider on other targets. |
| `desktop` (default) | iroh's port mapping (UPnP, NAT-PMP), metrics and fast Apple datapath. Leave it out on small devices. |
| `mdns` (default) | local network discovery: find the host on the LAN by its endpoint id, no internet needed ([below](#local-network-discovery-mdns)). Pure Rust; not part of `tls-rustcrypto`, so embedded builds add it explicitly. |
| `stdio` (default) | the [stdio transport](#stdio-transport): `Operator::stdio` and `OperatorCommand`, a local `jonggrang mcp --operator` child. Spawns processes, so not for mobile or embedded builds. |
| `mobile` | `tls-auto` and `mdns` without `desktop`: for Android and iOS apps ([below](#mobile-android-and-ios)). |
| `tls-rustcrypto` | iroh transport with the pure-Rust provider (RustCrypto, plus QUIC packet protection on AES-128-GCM) on every target. Needs no C compiler, so it suits ESP-IDF. `jonggrang_sdk::rustcrypto_provider()` returns the provider. |
| `tls-ring` | iroh transport with ring on every target. Needs a C compiler for the target. |
| `iroh` | iroh transport alone. Off the ring targets, pass a provider with `Client::with_crypto_provider`. |
| none (`default-features = false`) | Lite transport only, no iroh at all. `Client::pair_lite`, `connect` to lite machines, the operator, terminal and pane streams all work; `pair` by ticket does not. |

### Local network discovery (mDNS)

With the `mdns` feature (in the default set) an iroh client also looks the
host up on the local network by its endpoint id, through iroh's mDNS-like
`irohv1` service ([iroh-mdns-address-lookup](https://docs.rs/iroh-mdns-address-lookup)),
next to the ticket's addresses, the relays and DNS. A paired device then
still finds a host whose LAN address changed since pairing when there is no
internet. The host must announce itself: `jonggrang tunnel up` does by
default ([Finding the host on the LAN](tunnel.md#finding-the-host-on-the-lan-mdns)).
The client only listens; it announces nothing. On a network that drops
multicast it changes nothing. When discovery cannot start at all (a failed
multicast join, an iOS app without the multicast entitlement) the client
logs a `tracing` warning and goes on: it never fails `Client::connect`,
`connect_ticket` or `pair`.

```rust
# fn demo(key: jonggrang_sdk::DeviceKey) {
use jonggrang_sdk::Client;
let client = Client::new(key).with_mdns(false); // off at runtime
assert!(!client.mdns());
# }
```

`Client::mdns()` is true when both the feature and `with_mdns` are on.
On ESP32 ([`sdk/esp32-iroh`](../sdk/esp32-iroh)) it is off: it builds for
the ESP32-C6 (`--features mdns` there) but adds ~300 KB, and the image no
longer fits a 4 MB board's app partition; it has not run on hardware yet.

Without the feature `with_mdns` does nothing and the dependency
(`iroh-mdns-address-lookup`, `swarm-discovery`) is not built. A small Linux
board on RISC-V or ARM adds it to the pure-Rust build:

```toml
jonggrang-sdk = { git = "https://github.com/porcupine-md/jonggrang", default-features = false, features = ["tls-rustcrypto", "mdns"] }
```

For ESP32 through iroh:

```toml
jonggrang-sdk = { git = "https://github.com/porcupine-md/jonggrang", default-features = false, features = ["tls-rustcrypto"] }
tokio = { version = "1", features = ["rt"] }
```

ESP-IDF has no `/etc/resolv.conf` for iroh's DNS resolver to read, so pass
one built on the platform's `getaddrinfo` with
`Client::with_dns_resolver(iroh::dns::DnsResolver::custom(..))`, as n0's
[iroh-esp32-examples](https://github.com/n0-computer/iroh-esp32-examples)
do. Your ESP-IDF project supplies the target, `build-std` and the
partition table.

[`sdk/esp32-iroh`](../sdk/esp32-iroh) is a complete firmware that does all
of this for the ESP32-C6 (RISC-V; the ESP32-S3 with the same code): Wi-Fi
from build variables, the device key and the pairing in NVS, pair once with
a ticket and code, then `team_status` and the `events_wait` stream on the
serial console, through the host's relay. Its host test runs the same code
on a PC against the real host daemon.

**ESP32: iroh or lite?**

| | iroh ([`sdk/esp32-iroh`](../sdk/esp32-iroh), Rust) | lite ([C SDK](#c-sdk-esp32-and-posix) or [`jonggrang-sdk-core`](#core-crate-no_std)) |
|---|---|---|
| Reaches the host | from anywhere, through a relay; no open port on either side | over the LAN or a VPN: the host's lite port (7394) must be reachable |
| RAM | a few hundred KB (QUIC, TLS, relay client); tight on chips without PSRAM such as the C6 | ~2 KB of state plus your buffers |
| Chips and frameworks | ESP-IDF (std) on ESP32-C6 and ESP32-S3 only (the C3 has no atomics: use lite there) | any ESP32 (ESP-IDF or Arduino), RP2350, anything with a TCP socket |
| Terminal stream | no (operator calls only in the example; the SDK has it) | no |
| Build | `esp` toolchain, `build-std`, ESP-IDF download (~2 GB, minutes) | the ESP-IDF or Arduino toolchain you already have |

Pick iroh when the device must reach a host on another network with nothing
to configure; pick lite for small chips, Arduino, battery devices, or a
device on the host's own LAN.

### Mobile: Android and iOS

Mobile apps use the `mobile` feature set: the iroh transport with
`tls-auto` (ring on both platforms; the NDK and Xcode supply the C
compiler) and `mdns`, without `desktop`. That keeps out iroh's fast Apple
datapath, which looks up private `sendmsg_x`/`recvmsg_x` symbols at run
time (an App Store review risk), and port mapping, which is of little use
from a phone.

```toml
jonggrang-sdk = { git = "https://github.com/porcupine-md/jonggrang", default-features = false, features = ["mobile"] }
```

Build for Android with [cargo-ndk](https://github.com/bbqsrc/cargo-ndk) and
the Android NDK (API 24 or later), as CI does:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo ndk -t arm64-v8a -t x86_64 -P 24 -o app/src/main/jniLibs build --release
```

cargo-ndk also copies `libiroh.so` and `libiroh_relay.so` (iroh declares a
`cdylib`); your library does not load them, so leave them out of the APK.
For iOS, build on macOS with Xcode (ring and blake3 compile C against the
iOS SDK) for `aarch64-apple-ios` and `aarch64-apple-ios-sim`, combine the
two static libraries with `xcodebuild -create-xcframework`, and link the
`Security`, `SystemConfiguration` and `CoreFoundation` frameworks.

**One tokio runtime per app.** Keep one multi-thread runtime alive for the
app's lifetime (for example in a `OnceLock<tokio::runtime::Runtime>` owned
by your binding) and run every `Client` and `Session` call on it. A runtime
per call tears down the iroh endpoint and its connections when it drops.

**mDNS on iOS.** The SDK's discovery opens its own UDP socket and joins the
multicast group 224.0.0.251:5353; it does not use Bonjour. The app needs:

- the `com.apple.developer.networking.multicast` entitlement, which Apple
  grants on request (a form; allow time for review);
- `NSLocalNetworkUsageDescription` in Info.plist: the text of the
  local-network permission prompt the user sees;
- `NSBonjourServices` in Info.plist listing `_irohv1._udp`.

Without the entitlement discovery fails, the SDK logs it and connects
through the ticket's addresses and the relays. Ship with
`Client::with_mdns(false)` (or simply tolerate the warning) until Apple
grants it.

**mDNS on Android.** The manifest needs `INTERNET`, `ACCESS_NETWORK_STATE`
and `CHANGE_WIFI_MULTICAST_STATE`, and the app must hold a
`WifiManager.MulticastLock` while it connects or pairs: without it many
devices drop incoming multicast. Rust cannot take the lock (it is a Java
API), so the app takes it around its SDK calls:

```kotlin
val wifi = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
val lock = wifi.createMulticastLock("jonggrang-mdns").apply { setReferenceCounted(true) }
lock.acquire()
try { /* connect or pair through your binding */ } finally { lock.release() }
```

Bindings (UniFFI or a C ABI) are not part of the SDK yet.

## Core crate (no_std)

[`jonggrang-sdk-core`](../crates/jonggrang-sdk-core) is the
transport-independent part of the protocol, `#![no_std]` with `alloc`, for
embedded devices (ESP32, RP2350 and similar) that reach the host over
the lite transport on the LAN or a VPN (an ESP32 on std ESP-IDF can also
use iroh: [`sdk/esp32-iroh`](../sdk/esp32-iroh)). `jonggrang-sdk` and the host use the same types. It is sans-I/O: it
turns messages into bytes and back, and your code moves them over its own
TCP socket.

| Module | What |
|---|---|
| `proto` | `StreamKind` and its ALPNs, `STREAM_HEADER`, the `close` codes |
| `frame` | `[tag][len][payload]` frames (`encode`, `decode`), resize and exit payloads, JSON lines |
| `mode`, `pair`, `term` | `Mode`, `PairRequest` / `PairReply`, `TermRequest` |
| `rpc` | operator JSON-RPC: `Request` (`initialize`, `tool_call`, ...), `Message`, `ToolResult`, the `tools` names, `MCP_VERSIONS` |
| `lite` | the lite handshake (`Initiator` on the device, `Responder` on the host) and the encrypted `Transport` records ([Lite transport](protocol.md#lite-transport-embedded-clients)) |

A device's side of the lite handshake:

```rust
use jonggrang_sdk_core::lite::{take_message, frame_message, Initiator, Record};
use jonggrang_sdk_core::{rpc::Request, frame::to_line, StreamKind, STREAM_HEADER};

let mut hs = Initiator::new(&device_seed, &host_id, random_32_bytes())?;
let mut out = Vec::new();
frame_message(&hs.hello(StreamKind::Operator, 2048)?, &mut out)?;
// send `out`, read one length-prefixed message `msg` back
let mut t = hs.finish(&msg)?;            // Err(Refused { code, reason }) when refused
let mut out = Vec::new();
t.seal_data(STREAM_HEADER, &mut out)?;
t.seal_data(&to_line(&Request::initialize(1, "esp32", "0.1"))?, &mut out)?;
// send `out`; for each message `take_message` finds: t.open(&mut buf[s..e])? -> Record
```

The device seed is the 32-byte ed25519 secret, the same bytes as
`DeviceKey::to_bytes` and jonggrang's `device.key`; the host id is the
ticket's endpoint id. Memory: a handshake is a few hundred bytes of
state, a `Transport` under 100 bytes plus one receive buffer of the
`max record` you announce (1 KiB to 64 KiB).

To check that it still builds without std:

```bash
rustup target add thumbv7em-none-eabihf
cargo build -p jonggrang-sdk-core --target thumbv7em-none-eabihf
```

CI runs this. The lite handshake is tested both sides in one process,
against the `snow` Noise implementation, and against the C SDK through
shared vectors (`sdk/c/tests/lite_vectors.txt`).

## C SDK (ESP32 and POSIX)

[`sdk/c`](../sdk/c) (MIT) is a jonggrang client in portable C99 for
devices that do not run iroh: an ESP32 with ESP-IDF or the Arduino core
(an ESP32 on std ESP-IDF can run iroh instead through
[`sdk/esp32-iroh`](../sdk/esp32-iroh)), or any POSIX machine. It speaks the
[lite transport](protocol.md#lite-transport-embedded-clients) to a host
started with `jonggrang tunnel up --lite` ([Tunnel: lite devices](tunnel.md#lite-devices)):
pairing, then operator calls. Full API and build notes:
[sdk/c/README.md](../sdk/c/README.md).

- **No malloc.** You pass a receive buffer (the largest record plus 2,
  at least 1026 bytes), a send buffer and a line buffer (the largest
  JSON-RPC answer you accept); an answer that does not fit is skipped
  with `JG_ETOOBIG`.
- **Your socket.** A `jg_transport` is four callbacks (connect, send,
  recv with a timeout, close), so the same code runs on lwIP sockets, an
  Arduino `WiFiClient` or POSIX sockets. A `jg_random_fn` supplies the
  handshake's ephemeral key: use the hardware RNG (`esp_fill_random`).
- **Crypto.** The vendored [Monocypher](https://monocypher.org) 4.0.2
  (CC0 or BSD-2) for X25519, ChaCha20-Poly1305, SHA-512 and the ed25519
  base point, and a small SHA-256. All of it sits behind `src/jg_crypto.h`:
  build with `-DJG_CRYPTO_CUSTOM` to use mbedTLS or an accelerator instead.
- **Calls.** `jg_pair`, `jg_operator_open`, `jg_op_<tool>` for every
  operator tool ([API coverage](#api-coverage)), `jg_call` (any tool by
  name) and the shortcuts `jg_team_status`, `jg_task_list`, `jg_reviews`,
  `jg_review_approve`, `jg_review_reject` and `jg_events_wait`; a minimal
  JSON writer and path reader (`jg_json_get(text, len, "0.id", &v)`) for
  the results.

```c
jg_client_init(&c, &io, rng, NULL, seed, host_id, rx, sizeof rx, tx, sizeof tx, line, sizeof line);
jg_pair(&c, "192.168.1.10", 7394, "ABCD-EFGH", "esp32", mode, sizeof mode, NULL); /* once */
jg_operator_open(&c, "192.168.1.10", 7394, "esp32-status");
jg_reviews(&c, NULL, &text, &len);
jg_close(&c);
```

**Footprint** (measured with `-Os`, gc-sections, on x86-64; Xtensa is of
the same order): about 46 KB of code and 6 KB of constants, of which
Monocypher is 33 KB. RAM: `jg_client` is 496 bytes plus your buffers
(the ESP32 examples use 2 KiB + 1 KiB + 6 KiB), no heap, and about 2 KB of
stack at the deepest call (the handshake). `make -C sdk/c size` prints
the size of the POSIX example.

**Wiring an ESP32**: nothing but power over USB. The examples use the
BOOT button (GPIO 0 to ground when pressed, internal pull-up) to approve
the oldest review; for an external button, wire it between any free GPIO
and GND and set that GPIO (`CONFIG_JG_BUTTON_GPIO` or `BUTTON`). The
serial console (115200 baud) shows the status.

| Example | What |
|---|---|
| [`examples/posix`](../sdk/c/examples/posix) | `jg-posix`: pair, status, reviews, approve, reject, events, any tool, and `tour` (one `jg_op_*` call per API group), from a PC; the integration tests drive it |
| [`examples/esp-idf`](../sdk/c/examples/esp-idf) | ESP-IDF 5.x: Wi-Fi, pairs on first boot, prints the board every 30 s, the button approves the oldest review (`idf.py menuconfig` → jonggrang) |
| [`examples/arduino`](../sdk/c/examples/arduino/jonggrang_status) | the same on the Arduino core; `sdk/c` is an Arduino library (`library.properties`) |

Tests: `make -C sdk/c test` builds with `-std=c99 -Wall -Wextra -Werror`,
checks the handshake against the vectors shared with `jonggrang-sdk-core`,
checks that every tool in the API spec has a wrapper and that the wrappers
build the requests the spec names (`tests/test_api.c`), and runs
`jg-posix` against a real lite listener in a sandbox (pair, calls, revoke;
`crates/jg-cli/tests/sdk_c.rs`; `jg-posix tour` in each mode, with an
operator server that follows the spec: `crates/jonggrang-sdk/tests/c_api.rs`). CI builds only the POSIX
side; the ESP examples build where their toolchain is installed.

## TypeScript SDK

[`sdk/ts`](../sdk/ts) is the npm package `jonggrang-sdk` (not published
yet). It is ESM with type declarations and runs in browsers, Node >= 20,
Bun and Deno. Its only dependencies are `@noble/curves`, `@noble/ciphers`
and `@noble/hashes`. It talks to a host started with
`jonggrang tunnel up --lite` ([Tunnel: lite devices](tunnel.md#lite-devices))
over TCP (`HOST:PORT`, through `node:net`) or a WebSocket
(`ws://HOST:PORT/jonggrang-lite/1`, which works in browsers too).

```ts
import { Client } from "jonggrang-sdk";
import { FileStore } from "jonggrang-sdk/node"; // browsers: IndexedDbStore, LocalStorageStore

// device.key is a private key: keep the store outside any repository.
const store = new FileStore(`${process.env.HOME}/.config/my-tool`);
const client = new Client(await store.loadOrCreateKey());
await store.saveMachine(await client.pairLite(addr, hostId, code, "laptop")); // once
const op = await (await client.connect(await store.machine("laptop"))).operator();
console.log(await op.teamStatus({ project: "app" }));
for await (const ev of op.events({ kinds: ["task"] })) console.log(ev);
```

Every spec tool has a typed method (`task_add` becomes `taskAdd`),
generated into `src/tools.gen.ts` by `npm run gen`. Tools with a `result.schema` in
the spec resolve to generated interfaces named after its titles
(`gitStatus()` → `GitStatus`, `hostInfo()` → `HostInfo` …, the same names as
the Rust SDK); the others to `JsonValue` or `string`. `npm run build`
fails while that file is out of date with the spec. Errors are
`JonggrangError` values whose `kind` mirrors the Rust SDK's variants.
Granted mode, error codes, confirm notices and `hostInfo()`:
[Errors](#errors). `pairLite` and `pairFromUri` take `{onProgress, signal}`
([Pairing progress and cancel](#pairing-progress-and-cancel)); a machine
paired from an iroh URI with lite addresses keeps them in `lite`, and
`connect` reaches the host over them.
`client.connectWith(transport, hostId)` accepts any `ClientTransport`,
which is where iroh in wasm will plug in. The package's
[README](../sdk/ts/README.md) covers the stores, events and the examples
(a Node status script and a browser page).

### TypeScript over stdio

In Node, `spawnOperator` from `jonggrang-sdk/node` runs
`jonggrang mcp --operator` as a child process and speaks JSON-RPC on its
stdin and stdout, like the Rust SDK's [stdio transport](#stdio-transport).
It needs no pairing and no tunnel.

```ts
import { spawnOperator } from "jonggrang-sdk/node";

const op = await spawnOperator({ mode: "read-only", projects: ["/home/me/code/app"] });
for await (const ev of await op.paneStream("w1:p2")) console.log(ev.kind); // snapshot, data, resize, … exit
for await (const ev of op.events({ kinds: ["task"] })) console.log(ev);    // pushed
op.close(); // closes stdin; kills the child if it does not exit
```

- `mode`, `session`, `projects`, `allowSessions` and `root` become the
  server's flags. `command` and `args` run something else, such as
  `ssh host jonggrang mcp --operator`.
- It opts in to push at `initialize`. `op.events(...)` then runs over
  `events/subscribe` with the same options and callbacks, and
  unsubscribes when the loop ends. Aborting a call sends
  `notifications/cancelled`
  ([Concurrent calls and cancel](operator-mcp.md#concurrent-calls-and-cancel)).
- `op.paneStream(pane, {scrollbackLines, signal})` watches a pane over
  `pane/subscribe`
  ([Pane streams](operator-mcp.md#pane-streams-panesubscribe)). It yields
  `PaneEvent`s, the Rust pane stream's events: `snapshot`, `data`
  (`Uint8Array`), `resize`, then `exit` or `lagged`. A host `error` throws
  `Refused`. Closing the stream sends `pane/unsubscribe`.
- If the child fails, the error includes its exit status and the tail of
  its stderr.

Tests: run `npm test` in `sdk/ts`, after `cargo build -p jg-cli`. It
checks the handshake against `sdk/c/tests/lite_vectors.txt` and the spec
coverage. It also starts a real host in a temporary HOME and XDG sandbox:
the tunnel daemon from `crates/jg-tunnel/examples/lite_host.rs` and a
private candi server. Against it, it pairs over TCP and WebSocket and
checks `team_status`, `task_add`, the read-only refusal, a mode change and
a revoke. `test/stdio.test.mjs` runs the stdio operator against a fake
server (`test/fake-operator.mjs`). It checks push events, pane streams,
cancel, out-of-order replies and that the child is killed.

## Python SDK

[`sdk/python`](../sdk/python) is the package `jonggrang-sdk`, imported as
`jonggrang_sdk` (not on PyPI yet). It needs Python 3.9 or newer and one
dependency, `cryptography`. It has an `asyncio` API (`Client`, `Operator`)
and a blocking one (`SyncClient`, `SyncOperator`). It talks to a host
started with `jonggrang tunnel up --lite`
([Tunnel: lite devices](tunnel.md#lite-devices)) over TCP (`HOST:PORT`)
or a WebSocket (`ws://HOST:PORT`, path `/jonggrang-lite/1`).

```bash
pip install -e sdk/python
```

```python
import asyncio
from jonggrang_sdk import Client

async def main():
    c = Client.from_dir("~/.config/my-app/jonggrang")   # device.key + machines.json
    m = await c.pair_lite("192.168.1.5:7394", HOST_ID, "ABCD-EFGH", "my script")  # once
    async with await c.operator(m.name, project="app") as op:
        print(await op.team_status())
        async for ev in op.events(kinds=["task", "review"]):   # long-polls events_wait
            print(ev["kind"], ev.get("task"))

asyncio.run(main())
```

The same call, blocking:

```python
from jonggrang_sdk import SyncClient

with SyncClient.from_dir("~/.config/my-app/jonggrang") as c:
    op = c.operator(HOST_ID, project="app")
    print(op.team_status())
    op.close()
```

Tools with a `result.schema` in the spec return a `TypedDict` named after
its title (`git_status()` → `GitStatus`, `host_info()` → `HostInfo` …, the
same names as the Rust SDK; a plain `dict` at runtime, exported from
`jonggrang_sdk`, `RESULT_TYPES` maps tool → type name); the others `Any`.
Every spec tool has a typed method with a `TypedDict` of its parameters
and the spec's text as its docstring, generated into
`src/jonggrang_sdk/_tools.py` by `python3 scripts/gen.py`; `call(name,
arguments)` reaches tools newer than the SDK. `events()` keeps
`op.cursor` for resuming after a reconnect and yields `{"kind": "reset"}`
when the host forgot it. `FileStore(dir)` keeps `device.key` (the ed25519
seed as hex) and `machines.json`, both 0600, in the Rust SDK's layout, and
refuses a key file that others can read; `MemoryStore()` keeps them in
memory. Errors are `JonggrangError` subclasses (`NotPaired`, `Revoked`,
`ModeTooLow`, `ModeChanged`, `HostStopped`, `PairRefused`, `ToolError`,
`RpcError`, `Unreachable`, `Closed`, `Cancelled`, …) that mirror the Rust SDK's
variants, and `with_backoff(fn)` retries the retryable ones. Granted mode,
`error_code`, `on_confirm_pending` and `host_info()`: [Errors](#errors).
`pair_lite` and `pair_from_uri` take `on_progress` and `cancel`
([Pairing progress and cancel](#pairing-progress-and-cancel)); a machine
paired from an iroh URI with lite addresses keeps them in `lite`, and
`operator` reaches the host over them. The package's
[README](../sdk/python/README.md) covers the stores, the transport
interface and the full error table.

### Python over stdio

`spawn_operator` runs `jonggrang mcp --operator` as an asyncio subprocess
and speaks JSON-RPC on its stdin and stdout, like the Rust SDK's
[stdio transport](#stdio-transport). It needs no pairing and no tunnel.

```python
from jonggrang_sdk import spawn_operator

async with await spawn_operator(mode="read-only", projects=["/home/me/code/app"]) as op:
    async with await op.pane_stream("w1:p2") as pane:
        async for ev in pane:               # PaneEvent: snapshot, data, resize, … exit
            print(ev.kind)
    async for ev in op.events(kinds=["task"]):  # pushed
        print(ev)
```

- `mode`, `session`, `projects`, `allow_sessions` and `root` become the
  server's flags. `command` and `args` run something else.
- It opts in to push (`push=True`, the default). `op.events(...)` then runs
  over `events/subscribe` and unsubscribes when the loop ends. Cancelling
  a call sends `notifications/cancelled`.
- `op.pane_stream(pane, scrollback_lines=None)` returns a `PaneStream` of
  `PaneEvent`s (`kind`, `snapshot`, `data`, `cols`, `rows`), the Rust pane
  stream's events. A host `error` raises `Refused`. `close()` sends
  `pane/unsubscribe`.
- `close()` closes stdin and kills the child if it is still running after
  `kill_after` seconds. If the child fails, the `Closed` error includes its
  exit status and the tail of its stderr.

The blocking `SyncOperator` has no stdio constructor or pane stream yet.

Tests: after `cargo build -p jg-cli`, run
`python3 -m venv .venv && .venv/bin/pip install -e ".[test]" && .venv/bin/python -m pytest -q`
in `sdk/python`. They check the handshake against
`sdk/c/tests/lite_vectors.txt`, the constants against the spec, and that
every spec tool has a typed async and sync method (stale `_tools.py`
fails). They also start a real host, `crates/jg-tunnel/examples/lite_host.rs`,
in a temporary HOME and XDG sandbox, and pair over TCP and WebSocket to
check `team_status`, `task_add`, concurrent calls, the read-only refusal,
a mode change and a revoke. The stdio tests in `tests/test_unit.py` run
`spawn_operator` against a fake server (`tests/fake_operator.py`).

## Versioning

- The crate version follows jonggrang's version. It speaks client
  protocol 1 (`jonggrang_sdk::PROTOCOL_VERSION`). Within protocol 1,
  hosts only add things (see
  [Versions and compatibility](protocol.md#versions-and-compatibility)), so
  a newer host works with an older SDK. The SDK ignores frame tags and
  fields it does not know.
- If protocol 2 ships, the SDK will dial the `/2` ALPNs first and fall back
  to `/1`. Until then, a host that refuses a `/1` ALPN gives
  `VersionMismatch`.
- The operator API's own version is MCP's `protocolVersion`. The SDK
  offers `2025-06-18` and accepts any version in `MCP_VERSIONS`.

## Publishing

`jonggrang-sdk` depends only on published crates: iroh, tokio, serde,
serde_json, data-encoding, thiserror, futures-core and
`jonggrang-sdk-core`, which holds the wire protocol's types and framing.
The tests use the host daemon from the unpublished `jg-tunnel` crate as a
path dev-dependency, which
`cargo publish` drops. Run `cargo publish -p jonggrang-sdk` from the
workspace root, after `cargo publish -p jonggrang-sdk-core` (same
version).

## Tests

One end-to-end run covers the whole family against one real sandboxed
host: `jonggrang e2e run sdk` ([e2e](e2e.md)) pairs the Rust SDK
(iroh and lite), the C SDK, TypeScript (lite WebSocket), Python (lite TCP)
and the ESP32 firmware's PC build (iroh), then checks `team_status`,
`task_add`, events, the read-only refusal and revoke on each. CI also runs
the TypeScript and Python test suites.

`cargo test -p jonggrang-sdk` runs the real host daemon in-process with
relays off. A small stand-in operator server (python3) answers the
operator stream, and a shell answers the term stream. The tests cover
pairing, the store, every typed method's arguments, concurrent calls, the
event stream, read-only refusals, unpaired and revoked devices, and the
terminal's input, output, resize and exit. `tests/api_host.rs` runs the
generated API against an operator server that follows the API spec: at
least one call per group, the arguments the host sees, typed results, the
read-only refusals and the control-mode confirm denial;
`tests/api_coverage.rs` is the [coverage test](#api-coverage).
