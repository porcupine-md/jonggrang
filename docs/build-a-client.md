# Build a client

This page explains how to write a new jonggrang SDK, in any language, from
scratch. It is written so that a person or an AI agent can implement a whole
client from it, with [docs/api/jonggrang-api.json](api/jonggrang-api.json)
as the machine-readable contract. Work through the steps in order. Each step
ends with what to test.

- The wire, byte for byte: [Client protocol](protocol.md).
- Every operator tool, with parameters, results, modes and confirm rules:
  [API reference](api.md), generated from the same spec.
- Ready-made SDKs to read alongside this page: [SDKs](sdk.md). The Rust
  `jonggrang-sdk` is the reference implementation, and the C SDK in
  [`sdk/c`](../sdk/c) is a small one with no allocations.

## 1. Architecture

![Architecture: a client SDK or an embedded device reaches the host's tunnel daemon over iroh (QUIC, relay fallback) or the lite transport (TCP or WebSocket with Noise). Embedded devices use either: the ESP32 firmware sdk/esp32-iroh (ESP32-C6 and ESP32-S3) and Linux RISC-V or ARM boards over iroh; the C SDK and jonggrang-sdk-core (no_std) over lite. The daemon checks the device allowlist and mode, then runs one operator MCP server per operator stream and jonggrang attach per term stream, over candi and the project ledgers.](img/architecture.svg)

A **host** is a machine running `jonggrang tunnel up`, the tunnel daemon
([Tunnel](tunnel.md)). A **client** (your SDK) has a **device key**, an
ed25519 key pair whose public half is its **device id**. The host keeps an
allowlist of device ids, each with a **mode** (`read-only`, `control` or
`full`) and an optional expiry. A device gets on the list by **pairing**:
it sends a one-time code that the host user printed, and the host user
approves it.

After pairing, the client opens **streams**. Each stream has a **kind**,
named by its ALPN:

| Kind | ALPN | What it carries | Transports |
|---|---|---|---|
| pair | `jonggrang/pair/1` | one request line and one reply line | iroh, lite |
| operator | `jonggrang/operator/1` | JSON-RPC 2.0 lines: the [operator MCP](operator-mcp.md) API | iroh, lite |
| term | `jonggrang/term/1` | the candi UI as a terminal (pty bytes in frames) | iroh only |

Other kinds (candi, exec, fwd, ssh) exist, but they are internal to
jonggrang's own CLI and may change. A client SDK does not implement them.

The SDK's layers, from the bottom up:

1. **Transport**: iroh, or lite (TCP or WebSocket with Noise). Either way
   the result is an ordered, reliable, encrypted byte stream per stream
   kind, authenticated by the device key.
2. **Stream header**: the opener writes the 4 bytes `JGT\x01`
   (`4a 47 54 01`) first on every stream.
3. **Kind protocol**: pair (JSON lines), operator (JSON-RPC lines) or term
   (binary frames).
4. **API surface**: typed methods for the operator tools, generated from
   the spec, an event stream over `events_wait`, and a terminal object.

![SDK family. Over iroh: the Rust jonggrang-sdk, the same SDK on Linux RISC-V and ARM, and the ESP32 firmware sdk/esp32-iroh (all available); TypeScript in the browser cannot use iroh. Over lite: the TypeScript, Python and C SDKs and the Rust SDK's lite client (available). One host daemon serves both; jonggrang-sdk-core holds the shared protocol types.](img/sdk-family.svg)

Pick the transport by platform: **iroh** wherever an iroh binding runs
(desktop, server, phone, Linux RISC-V and ARM boards, an ESP32 on std
ESP-IDF through [`sdk/esp32-iroh`](../sdk/esp32-iroh)). It works across
NATs through relays. Use **lite** on small
microcontrollers (ESP32 with Arduino, RP2350, no_std targets), in
browsers today, and anywhere else iroh cannot run. Lite is plain TCP or
WebSocket on a LAN or VPN, and it carries operator, pair, term and
pane (no exec, ssh, candi or fwd).

## 2. The spec file

[`docs/api/jonggrang-api.json`](api/jonggrang-api.json) is one JSON object.
Its format is documented at the top of the [API reference](api.md#spec-format).
The parts you need:

- `protocol`: every constant on this page (ALPNs, header, ticket format,
  pairing messages, term frame tags, lite layout, close codes). Generate
  your constants from it, or check your hand-written constants against it
  in a test.
- `operator.rpc`: the JSON-RPC methods, the MCP protocol versions and the
  JSON-RPC error codes.
- `operator.tools[]`: one entry per tool. `inputSchema` is exactly what
  `tools/list` returns; `result.content` says whether the result text is
  JSON; `modes` and `confirm` say who may call it; `errors` lists
  tool-specific error texts.
- `operator.common_errors[]`: error texts any tool can return.

Generate one typed method per tool: name it after `name` (in your
language's casing), take the `inputSchema` properties as parameters (the
`required` ones as positional or required fields), and return the parsed
JSON when `result.content` is `json`, else the text. Keep a raw
`call(name, arguments)` as well, so that tools added later work before
you regenerate.

Within format 1 the spec only grows. New tools, keys and errors may
appear, so your generator and your parsers must ignore what they do not
know.

**Test**: your generator runs over the committed spec, and the methods it
emits compile. A test compares your constants with `protocol`.

## 3. Device key and storage

- Generate an ed25519 key from a cryptographic random source once, on first
  use. Store the 32-byte secret seed and reuse it forever. The host
  allowlists the id, so a new key is a new device that must pair again.
- The device id is the ed25519 public key. The host shows it as lowercase
  hex (iroh's `EndpointId` display form, as in `devices.json`).
- Store the key where only the user can read it: a 0600 file, the OS
  keychain, or an ESP32's encrypted NVS. The Rust `FileStore` writes the
  seed as lowercase hex to `device.key` (0600), and the paired hosts to
  `machines.json` (0600) in the same directory. That is the layout of
  jonggrang's own tunnel dir, so a client that uses it shares the device
  of `jonggrang tunnel join`. Use your own directory if you want a
  separate device.
- For each paired host, keep at least the host id (its endpoint id), how
  to reach it (the ticket for iroh, or the lite address), the mode it
  granted and a name for the user.

**Test**: the key survives a restart (same device id); the key file is not
readable by other users.

## 4. Transport: iroh

1. **Ticket**: `jgt1` followed by lower-case, unpadded base32 (RFC 4648)
   of the JSON-serialised iroh `EndpointAddr` (endpoint id, relay URL,
   direct addresses). Strip the prefix, decode, and deserialise with your
   iroh binding. Reject other prefixes with a clear error.
2. **Endpoint**: create an iroh endpoint with the device key as its secret
   key, then dial the ticket's address with the ALPN of the kind you want.
   One connection carries one ALPN, so open a second connection for a
   second kind.
3. **Streams**: open a bidirectional stream and write `JGT\x01`, then the
   kind's protocol. You may open several streams on one connection. Each
   operator stream gets its own operator server on the host.
4. **Closing**: the host refuses or ends a connection with an application
   close code and a reason text ([section 9](#9-errors-and-retries)).

**Test**: against `jonggrang tunnel up` on the same machine (with
`--no-relay` for a direct-only setup), dialing the printed ticket with
an unpaired key ends with close code 1 and a reason.

**Local network discovery** (optional): a client may also look the host up
on the LAN through iroh's `irohv1` mDNS service. Treat it as best effort:
if the multicast join fails, log it and keep dialing the ticket's
addresses and relays; never fail the connection over it. On mobile:

- **iOS** needs the `com.apple.developer.networking.multicast`
  entitlement (granted by Apple on request), `NSLocalNetworkUsageDescription`
  and `NSBonjourServices` = `_irohv1._udp` in Info.plist.
- **Android** needs `CHANGE_WIFI_MULTICAST_STATE` and a held
  `WifiManager.MulticastLock` while discovering.
- Keep one async runtime (one tokio runtime in Rust) for the app's
  lifetime, not one per call.

The Rust SDK does all of this except the platform setup:
[Mobile: Android and iOS](sdk.md#mobile-android-and-ios).

## 5. Transport: lite

![Lite transport: the device sends the Noise IK Hello (e, es, s, ss) with version, device id, max record and ALPN; the host checks the device id and the allowlist and answers with the Reply (e, ee, se) carrying a code, its max record and a reason; then every message is one encrypted record, type 0 data or type 1 close.](img/lite-handshake.svg)

1. **Connect** to the host's lite address: TCP to `HOST:7394` (the
   default port), or a WebSocket upgrade with `GET /jonggrang-lite/1` on
   the same port. Over WebSocket, the payloads of the binary messages,
   concatenated, form the same byte stream as TCP.
2. **Framing**: every message, handshake and records alike, is
   `[len u16 BE][message]`, at most 65535 bytes.
3. **Keys**: convert both ed25519 keys to X25519. The private scalar is
   the clamped first 32 bytes of SHA-512(seed). The public key is the
   Edwards point in Montgomery form. The host's static key comes from the
   host id, which the device got at pairing (`tunnel pair --lite` prints
   it).
4. **Handshake**: `Noise_IK_25519_ChaChaPoly_SHA256`, prologue
   `jonggrang-lite/1`. Message 1 (device to host, `e, es, s, ss`) carries
   the Hello payload
   `[version u8 = 1][device id 32][max record u16 BE][alpn len u8][alpn]`.
   Message 2 (host to device, `e, ee, se`) carries the Reply payload
   `[code u32 BE][max record u16 BE][reason UTF-8]`. Code 0 accepts the
   stream; any other code is a close code, and the host closes the
   connection.
5. **Records**: after the handshake, each message is one
   ChaCha20-Poly1305 record (Noise transport keys, nonces from 0 in each
   direction). The plaintext is `[type u8][body]`: type 0 data (stream
   bytes), type 1 close (`[code u32 BE][reason]`). Never send a record
   longer than the peer's `max record`. Size your receive buffer by the
   `max record` you announced (1024 to 65535).
6. The bytes inside the data records are the stream: `JGT\x01`, then the
   kind's protocol, exactly as over iroh. A JSON line may span several
   records, and one record may hold several lines.
7. Send `JGT\x01` and the first request within 30 seconds of connecting.
8. Take the ephemeral key from a real random source and never reuse it.

**Test**: reproduce [`sdk/c/tests/lite_vectors.txt`](../sdk/c/tests/lite_vectors.txt)
byte for byte. With the fixed seeds and ephemerals it lists, your Hello,
Reply, handshake hash and data and close records must match. Then run
against `jonggrang tunnel up --lite 127.0.0.1:7394`.

## 6. Pairing

![Pairing: the host user runs jonggrang tunnel pair and gets a ticket and a one-time code; the client dials with ALPN jonggrang/pair/1 and sends the code and a name; the host user approves; the daemon adds the device id to devices.json and replies with ok, mode and expiry.](img/pairing-sequence.svg)

1. The user runs `jonggrang tunnel pair [--mode M] [--expires D]` on the
   host (`--lite` for a lite device). It prints a ticket (or, with
   `--lite`, the host id and lite addresses) and a code like
   `ABCD-EFGH`, valid for 10 minutes and one use. Accept the code in any
   case, with or without dashes and spaces.
2. Dial with ALPN `jonggrang/pair/1` (pair is open to unpaired devices),
   open a stream, write `JGT\x01` and one JSON line:
   `{"code": "ABCD-EFGH", "name": "my phone"}`.
3. Read one JSON line. While the host user decides, the reply can take
   a while, so do not time out quickly (a minute or more).
   `{"ok": true, "mode": "control", "expires": 1767225600}` (expires is
   a Unix time, or absent for no expiry) means paired.
   `{"ok": false, "error": "…"}` means refused: show the error.
4. Close the connection and store the host ([section 3](#3-device-key-and-storage)).

Failed attempts are rate-limited (5 per key and 20 in all per 10
minutes), so do not retry a refused code in a loop.

**From a QR code (mobile apps).** `tunnel pair` also shows the ticket (or
host id and addresses) and the code as a QR code of a
[pairing URI](protocol.md#pairing-uri). The flow in an app:

1. **Scan**: open the camera with any QR reader and take the text.
2. **Parse**: check it starts with `jonggrang://pair`, `v` is `1`, and pull
   out `code` and the target: `ticket` (iroh), or `lite=1` with `host` and
   the `addr`/`ws` list. Percent-decode values, ignore unknown parameters.
   An SDK does this for you (`PairUri::parse`, `parsePairUri`,
   `parse_pair_uri`, `jg_pair_uri_parse`: [SDKs](sdk.md#pairing-from-a-qr-code)).
   A client without iroh refuses an iroh URI with a clear "needs an iroh
   client" message.
3. **Confirm**: show `name` (the host's label) and `mode`, and refuse when
   `expires` (the code's expiry, Unix seconds) has passed.
4. **Pair**: steps 2 to 4 above with that code. Over lite try each `addr`,
   then each `ws`, moving on only while one is unreachable. The host user
   approves on the host as usual.

Test your parser against
[`docs/api/pair-uri-vectors.json`](api/pair-uri-vectors.json), the vectors
every SDK checks.

**Test**: pair against a local `jonggrang tunnel up`. Then `jonggrang
tunnel devices` lists your device with the mode you asked for, and a
second attempt with the same code is refused.

## 7. The operator stream

![Operator stream: open a stream with ALPN jonggrang/operator/1, write JGT\x01, send initialize and notifications/initialized, then tools/list and tools/call; events_wait long-polls with a cursor.](img/operator-sequence.svg)

After the header, both directions carry newline-delimited JSON-RPC 2.0
messages, one per line, as in MCP's stdio transport. Lines are at most
`protocol.operator_stream.max_line_bytes` bytes.

1. **initialize**:
   `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"my-sdk","version":"0.1.0"}}}`.
   Offer the newest version in `operator.rpc.protocolVersions`. The
   result holds the negotiated `protocolVersion`, `serverInfo` (name
   `jonggrang-operator`) and `instructions`. Accept any version from the
   list.
2. **notifications/initialized**: send
   `{"jsonrpc":"2.0","method":"notifications/initialized"}`. A message
   without `id` is a notification and gets no reply.
3. **tools/list** returns the tools this stream's mode lists. In
   `read-only` mode, write tools are absent. Use the list to hide what the
   device cannot do, and the spec for types.
4. **tools/call**:
   `{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"team_status","arguments":{"project":"app"}}}`.
   The result is `{"content":[{"type":"text","text":"…"}],"isError":false}`.
   Parse `text` as JSON when the tool's `result.content` is `json`.
5. **ping** answers `{}`. Use it as a keepalive on idle connections. To
   measure latency call the `ping` tool: `{server_time_ms, version}`.

Implementation rules:

- **Multiplex by id.** Several calls may be in flight on one stream. Keep
  a map from `id` to a waiter, give each request a fresh id, and route
  each reply by its `id`. Ignore lines whose `id` you do not know.
- **Two error channels.** A JSON-RPC `error` (codes in
  `operator.rpc.errors`) means the request itself was malformed. A tool
  that refuses or fails answers a normal result with `isError: true` and
  the reason in `text`. Surface the second as a tool error that carries
  the text. Both carry a machine code in `data.code` (enum
  `operator.error_codes`): branch on it, never on the text; treat a
  missing or unknown code as `internal`.
- **`project`** is optional when only one project is in scope.
  Otherwise pass a name from `projects_list`, or a root path. A
  convenience such as Rust's `with_project(p)` that fills it in on every
  call is worth having.
- **Confirm in control mode.** Tools whose `confirm.control` is `always`
  or `conditional` make the host show a prompt in candi. The call blocks
  until the user answers or `operator.confirm_timeout` passes. Do not put
  a short timeout on those calls. A denial comes back as `isError: true`
  with a `denied` text, and nothing ran.
- **Modes** are fixed when the stream opens. If the host changes the
  device's mode, it closes the connection with code 3. Reconnect, then
  call `tools/list` again.

### Watching: `events_wait`

`events_wait` is a long-poll: `{"timeout": 30}` waits up to 30 seconds
(at most 60) and returns `{"cursor": "…", "events": [ … ]}`. Pass the
returned `cursor` to the next call to get only newer events. `kinds`
filters by kind or prefix (`["task", "review"]`), `project` and `pane`
narrow it further. When `reset: true` comes back, the cursor was unknown
and the wait started over: refresh whatever state you show.

Expose it as an event stream (an async iterator, a callback or a
channel): loop `events_wait`, yield each event, and keep the cursor. Give
the long-poll its own stream (or at least its own request id) so that it
never blocks other calls. Set its read timeout above the `timeout` you pass.

**Test**: against a real host in `read-only` mode, `tools/list` has no
write tools; `projects_list` returns JSON; a write tool by name gives
`isError: true` with `refused: this operator server runs in read-only
mode`; `events_wait {"timeout": 1}` returns a cursor.

## 8. The term stream (iroh only)

1. Dial with ALPN `jonggrang/term/1`, open a stream, write `JGT\x01` and
   one JSON line:
   `{"cols": 120, "rows": 40, "session": "default", "term": "xterm-256color"}`.
   `session` and `term` are optional.
2. Both directions then carry frames `[tag u8][len u32 BE][payload]`, at
   most 1 MiB each (`protocol.term_stream.frames` lists them):
   - tag 1 **data**, both ways: keyboard bytes to the host; screen bytes
     (VT sequences) from it. Feed them to a terminal emulator.
   - tag 5 **resize**, client to host: cols `u16` BE, rows `u16` BE.
   - tag 3 **exit**, host to client: status `i32` BE. This is the last frame.
   - tag 4 **error**, host to client: a UTF-8 reason (bad size, session
     or term). This is the last frame.
3. Skip frames with unknown tags.
4. The host attaches with `--follow-size`: while another client views the
   same tab, your resizes and keys do not resize its panes, and the panes
   are drawn at that client's size inside your screen
   ([A second view](sessions.md#a-second-view-follow-size)).
5. To detach, finish your send side or close the connection. The candi
   session keeps running on the host.

The term stream needs mode `control` or `full`. A `read-only` device is
refused with close code 1.

**Test**: open a terminal, read output until the screen draws, send a
resize, close the stream, and check that the candi session still runs
on the host (the operator tool [`session_list`](api.md#session_list) lists it).

## 9. Errors and retries

The host ends a connection with one of these close codes and a reason
text (`protocol.close_codes`). Over lite, the same codes arrive in the
Reply or in a close record:

| Code | Meaning | What the SDK does |
|---|---|---|
| 0 | done | nothing |
| 1 | refused: not paired, pairing expired, mode too low, kind off, unknown ALPN | `NotPaired` or `ModeTooLow`; do not retry, offer to pair again |
| 2 | revoked, or the pairing expired while connected | `Revoked`; drop the stored host or offer to pair again |
| 3 | mode changed by the host | `ModeChanged`; reconnect at once |
| 4 | the host daemon stopped | `HostStopped`; retry later with backoff |

Map the rest as well. A failed dial or a timeout is `Unreachable`
(retryable, with backoff). A stream that ends early is `Closed`
(retryable). A JSON-RPC `error` is `Rpc`, a tool result with `isError`
is `Tool` (not retryable: the text says why), malformed data is
`Protocol`, and a refused pair is `PairRefused`. The Rust SDK's
`Error::is_retryable()` is true for exactly `ModeChanged`, `Closed`
and `Unreachable`. Always show the host's reason text to the user.

Reconnect with exponential backoff and jitter, starting around 1 second
and capped around a minute. After a reconnect, run `initialize` again and
resume `events_wait` from the last cursor.

## 10. Versions

Protocol 1 is the `/1` ALPNs, the header `JGT\x01`, the framing above
and lite Hello version 1. Within protocol 1 the host only adds things,
so ignore unknown JSON fields, frame tags and tools. A breaking change
will get new ALPNs (`/2`), served beside `/1` for at least one minor
release. Dial the newest ALPN you speak, and fall back when the host
offers no match. The operator API's own version is MCP's
`protocolVersion`, negotiated in `initialize`.

## Conformance checklist

An SDK is complete when it does all of this. Each item names how to test it.

| # | Requirement | Test |
|---|---|---|
| 1 | Device key: created once, stored private, reused | restart keeps the device id; file mode 0600 (or a keychain) |
| 2 | Constants match `protocol` in the spec | a unit test reads `docs/api/jonggrang-api.json` |
| 3 | Ticket parsing (`jgt1` + base32 JSON), clear error for anything else | round-trip a ticket from `jonggrang tunnel status` |
| 4 | Lite (if supported): Noise IK, framing, records, `max record` | byte-for-byte match with `sdk/c/tests/lite_vectors.txt` |
| 5 | Stream header `JGT\x01` first on every stream | any call works against a real host |
| 6 | Pairing: request, long wait for approval, both replies | pair with `jonggrang tunnel pair`; a used code is refused |
| 7 | initialize, notifications/initialized, ping | connect to a real host and read `serverInfo.name == "jonggrang-operator"` |
| 8 | tools/list and tools/call; parse JSON results by `result.content` | `projects_list`, `team_status` against `jonggrang tunnel up --project <dir>` |
| 9 | Concurrent calls on one stream, matched by id | fire 10 `projects_list` calls at once; all return |
| 10 | Tool errors (`isError`) separate from JSON-RPC errors | `read-only` device calling a write tool gets a `Tool` error with the refusal text |
| 11 | Typed methods for every tool, generated from the spec, plus a raw `call` | the generator covers `operator.tools` completely |
| 12 | Event stream over `events_wait` with a cursor and `reset` | create a task on the host (`jonggrang task add`); a `task.*` event arrives |
| 13 | Close codes 0-4 mapped to typed errors; retryable ones flagged | `jonggrang tunnel revoke <device>` while connected gives `Revoked`; `tunnel mode` gives `ModeChanged` |
| 14 | Reconnect with backoff, resume events from the cursor | restart the daemon while watching |
| 15 | Term (iroh SDKs): request, frames, resize, exit, error, detach | attach to a test session, resize, detach; the session lives on |
| 16 | No secrets in logs: never print the seed or the code | review |

### A local test host

- **A real host**: run `jonggrang tunnel up --no-relay --project /tmp/demo`
  (add `--lite 127.0.0.1:7394` for lite) in a scratch git repository where
  `jonggrang up` has run once. Then
  `jonggrang tunnel pair --mode read-only` (or `--lite`) gives you a code
  to pair with. `jonggrang tunnel devices`, `revoke` and `mode` drive the
  error cases. Use a throwaway `HOME` (or `XDG_CONFIG_HOME`) so the test
  device and the tunnel dir do not touch your own.
- **Only the JSON-RPC layer**: `jonggrang mcp --operator --mode read-only
  --project /tmp/demo` speaks the operator protocol on stdin and stdout,
  without a transport or a header. `jonggrang tunnel connect <machine>
  --operator` does the same through a real tunnel.
- **In-process, like the reference SDKs**: the Rust SDK's tests
  (`crates/jonggrang-sdk/tests/daemon.rs`) and the C SDK's test
  (`crates/jg-cli/tests/sdk_c.rs`) run the real daemon in-process, with
  relays off and lite on `127.0.0.1:0`, and replace the operator server
  with a small python3 stand-in. Copy that setup when your SDK's tests
  can call into Rust, or run it as a helper process.

## See also

- [API reference](api.md): every tool, generated from the spec.
- [Client protocol](protocol.md): the same wire in prose, with the security notes.
- [SDKs](sdk.md): the Rust, core and C SDKs.
- [Operator MCP](operator-mcp.md): modes, confirm, scope and the log, as the host sees them.
- [Tunnel](tunnel.md): running and securing the host side.
