# jonggrang-sdk for Python

Drive a jonggrang host from Python: pair a device, then call every
operator tool (projects, boards, tasks, reviews, agents, panes, events) as
typed methods. It speaks the **lite** transport, TCP or WebSocket with
`Noise_IK_25519_ChaChaPoly_SHA256`, to `jonggrang tunnel up --lite`. Use it
on a LAN or a VPN.

- Python 3.9 or newer, one dependency: `cryptography`.
- An `asyncio` API (`Client`, `Operator`) and a blocking one (`SyncClient`,
  `SyncOperator`).
- One typed method per tool, generated from
  [docs/api/jonggrang-api.json](../../docs/api/jonggrang-api.json) with a
  `TypedDict` of its parameters and the spec's text as its docstring. Raw
  `call(name, arguments)` reaches tools newer than the SDK.
- Typed errors that mirror the Rust SDK.

The package name is `jonggrang-sdk` and the import is `jonggrang_sdk`. It
is not on PyPI yet, so install it from this directory:

```bash
pip install ./sdk/python
```

## Pair and call

On the host, run `jonggrang tunnel up --lite 0.0.0.0:7394` once, then
`jonggrang tunnel pair --lite --mode control`. It prints the host id, the
lite addresses and a one-time code.

```python
import asyncio
from jonggrang_sdk import Client

HOST_ID = "a09aa5f4…"          # from `jonggrang tunnel pair --lite`

async def main():
    c = Client.from_dir("~/.config/my-app/jonggrang")   # device.key + machines.json
    m = await c.pair_lite("192.168.1.5:7394", HOST_ID, "ABCD-EFGH", "my script")
    print("paired as", m.mode)

    async with await c.operator(m.name, project="app") as op:
        print(await op.team_status())
        print(await op.task_add("Add a login form", id="login-form", paths=["src/login/**"]))
        async for ev in op.events(kinds=["task", "review"]):
            print(ev["kind"], ev.get("task"))

asyncio.run(main())
```

Use `ws://192.168.1.5:7394` as the address to go through the WebSocket
upgrade (`/jonggrang-lite/1`) instead of raw TCP.

The same code, blocking:

```python
from jonggrang_sdk import SyncClient

with SyncClient.from_dir("~/.config/my-app/jonggrang") as c:
    op = c.operator(HOST_ID, project="app")
    print(op.task_list())
    op.close()
```

## On the same machine: stdio

`spawn_operator` runs `jonggrang mcp --operator` as a child process
(asyncio subprocess) and speaks JSON-RPC on its stdin and stdout. It needs
no pairing and no tunnel.

```python
import asyncio
from jonggrang_sdk import spawn_operator

async def main():
    async with await spawn_operator(mode="read-only", projects=["/home/me/code/app"]) as op:
        print(await op.team_status())
        async with await op.pane_stream("w1:p2", scrollback_lines=500) as pane:
            async for ev in pane:  # snapshot, data, resize, then exit or lagged
                if ev.kind == "data":
                    print(ev.data)
        async for ev in op.events(kinds=["task"]):  # pushed, not polled
            print(ev)

asyncio.run(main())
```

- **Options**: `command` (default `jonggrang`), `mode`, `session`,
  `projects`, `allow_sessions` and `root` become the server's flags.
  `args` replaces the whole argument list, for example
  `spawn_operator("ssh", ["host", "jonggrang", "mcp", "--operator"])`.
  Other options are `cwd`, `env`, `client_name` and `kill_after`.
- **Events**: `spawn_operator` opts in to server push (`push=False` turns
  it off; `Operator.start(stream, push=True)` does the same on any stream).
  When the host grants push (`op.push_events`), `op.events(...)` runs over
  `events/subscribe` and unsubscribes when the loop ends. Cancelling a call
  (cancelling its task, or a timeout) sends `notifications/cancelled`,
  which ends a pending `events_wait` on the host.
- **Pane streams**: `op.pane_stream(pane, scrollback_lines=None)` returns a
  `PaneStream` of `PaneEvent`s (`kind`, `snapshot`, `data`, `cols`,
  `rows`), the same events as the Rust SDK's pane stream. A host error
  raises `Refused`. `close()` or leaving `async with` sends
  `pane/unsubscribe`. Watching is view-only: type with `pane_send` /
  `pane_keys`. `op.pane_streams` says whether the host serves pane streams.
- **Close**: `op.close()` closes the child's stdin, fails pending calls
  with `Closed`, and kills the child if it is still running after
  `kill_after` seconds (default 2). If the child fails, the `Closed` error
  includes its exit status and the tail of its stderr. A missing program
  raises `Unreachable`.

## The pieces

| Piece | What |
|---|---|
| `Client(store)`, `Client.from_dir(dir)` | the device key and saved hosts; `pair_lite`, `operator`, `operator_lite` |
| `FileStore(dir)` | `device.key` (the ed25519 seed as hex, 0600) and `machines.json` (0600): the Rust SDK's and `jonggrang tunnel join`'s layout. A key file that others can read is refused. |
| `MemoryStore()` | the key and hosts in memory |
| `Operator` | one operator stream: `initialize` on open, calls multiplexed by id (`asyncio.gather` works), `call`, `call_json`, `tools_list`, `ping`, `with_project(p)`, `events(...)`, and the 53 generated tool methods |
| `spawn_operator(...)`, `StdioStream`, `operator_args` | the operator over stdio of a spawned `jonggrang mcp --operator` |
| `PaneStream`, `PaneEvent` | a pane watched over the operator connection (`op.pane_stream`) |
| `SyncClient`, `SyncOperator` | the same on a private event-loop thread |
| `LiteAddr` | `HOST[:PORT]` or `ws://HOST[:PORT][/path]` |
| `Link`, `TcpLink`, `WebSocketLink`, `ByteStream`, `LiteStream` | the transport interface: pass `Client(connect=...)` to dial a lite address your own way, or run `Operator.start(stream)` on any `ByteStream` |
| `jonggrang_sdk.lite` | the sans-I/O Noise handshake and records |

`events()` long-polls `events_wait` (over stdio with push, it subscribes). It keeps `op.cursor`, so you can resume
after a reconnect, and it yields `{"kind": "reset"}` when the host forgot
the cursor. Then refresh what you show. `events_wait` needs candi running
on the host.

## Errors

Every error is a `JonggrangError`. Show `str(e)`: it carries the host's
reason.

| Error | When | `retryable` |
|---|---|---|
| `NotPaired` | not on the host's allowlist, or the pairing expired | no |
| `Revoked` | revoked while connected (close code 2) | no |
| `ModeTooLow` | e.g. a write tool on a read-only device | no |
| `ModeChanged` | the host changed the device's mode (code 3): reconnect | yes |
| `HostStopped` | the daemon stopped (code 4): retry with backoff | no |
| `PairRefused` | wrong, expired or used code, or denied | no |
| `ToolError` | a tool answered `isError: true` (`.tool`, `.message`) | no |
| `RpcError` | a JSON-RPC error (`.code`) | no |
| `Unreachable`, `Closed` | dial failed or timed out; the stream ended | yes |
| `Refused`, `VersionMismatch`, `ProtocolError`, `InvalidError` | other refusals, old or new host, bad bytes, bad argument | no |

Every error has `e.error_code`, a stable machine-readable code
(`not_paired`, `mode_changed`, `unreachable`, ...); a `ToolError` carries
the host's code in `.code` (`confirm_denied`, `project_not_found`,
`unknown_tool`, ...; `error_code` is `failed` when the host sent none).
`ModeChanged.new_mode` is the new mode when the host named it. `Cancelled`
is a pairing cancelled by its `cancel` event.

`op.mode` / `op.grant` are the mode and scope the host granted (`None` from
older hosts); `op.on_confirm_pending(cb)` calls `cb({id, request, tool, why,
secs})` when a control-mode call starts waiting for the host user's confirm;
`op.call_raw(name, args)` returns the raw result with its `jonggrang`
extras; `await op.host_info()` describes the host.

`pair_lite(…, on_progress=cb, cancel=event)` (also `pair_from_uri`) calls
`cb(state, detail)` with `connecting`, `waiting_for_approval`, then
`approved`, `denied` or `expired`; setting `event` raises `Cancelled`. A
`Machine` with transport `iroh` may list `lite` addresses, which
`Client.operator` tries in order; an iroh pairing URI with `addr`/`ws`
parameters pairs over those and saves such a machine.

`with_backoff(fn)` retries the retryable ones and `HostStopped` with
exponential backoff and jitter.

## Develop

```bash
cargo build -p jg-cli                     # the host's operator server
cd sdk/python
python3 -m venv .venv && .venv/bin/pip install -e ".[test]"
.venv/bin/python -m pytest -q
python3 scripts/gen.py                    # after docs/api/jonggrang-api.json changes
```

- `tests/test_unit.py` checks the lite handshake and records byte for byte
  against [sdk/c/tests/lite_vectors.txt](../c/tests/lite_vectors.txt). It
  also checks the constants against the spec's `protocol` and that every
  spec tool has a typed async and sync method. It fails when `_tools.py` is
  stale.
- `tests/test_integration.py` runs a real host,
  `crates/jg-tunnel/examples/lite_host.rs` (the tunnel daemon in-process,
  lite on `127.0.0.1:0`, the real `jonggrang mcp --operator`), in a
  sandbox `HOME` and XDG with a temporary project. It covers: pairing
  (approved, denied, a used code), team_status, task_add, ten concurrent
  calls, a read-only device over WebSocket, mode change and revoke.

Protocol details: [docs/build-a-client.md](../../docs/build-a-client.md),
[docs/protocol.md](../../docs/protocol.md), [docs/api.md](../../docs/api.md).
