# Client protocol 1

Use this protocol to write your own jonggrang client, such as a browser
client, a phone app or a bot. A client reaches a host's tunnel daemon
(`jonggrang tunnel up`, [Tunnel](tunnel.md)) over iroh and uses two stream
kinds. **operator** is a permissioned JSON-RPC API over projects, teams,
tasks, reviews and candi. **term** gives the full candi UI in a terminal.
The protocol adds no new API: the operator stream is the
[operator MCP](operator-mcp.md) server. To skip the wire details, use an
[SDK](sdk.md): the Rust crate `jonggrang-sdk` implements all of this page.
To write an SDK yourself, follow [Build a client](build-a-client.md). Every
operator tool is in the [API reference](api.md), and every constant on this
page is also in [docs/api/jonggrang-api.json](api/jonggrang-api.json).

![Architecture: a client SDK or an embedded device reaches the host's tunnel daemon over iroh (QUIC, relay fallback) or the lite transport (TCP or WebSocket with Noise). Embedded devices use either: the ESP32 firmware sdk/esp32-iroh (ESP32-C6 and ESP32-S3) and Linux RISC-V or ARM boards over iroh; the C SDK and jonggrang-sdk-core (no_std) over lite. The daemon checks the device allowlist and mode, then runs one operator MCP server per operator stream and jonggrang attach per term stream, over candi and the project ledgers.](img/architecture.svg)

## Transport

- **iroh** (QUIC between two ed25519 keys, hole punching, relay fallback;
  relays see only ciphertext). The host's identity is its endpoint id.
- **Ticket**: what `tunnel pair` and `tunnel status` print. Its form is
  `jgt1` followed by lower-case unpadded base32 of the JSON-serialised
  iroh `EndpointAddr` (endpoint id, relay URL, direct addresses). Dial
  the address in it.
- **Device key**: each client has its own ed25519 key, and its endpoint
  id is the device id. Keep it private and reuse it: the host allowlists
  ids, not passwords.
- **Lite transport**: devices that do not run iroh use plain TCP (or
  WebSocket) with a Noise handshake on the same device key
  ([Lite transport](#lite-transport-embedded-clients)).
- **One ALPN per connection**: the connection's ALPN is its stream kind
  (table below). A client may open several bidirectional streams on one
  connection; each one starts with the 4-byte header `JGT\x01`, written
  by the opener.

## Pairing

![Pairing: the host user runs jonggrang tunnel pair and gets a ticket and a one-time code; the client dials with ALPN jonggrang/pair/1 and sends the code and a name; the host user approves; the daemon adds the device id to devices.json and replies with ok, mode and expiry.](img/pairing-sequence.svg)

1. On the host, someone runs `jonggrang tunnel pair [--mode M] [--expires D]`.
   It prints a ticket and a one-time code `ABCD-EFGH` (10 minutes, one use;
   case, dashes and spaces are ignored).
2. The client dials the ticket with ALPN `jonggrang/pair/1`, opens a
   stream and writes the header, then one JSON line:
   `{"code": "ABCD-EFGH", "name": "my phone"}`.
3. The host user approves the request (in a terminal or in candi). The
   reply is one JSON line:
   `{"ok": true, "mode": "control", "expires": 1767225600}` or
   `{"ok": false, "error": "…"}`. Close the connection once you have read it.

From then on, the device id may open the kinds its mode allows. Failed
attempts are rate-limited (5 per key and 20 in all per 10 minutes).

## Pairing URI

`tunnel pair` also prints what a device needs as one URI, and draws it as a
QR code on a terminal, so a phone app can scan it instead of typing it.
Version 1:

```text
jonggrang://pair?v=1&ticket=jgt1…[&addr=<ip:port>]…[&ws=<url>]…&code=ABCD-EFGH[&mode=control][&name=<host label>][&expires=<unix>]
jonggrang://pair?v=1&lite=1&host=<host id>&addr=<ip:port>[&addr=…]…[&ws=<url>]…&code=ABCD-EFGH[&mode=…][&name=…][&expires=…]
```

| Parameter | Meaning |
|---|---|
| `v` | URI version, required. A client refuses a higher version than it knows (update it) and a missing or `0` one |
| `ticket` | iroh: the host's ticket (`jgt1…`, as above). `tunnel pair` puts in a compact one: the relay URL and at most two direct addresses |
| `lite=1` | a lite host: `host` and at least one `addr` or `ws` are required, `ticket` is not used |
| `host` | lite: the host id, 64 hex digits (any case; lower case is canonical) |
| `addr` | lite, repeatable: a TCP address `HOST:PORT` (IPv6 as `[ADDR]:PORT`; no port: 7394), in the host's order. Optional on an iroh URI: the same host's lite addresses (it also runs `tunnel up --lite`; its lite host id is the ticket's endpoint id) |
| `ws` | lite, repeatable: a WebSocket URL `ws://HOST:PORT/jonggrang-lite/1`. Optional on an iroh URI, as `addr` |
| `code` | the one-time code, required; send it as is in the pair request |
| `mode` | the mode offered (`read-only`, `control`, `full`): for display, the host decides |
| `name` | the host's label (its hostname), for display |
| `expires` | when the one-time **code** expires, Unix seconds (not the pairing's expiry): an app may refuse a stale QR code early |

- **Syntax**: the scheme and `pair` match in any case; `jonggrang://pair/?…`
  is the same. Surrounding whitespace and a `#fragment` are ignored.
  Parameters may come in any order; unknown ones are ignored (later
  versions add optional ones without bumping `v`). Of a non-repeatable
  parameter given twice, the first counts.
- **Encoding**: values are percent-encoded UTF-8. Writers keep `A-Z a-z
  0-9 - . _ ~ : / @` as they are and write every other byte as `%XX`
  (upper-case hex, so a space is `%20`); readers decode `%XX` and also
  read `+` as a space. A bad escape is an error.
- **Pairing with it**: iroh: dial the ticket and pair as above. Lite: try
  each `addr`, then each `ws`, in order, moving on only while one is
  unreachable: the code is one-time, so a refusal ends it. An iroh URI
  with lite addresses: a client may pair over them instead when the
  ticket is unreachable or it has no iroh, and keeps them with the saved
  host (`lite` in `machines.json`, below) to connect over later.
- **Saved hosts**: an entry of `machines.json` (`{name, id, ticket, mode,
  added, expires?, transport, lite?}`) has `transport` `iroh` (`ticket` is
  the ticket) or `lite` (`ticket` is the lite address), and optionally
  `lite`, a list of the same host's lite addresses, left out when empty.
  A missing `transport` is `iroh`. A client falls back to `lite` when the
  iroh dial is unreachable.
- **Security**: the URI holds nothing the printed text does not. The code
  is one-time and lives 10 minutes, and the host user still approves the
  device, so a photographed QR code alone pairs nothing.
- **Size**: an iroh URI is about 420 bytes (QR version 13, 69 modules,
  at low error correction; `tunnel pair` uses medium when the terminal is
  wide enough), a lite one about 230 (version 11 at medium, 61 modules).
  Byte mode: the URI has lower-case letters.
- **Clients**: the Rust SDK reads both kinds (`PairUri::parse`,
  `Client::pair_from_uri`). The TypeScript and Python SDKs speak lite: they
  pair from an iroh URI over its `addr`/`ws` parameters (the host id comes
  from a `host` parameter, else from the ticket's endpoint id) and save an
  iroh machine with those addresses as its `lite` list; an iroh URI without
  them fails with a "needs an iroh client" error, as it does in the C SDK.
  Shared test
  vectors: [`docs/api/pair-uri-vectors.json`](api/pair-uri-vectors.json).

## Stream kinds

| Kind | ALPN | read-only | control | full | For clients |
|---|---|---|---|---|---|
| operator | `jonggrang/operator/1` | yes (read tools only) | yes (risky tools need a confirm in candi) | yes | **yes**: the API |
| term | `jonggrang/term/1` | refused | yes | yes | **yes**: the UI |
| pane | `jonggrang/pane/1` | yes (viewing only) | yes | yes | **yes**: watch one pane |
| pair | `jonggrang/pair/1` | (unpaired too) | | | yes |
| candi, exec, fwd, ssh | `jonggrang/<kind>/1` | refused | partly | yes | internal ([Tunnel: the wire](tunnel.md#the-wire)); may change |

## operator stream

![Operator stream: open a stream with ALPN jonggrang/operator/1, write JGT\x01, send initialize and notifications/initialized, then tools/list and tools/call; events_wait long-polls with a cursor.](img/operator-sequence.svg)

After the header there is no request line. Each line is one JSON-RPC 2.0
message in both directions, as in MCP's stdio transport. Each stream gets
its own operator server (`jonggrang mcp --operator`):

- **mode**: the device's tunnel mode when the stream opens;
- **scope**: the host's `tunnel up --project P` allowlist, else the
  `operator.projects` setting in the global team file, else every project;
  the candi session is the host's default. With `tunnel up --session S` the
  server runs with `--session <default if shared, else the first S>
  --allow-session S…`: session lists show only shared sessions, others are
  refused, and projects are limited to those whose space lives in a shared
  session ([Scope](tunnel.md#scope-sessions-and-projects));
- **log**: every call goes to the event log with `device` set to the
  device's name and id prefix. The confirm prompts in candi name the
  device too, whatever name the client claims in `clientInfo`. The tunnel
  log records an `operator` event for each stream.

Methods: `initialize` (send `protocolVersion`, one of `2025-06-18`,
`2025-03-26` or `2024-11-05`, and `clientInfo.name`; the result has
`serverInfo`, `instructions` and the negotiated version), `ping`,
`tools/list` and `tools/call` (`{"name", "arguments"}`). A call result is
`{"content": [{"type": "text", "text": …}], "isError": bool}`. A refusal,
such as a write tool in read-only mode, a denied confirm or a project
outside the scope, comes back as `isError: true` with the reason in the
text, not as a JSON-RPC error. The tools, their input schemas (in
`tools/list`) and which tools each mode lists are documented in
the [API reference](api.md), [Operator MCP: Tools](operator-mcp.md#tools) and
[Modes](operator-mcp.md#modes). To watch for changes, call `events_wait`
with a cursor, or opt in to server push: send
`capabilities.experimental["jonggrang/events"] = {}` in `initialize`,
then `events/subscribe`; events arrive as `notifications/jonggrang/events`
`{subscription, cursor, events, reset?}` between replies
([Operator MCP: Push](operator-mcp.md#push-eventssubscribe)). Requests are
answered concurrently: replies may come out of order (match them by `id`),
and `notifications/cancelled {requestId}` ends a pending `events_wait`
without a reply ([Concurrent calls](operator-mcp.md#concurrent-calls-and-cancel)).
A pane can also be watched on this stream itself: `pane/subscribe {pane}`
→ `{stream}`, then `pane/output` notifications (`kind` snapshot, data,
resize, exit, lagged, error: the [pane stream](#pane-stream) frames as
JSON), `pane/unsubscribe {stream}` to stop
([Pane streams](operator-mcp.md#pane-streams-panesubscribe)); stdio
clients, which have no pane stream connection, use this. Cursors live
in the memory of the operator server of that stream: the last 32 it made
(one per `events_wait` answer or push notification, no time limit). A new
stream, or a cursor older than that, starts over from now with
`reset: true`; nothing in between is replayed (`events_history` has the
recent ledger and host events). Details:
[Operator MCP: Watching](operator-mcp.md#watching) (cursor retention).

From a shell, `jonggrang tunnel connect <machine> --operator` pipes stdin
and stdout to this stream, so any stdio MCP client can use a remote host.
Step by step, with MCP client entries, confirms, logs and two-way setups:
[Operator MCP: Over the tunnel](operator-mcp.md#over-the-tunnel-another-server).

Agent events on this stream, as on `events/subscribe`: `agent.state` (an
agent's state changed), `agent.prompt` (a queued prompt moved) and
`agent.transcript` (`{project, agent, data: {harness, cursor, from?,
reset?}}`: the agent's transcript grew; fetch the delta with the
`agent_transcript` tool). See [operator-mcp.md](operator-mcp.md).
Host events too: `host.notify` is a toast, with `source` `notify` (an
operator's `notify` call) or `candi` (a toast the candi server showed:
an agent finished or needs attention, a config reload …), and
`project.opened` / `project.closed` (`{project, session, workspace}`) say
that a project's team came up or went down
([Operator MCP: Watching](operator-mcp.md#watching)).

## term stream

After the header the client sends one JSON line:
`{"cols": 120, "rows": 40, "session": "default", "term": "xterm-256color"}`.
`session` is optional (a candi session name, letters, digits, `-`, `_` and
`.`); without it, `attach` picks the session (under a tunnel scope: `default`).
A session outside the tunnel's scope is refused with an error frame
(`session X is not shared by this tunnel`;
[Scope](tunnel.md#scope-sessions-and-projects)). `term` is also optional
(default `xterm-256color`). The host runs
`jonggrang attach --follow-size [--session S]` in a pty of that size.
`--follow-size` means the term view never resizes the panes of a tab that
another client (such as a candi terminal on the host) is viewing: it shows
them at that client's size, cropped or padded. Alone on a tab it sets the
size as usual ([A second view](sessions.md#a-second-view-follow-size)). Both directions then carry frames of the form
`[tag u8][len u32 big-endian][payload]`, at most 1 MiB each:

| Tag | Direction | Payload |
|---|---|---|
| 1 data | both | client to host: keyboard bytes; host to client: screen bytes (VT sequences) |
| 5 resize | client to host | cols `u16` BE, rows `u16` BE |
| 3 exit | host to client | the exit status, `i32` BE (128 + signal when killed); last frame |
| 4 error | host to client | the request was refused (bad size, session or term), UTF-8; last frame |

To detach, finish the send side or close the connection. The host sends
SIGHUP to the attach (SIGKILL 3 s later); the candi session keeps running.

## pane stream

A viewer of one candi pane, for clients that draw panes themselves (the
term stream is the whole composited candi UI). After the header the
client sends one JSON line: `{"pane": "w1:p2", "scrollback_lines": 1000}`.
`pane` is a pane id from the operator's `pane_list`; `scrollback_lines`
is optional (history rows in the snapshot, default 1000, at most 10000).
The client sends nothing more. The host runs `jonggrang mcp --operator
--mode M … --pane-stream ID` (the same mode and scope as an operator
stream), which checks that the pane is in the scope and subscribes to it
on candi (`pane.subscribe`, [Agent control](agent-control.md#watching-one-pane-panesubscribe)).
The host then sends frames, `[tag u8][len u32 big-endian][payload]`, at
most 1 MiB each:

| Tag | Payload |
|---|---|
| 6 snapshot | first frame, JSON: `cols`, `rows`, `alternate_screen`, `cursor` {`x`, `y`, `visible`, `shape`} (optional), `scrollback` and `screen` (ANSI rows joined by `\n`), `title` (optional). A scrollback over 1 MiB loses its oldest rows |
| 1 data | the pane's raw output (VT sequences), starting exactly where the snapshot ends |
| 5 resize | the pane's new size: cols `u16` BE, rows `u16` BE |
| 3 exit | `i32` BE 0: the pane is gone; last frame |
| 7 lagged | empty: this viewer fell behind and was cut off; open a new stream; last frame |
| 4 error | refused (bad pane id, pane outside the scope, candi not running), UTF-8; last frame |

**Viewing only, in every mode.** Watching never resizes the pane: render
it at the snapshot's size and follow resize frames. Send input with the
operator's `pane_send` / `pane_keys`, which the mode gates (read-only
devices cannot type). That is why read-only devices may open pane
streams: they see what `pane_read` already shows them, live.

To stop watching, finish the send side or close the connection: the host
ends the viewer. Each pane stream is its own connection. The tunnel log
records a `pane` event per stream (the pane id in `reason`).

## Lite transport (embedded clients)

Devices that do not run iroh use the lite transport: small
microcontrollers (an ESP32 with the Arduino core, RP2350, no_std
targets), browsers and scripts. An ESP32 on std ESP-IDF and Linux RISC-V
or ARM boards can run iroh instead ([SDKs: platforms](sdk.md#platforms)).
Lite is plain TCP (or WebSocket) to the host over the LAN or a VPN (no
relay), one stream per
connection, or several on one connection with
[multiplexing](#lite-multiplexing), authenticated with the same ed25519 device key. The handshake
and records below are final for protocol 1 and implemented by
`jonggrang-sdk-core` ([SDKs: core crate](sdk.md#core-crate-no_std)).

**Listener**: the tunnel daemon serves lite when started with
`jonggrang tunnel up --lite [ADDR[:PORT]]` (off by default; default port
7394; [Tunnel: lite devices](tunnel.md#lite-devices)). One port takes both
forms:

- **TCP**: the connection carries the `[len u16 BE][message]` stream below
  directly.
- **WebSocket**: a connection that starts with `GET ` is an HTTP/1.1
  upgrade on the path `/jonggrang-lite/1` (any other path is answered
  404). The payloads of the binary messages, concatenated, form the same
  byte stream as over TCP; the host sends one lite message per WebSocket
  message, a client may split or join them freely. No TLS: Noise encrypts
  and authenticates every record.

**Kinds on lite**: `jonggrang/operator/1`, `jonggrang/pair/1`,
`jonggrang/term/1` and `jonggrang/pane/1` (plus the peer stream between
hosts). Term and pane carry exactly the same bytes as over iroh (stream
header, request line, frames) and get the same mode and scope checks: term
needs mode control or full and is refused in the Reply otherwise; pane is
open to every mode. Lite has no half-close, so the device ending its input
(a close record, or a stream close record on a multiplexed connection)
ends the stream: for term that hangs up the attach, for
pane it stops the viewer. Any other ALPN in the Hello is refused in the
Reply with code 1 and the reason `the <kind> stream is not served on the
lite transport` (`unknown stream kind` for an ALPN that names none); exec,
ssh, candi and fwd need iroh. The host takes the device
id from the Hello and its host id is the iroh endpoint id the device got
at pairing (`tunnel pair --lite` prints it). The handshake and the first
data record must arrive within 30 s.

![Lite transport: the device sends the Noise IK Hello (e, es, s, ss) with version, device id, max record and ALPN; the host checks the device id and the allowlist and answers with the Reply (e, ee, se) carrying a code, its max record and a reason; then every message is one encrypted record, type 0 data or type 1 close.](img/lite-handshake.svg)

**Handshake**: `Noise_IK_25519_ChaChaPoly_SHA256` (Noise revision 34,
standard: the tests check it byte for byte against the `snow` crate) with
the prologue `jonggrang-lite/1`.

- **Keys**: both static keys are the ed25519 keys converted to X25519. The
  private scalar is the clamped first 32 bytes of SHA-512(seed), the same
  scalar ed25519 signs with; the public key is the Edwards point in
  Montgomery form. The device knows the host's static key from the host
  id in its ticket, so the handshake is one round trip.
- **Framing**: every message, in the handshake and after it, travels as
  `[len u16 BE][message]`, at most 65535 bytes.

```text
<- s                          host static (from the ticket)
-> e, es, s, ss   Hello       device -> host
<- e, ee, se      Reply       host -> device
```

**Hello** (the first message's payload, encrypted):
`[version u8 = 1][device id: ed25519 public key, 32][max record u16 BE][alpn len u8][alpn]`,
then an optional `[flags u8]` (left out, or 0: no features). Flag `0x01`
offers [multiplexing](#lite-multiplexing); hosts ignore flags they do not
know, and older hosts ignore the byte. The ALPN names the stream kind (`jonggrang/operator/1`, ...; table
above). The host checks that the device id converts to the X25519 static
key the handshake proved; a mismatch fails the handshake. Then it applies
the allowlist and modes as for iroh (`pair` is open to unpaired devices):
the device id is the same identity as an iroh `EndpointId` (lowercase hex
in `devices.json`), so one key paired over either transport is known on
both.
`max record` is the largest transport message the device accepts, 1024 to
65535: size the receive buffer by it.

**Reply** (the second message's payload, encrypted):
`[code u32 BE][max record u16 BE][reason UTF-8]`. Code 0 accepts the
stream; an acceptance may end in `[flags u8]` instead of a reason, the
flags the host grants (only ones the Hello offered, so a device that
offered none never gets the byte). Any other code is a close code from [Errors](#errors) with its
reason; the host then closes the connection.

**Records**: after the handshake each message is one ChaCha20-Poly1305
record (Noise transport keys, nonces counting up from 0 in each
direction). Its plaintext is `[type u8][body]`:

| Type | Body |
|---|---|
| 0 data | stream bytes (stream 0 on a multiplexed connection) |
| 1 close | `[code u32 BE][reason UTF-8]`: the connection ends (the close codes of [Errors](#errors)) |
| 2 open | multiplexed only: `[stream u32 BE][alpn len u8][alpn]` |
| 3 stream data | multiplexed only: `[stream u32 BE][bytes]` |
| 4 stream close | multiplexed only: `[stream u32 BE][code u32 BE][reason UTF-8]` |

Never send a record longer than the peer's `max record`. The stream
inside the data records is exactly the iroh stream: the opener writes
`JGT\x01`, then the kind's protocol from this page (operator JSON-RPC
lines, the pair request, the term request and frames).

### Lite multiplexing

Over iroh, a device's streams are QUIC streams, and ending one leaves the
others up. Lite does the same when both sides set flag `0x01` (the
device in the Hello, the host in the Reply): the host grants it for the
operator, term and pane kinds, never for pair or the peer stream.
Without it (an older device or host) each stream is its own connection,
and ending it ends the connection, as before.

- **Stream 0** is the stream the Hello asked for. Its bytes stay in type
  0 data records.
- **Opening**: the device sends an open record with a new stream id, above
  every earlier one (a reused id is a protocol error: the host closes the
  connection with code 1). The host checks the kind, the device's mode
  and its pairing as for a Hello, then either echoes the open record (the
  stream is accepted; the echo comes before any of its data) or answers
  with a stream close record (code 1 and the same reasons a Reply
  gives). Then each side writes `JGT\x01` and the kind's protocol in
  stream data records, exactly as on stream 0. At most 64 streams are
  open at once.
- **Closing one stream**: a stream close record means its sender is done
  with the stream in both directions (lite has no half-close). Nothing is
  sent back; records that arrive later for that id are dropped. The host
  sends one when the stream's handler ends (code 0), for example when the
  term child exits. The device sends one to detach a terminal or stop
  watching a pane; the connection and its other streams stay up.
- **Closing the connection**: a type 1 close record ends every stream.
  Revoking the device, changing its mode and stopping the daemon close the
  whole connection, as without multiplexing (all streams are the same
  device). The SDKs end the connection with its last stream.
- Streams share the connection: a slow reader of one stream does not stall
  the others (each side queues a stream's bytes), but they share the TCP
  window. The host closes a stream whose unread input passes 8 MiB.

**Security notes**: the device must take its ephemeral key from a real
random source (the ESP32 hardware RNG) and never reuse it. As in any
Noise IK handshake, the first message can be replayed and its payload
(device id, ALPN) lacks forward secrecy against a later theft of the
host key; a replay cannot finish the handshake, so the host acts only
after the Reply, on the first data record. The host also remembers each
Hello's ephemeral key for 10 minutes and drops a repeat without a Reply. An ed25519 id and its negation
share one X25519 key; only the holder of the private key can claim
either, so this grants nothing.

**Memory on the device**: the handshake state is a few hundred bytes, an
established transport under 100 bytes plus one receive buffer of
`max record` bytes (1 KiB is enough for operator calls with small
results; announce more for large tool results).

## Errors

The host refuses a stream kind by closing the whole connection with an
application close code, and the reason as text:

| Code | Meaning |
|---|---|
| 0 | done (closed normally) |
| 1 | refused: not paired, pairing expired, mode too low, kind off on this host, or an unknown ALPN |
| 2 | revoked by the host, or the pairing expired while connected |
| 3 | mode changed by the host: reconnect |
| 4 | the host daemon stopped |

Show the reason text to the user.

### Machine-readable fields

- A `mode_changed` close (code 3) names the new mode in its reason:
  `mode changed by the host; reconnect; mode=read-only`. Read the
  `mode=<mode>` word; older hosts leave it out.
- Operator stream: the `initialize` result's `jonggrang` block (granted
  mode and scope), the machine code `data.code` on tool refusals and
  JSON-RPC errors (and the older `jonggrang.code`), and the
  `notifications/jonggrang/confirm_pending` notification are described in
  [Operator MCP](operator-mcp.md#granted-mode-error-codes-and-pending-confirms).
  A client must ignore notifications it does not know.
- Stdio operator (`jonggrang mcp --operator`, local or over ssh): a
  server that cannot start prints one stderr line
  `{"jonggrang_error": {"code", "message", "hint"}}` and exits with the
  code's own status (80–88). The table of codes is in
  [Operator MCP](operator-mcp.md#startup-failures).

## Versions and compatibility

- **Protocol 1** is the set of `/1` ALPNs above, the stream header
  `JGT\x01`, the framing on this page and the lite handshake
  (prologue `jonggrang-lite/1`, Hello version 1). Lite features are
  negotiated with Hello/Reply flags ([multiplexing](#lite-multiplexing)).
- **Within 1**, changes are additive only. New optional request fields,
  new frame tags, new operator tools and new optional tool arguments may
  appear. Clients must ignore frame tags and JSON fields they do not know.
  Existing fields, tags and tools keep their meaning.
- **A breaking change** gets a new ALPN (`jonggrang/operator/2`), served
  alongside `/1` for at least one minor release. To negotiate, dial the
  newest ALPN you speak; when the handshake fails with no matching ALPN,
  fall back to the older one.
- The operator API's own version is MCP's `protocolVersion`, negotiated
  in `initialize`.

## See also

- [Build a client](build-a-client.md): a new SDK step by step, with a conformance checklist.
- [API reference](api.md): every operator tool and protocol constant, generated from the server.
- [SDKs](sdk.md): the SDK family: Rust (iroh and lite), the ESP32 firmware sdk/esp32-iroh (iroh), and the C, TypeScript and Python SDKs (lite).
- [Tunnel](tunnel.md): the daemon, pairing, modes and the security model.
- [Operator MCP](operator-mcp.md): tools, modes, confirm and the log.
- [Agent control](agent-control.md): what every command and API method
  exposes.
