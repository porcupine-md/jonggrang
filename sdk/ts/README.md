# jonggrang-sdk (TypeScript)

A TypeScript client for jonggrang hosts: pairing and the full operator API
over the **lite** transport (TCP or WebSocket, encrypted with
`Noise_IK_25519_ChaChaPoly_SHA256`). It runs in browsers, Node >= 20, Bun
and Deno. It is ESM with type declarations, and its only dependencies are
the audited `@noble/curves`, `@noble/ciphers` and `@noble/hashes`.

The protocol is described in [Build a client](../../docs/build-a-client.md)
and [the API spec](../../docs/api/jonggrang-api.json). The other SDKs are
listed in [docs/sdk.md](../../docs/sdk.md).

## Install and build

The package is not published yet. Build it from this directory:

```bash
npm ci
npm run build      # checks the generated tool methods against the spec, then runs tsc into dist/
npm test           # unit tests and the integration test against a real host
```

## Use

On the host, start lite and offer a pairing:

```bash
jonggrang tunnel up --lite 0.0.0.0:7394
jonggrang tunnel pair --lite --mode control   # prints the host id, addresses and a code
```

On the device:

```ts
import { Client } from "jonggrang-sdk";
import { homedir } from "node:os";
import { join } from "node:path";
import { FileStore } from "jonggrang-sdk/node"; // browsers: IndexedDbStore or LocalStorageStore

// device.key is a private key: keep the store outside any repository.
const store = new FileStore(join(homedir(), ".config", "my-tool"));
const client = new Client(await store.loadOrCreateKey(), { clientName: "my tool" });

// Once: wait for the host user to approve, then keep the result.
const machine = await client.pairLite("192.168.1.5:7394", hostId, code, "laptop");
await store.saveMachine(machine);

// Later:
const session = await client.connect(await store.machine("laptop"));
const op = (await session.operator()).withProject("/home/me/code/app");
await op.taskAdd({ id: "login-form", title: "Login form", paths: ["src/login/**"] });
console.log(await op.teamStatus());

for await (const ev of op.events({ kinds: ["task", "review"] })) {
  console.log(ev.kind, ev);
}
op.close();
```

- **Addresses**: `HOST[:PORT]` or `tcp://…` dial TCP (Node, Bun and Deno,
  through `node:net`). `ws://HOST:PORT/jonggrang-lite/1` or `wss://…` use a
  WebSocket, which works in browsers and in Node 22 and later. On Node 20,
  pass the `ws` package as `new Client(key, { WebSocket })`.
- **Tools**: every operator tool in the spec has a typed method
  (`task_add` becomes `taskAdd(args)`). It is generated into
  `src/tools.gen.ts` by `npm run gen`. `op.call(name, args)` calls any
  tool. JSON tools return parsed JSON and text tools return a string.
- **Concurrency**: calls on one operator stream may run at the same time,
  because replies are matched by id. `session.operator()` opens another
  stream.
- **Events**: `op.events({cursor, kinds, project, signal, onCursor,
  onReset})` loops `events_wait`. Persist the cursor with `onCursor` to
  resume after a reconnect.
- **Keys and storage**: `DeviceKey` holds the device's ed25519 seed, and
  `key.id` is what the host allowlists. Built-in stores are
  `MemoryStore`, `LocalStorageStore`, `IndexedDbStore` and the Node
  `FileStore`, whose 0600 files use the same layout as jonggrang's tunnel
  dir. For another store, subclass `Store` and implement its four methods.
- **Errors**: every failure throws a `JonggrangError` whose `kind`
  mirrors the Rust SDK: `NotPaired`, `Revoked`, `ModeTooLow`,
  `ModeChanged`, `HostStopped`, `PairRefused`, `Refused`,
  `VersionMismatch`, `Unreachable`, `Tool`, `Rpc`, `Protocol`, `Closed`,
  `Invalid`, `Io` or `Cancelled`. `err.retryable` is true for
  `ModeChanged`, `Closed` and `Unreachable`. `err.errorCode` is a stable
  machine-readable code (`not_paired`, `mode_changed`, ...; for `Tool` the
  host's code such as `confirm_denied` or `project_not_found`, also in
  `err.toolCode`). After a `ModeChanged` close, `err.newMode` is the new
  mode when the host named it.
- **Granted mode and confirms**: `op.mode` and `op.grant` are the mode and
  scope the host granted (`initialize`'s `jonggrang` block; undefined from
  older hosts). `op.onConfirmPending(cb)` is called with
  `{id, request, tool, why, secs}` when a control-mode call starts waiting
  for the host user's confirm. `op.hostInfo()` describes the host.
- **Pairing progress and cancel**: `pairLite(…, {onProgress, signal})`
  (also `pairFromUri`) reports `connecting`, `waiting_for_approval`, then
  `approved`, `denied` or `expired`; aborting `signal` closes the stream
  and throws `Cancelled`.
- **Lite addresses of an iroh host**: a `Machine` with transport `iroh`
  may list `lite` addresses; `client.connect` reaches it over them, in
  order. An iroh pairing URI that carries `addr`/`ws` parameters pairs
  over those (the host id comes from the ticket) and returns such a machine.
- **Other transports**: `client.connectWith(transport, hostId)` takes any
  `ClientTransport`, an object with `open(kind)` that returns a byte
  channel. iroh in wasm will plug in there.

## On the same machine: stdio

Node only (`jonggrang-sdk/node`): `spawnOperator` runs
`jonggrang mcp --operator` as a child process and speaks JSON-RPC on its
stdin and stdout. It needs no pairing and no tunnel.

```ts
import { spawnOperator } from "jonggrang-sdk/node";

const op = await spawnOperator({ mode: "read-only", projects: ["/home/me/code/app"] });
console.log(await op.teamStatus());

// Watch a pane over the same pipe (pane/subscribe, then pane/output).
const pane = await op.paneStream("w1:p2", { scrollbackLines: 500 });
for await (const ev of pane) {
  if (ev.kind === "snapshot") term.reset(ev.snapshot.cols, ev.snapshot.rows, ev.snapshot.screen);
  else if (ev.kind === "data") term.write(ev.data); // raw VT bytes
  else if (ev.kind === "resize") term.resize(ev.cols, ev.rows);
} // ends after "exit" or "lagged"; a host error throws Refused

// Pushed, not polled: one events/subscribe, then notifications.
for await (const ev of op.events({ kinds: ["task"] })) console.log(ev);
op.close();
```

- **Options**: `command` (default `jonggrang`), `mode`, `session`,
  `projects`, `allowSessions` and `root` become the server's flags. `args`
  replaces the whole argument list, for example
  `{ command: "ssh", args: ["host", "jonggrang", "mcp", "--operator"] }`.
  Other options are `cwd`, `env`, `clientName` and `killAfterMs`.
- **Events**: `spawnOperator` opts in to server push (`push: false` turns
  it off). When the host grants push (`op.pushEvents`), `op.events(...)`
  takes the same options as before but runs over `events/subscribe`.
  Leaving the loop, or aborting `signal`, sends `events/unsubscribe`.
  Aborting any call, or its timeout, sends `notifications/cancelled`,
  which ends a pending `events_wait` on the host.
- **Pane streams**: `op.paneStream(pane, {scrollbackLines, signal})`
  yields `PaneEvent`s, the same events as the Rust SDK's pane stream:
  `snapshot`, `data` (`Uint8Array`), `resize`, then `exit` or `lagged`.
  `close()`, leaving the loop or aborting `signal` stops watching.
  Watching is view-only: type with `paneSend` / `paneKeys`.
  `op.paneStreams` says whether the host serves pane streams.
- **Close**: `op.close()` closes the child's stdin, fails pending calls
  with `Closed`, and kills the child if it is still running after
  `killAfterMs` (default 2000). If the child fails, the error includes its
  exit status and the tail of its stderr. A missing program gives
  `Unreachable`.

## Examples

- [`examples/node-status.mjs`](examples/node-status.mjs): pairs, then
  prints the projects and a board.
- [`examples/browser.html`](examples/browser.html): pairs over WebSocket
  from a page, keeps the key in IndexedDB and redraws the board on each
  event.

## Tests

`test/unit.test.mjs` checks the protocol constants against the spec,
compares the lite handshake byte for byte with
[`sdk/c/tests/lite_vectors.txt`](../c/tests/lite_vectors.txt) and checks
that every spec tool has a typed method. `test/stdio.test.mjs` runs the
stdio operator against a fake server (`test/fake-operator.mjs`). It covers
push events, pane streams, cancel, out-of-order replies and killing the
child.

`test/integration.test.mjs` starts a real host: the tunnel daemon from
`crates/jg-tunnel/examples/lite_host.rs` with the built `jonggrang`, plus a
private candi server. Both run in a temporary HOME and XDG sandbox, and no
candi or jonggrang session variables are passed to them. The test pairs
over TCP and WebSocket and then checks `team_status`, `task_add` on a
temporary project, the read-only refusal, a mode change and a revoke. It
needs `cargo build -p jg-cli` first.
