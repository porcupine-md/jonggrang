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
serde_json, data-encoding, thiserror and futures-core. It implements the
wire protocol itself. The tests use the host daemon from the
unpublished `jg-tunnel` crate as a path dev-dependency, which
`cargo publish` drops. Run `cargo publish -p jonggrang-sdk` from the
workspace root.

## Tests

`cargo test -p jonggrang-sdk` runs the real host daemon in-process with
relays off. A small stand-in operator server (python3) answers the
operator stream, and a shell answers the term stream. The tests cover
pairing, the store, every typed method's arguments, concurrent calls, the
event stream, read-only refusals, unpaired and revoked devices, and the
terminal's input, output, resize and exit.
