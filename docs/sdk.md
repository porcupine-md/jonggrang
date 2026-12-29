# SDKs

An SDK lets you write your own jonggrang client, such as a bot, a dashboard,
a phone app or a script that watches a team. It speaks
[client protocol 1](protocol.md) to a host's tunnel daemon
(`jonggrang tunnel up`, see [Tunnel](tunnel.md)). Through it you can pair a
device, drive projects, boards, reviews and candi through the
[operator API](operator-mcp.md), and open the candi UI as a terminal.

| SDK | Status |
|---|---|
| Rust: [`jonggrang-sdk`](../crates/jonggrang-sdk) | available |
| Rust, `no_std` core for embedded devices: [`jonggrang-sdk-core`](../crates/jonggrang-sdk-core) ([below](#core-crate-no_std)) | available (protocol types and the lite handshake; no host listener yet) |
| C (ESP-IDF, Arduino) | planned |
| TypeScript (browser and Node, over iroh's wasm build) | planned |
| Python | planned |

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
  device's mode. Its typed methods return each tool's JSON document
  unchanged:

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
- **`Session::terminal(cols, rows)`** (or `terminal_with` for a candi
  session and `$TERM`) returns a `Terminal`. Use `write` for keyboard bytes,
  `read` for `TermEvent::Output` and `TermEvent::Exit`, and `resize`. Use
  `split` to get halves for two tasks, and `detach` to leave. The candi
  session keeps running.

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
| `Rpc`, `Protocol`, `Closed`, `Invalid`, `Io` | JSON-RPC error, bad data, stream ended, bad argument, local I/O |

`Error::is_retryable()` is true for `ModeChanged`, `Closed` and
`Unreachable`.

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
```

## Core crate (no_std)

[`jonggrang-sdk-core`](../crates/jonggrang-sdk-core) is the
transport-independent part of the protocol, `#![no_std]` with `alloc`, for
embedded devices (ESP32 and similar) that reach the host over the LAN or a
VPN. `jonggrang-sdk` and the host use the same types. It is sans-I/O: it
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

CI runs this. The C SDK (ESP-IDF, Arduino) and the host's lite listener
are the next steps; until then the lite handshake is tested on the PC, both
sides in one process and against the `snow` Noise implementation.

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

`cargo test -p jonggrang-sdk` runs the real host daemon in-process with
relays off. A small stand-in operator server (python3) answers the
operator stream, and a shell answers the term stream. The tests cover
pairing, the store, every typed method's arguments, concurrent calls, the
event stream, read-only refusals, unpaired and revoked devices, and the
terminal's input, output, resize and exit.
