# Client protocol 1

Use this protocol to write your own jonggrang client, such as a browser
client, a phone app or a bot. A client reaches a host's tunnel daemon
(`jonggrang tunnel up`, [Tunnel](tunnel.md)) over iroh and uses two stream
kinds. **operator** is a permissioned JSON-RPC API over projects, teams,
tasks, reviews and candi. **term** gives the full candi UI in a terminal.
The protocol adds no new API: the operator stream is the
[operator MCP](operator-mcp.md) server. To skip the wire details, use an
[SDK](sdk.md): the Rust crate `jonggrang-sdk` implements all of this page.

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
- **One ALPN per connection**: the connection's ALPN is its stream kind
  (table below). A client may open several bidirectional streams on one
  connection; each one starts with the 4-byte header `JGT\x01`, written
  by the opener.

## Pairing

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

## Stream kinds

| Kind | ALPN | read-only | control | full | For clients |
|---|---|---|---|---|---|
| operator | `jonggrang/operator/1` | yes (read tools only) | yes (risky tools need a confirm in candi) | yes | **yes**: the API |
| term | `jonggrang/term/1` | refused | yes | yes | **yes**: the UI |
| pair | `jonggrang/pair/1` | (unpaired too) | | | yes |
| candi, exec, fwd, ssh | `jonggrang/<kind>/1` | refused | partly | yes | internal ([Tunnel: the wire](tunnel.md#the-wire)); may change |

## operator stream

After the header there is no request line. Each line is one JSON-RPC 2.0
message in both directions, as in MCP's stdio transport. Each stream gets
its own operator server (`jonggrang mcp --operator`):

- **mode**: the device's tunnel mode when the stream opens;
- **scope**: the host's `tunnel up --project P` allowlist, else the
  `operator.projects` setting in the global team file, else every project;
  the candi session is the host's default;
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
[Operator MCP: Tools](operator-mcp.md#tools) and
[Modes](operator-mcp.md#modes). To watch for changes, call `events_wait`
with a cursor.

From a shell, `jonggrang tunnel connect <machine> --operator` pipes stdin
and stdout to this stream, so any stdio MCP client can use a remote host.

## term stream

After the header the client sends one JSON line:
`{"cols": 120, "rows": 40, "session": "default", "term": "xterm-256color"}`.
`session` is optional (a candi session name, letters, digits, `-`, `_` and
`.`); without it, `attach` picks the session. `term` is also optional
(default `xterm-256color`). The host runs `jonggrang attach [--session S]`
in a pty of that size. Both directions then carry frames of the form
`[tag u8][len u32 big-endian][payload]`, at most 1 MiB each:

| Tag | Direction | Payload |
|---|---|---|
| 1 data | both | client to host: keyboard bytes; host to client: screen bytes (VT sequences) |
| 5 resize | client to host | cols `u16` BE, rows `u16` BE |
| 3 exit | host to client | the exit status, `i32` BE (128 + signal when killed); last frame |
| 4 error | host to client | the request was refused (bad size, session or term), UTF-8; last frame |

To detach, finish the send side or close the connection. The host sends
SIGHUP to the attach (SIGKILL 3 s later); the candi session keeps running.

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

## Versions and compatibility

- **Protocol 1** is the set of `/1` ALPNs above, the stream header
  `JGT\x01`, and the framing on this page.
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

- [SDKs](sdk.md): the Rust SDK and the planned TypeScript and Python ones.
- [Tunnel](tunnel.md): the daemon, pairing, modes and the security model.
- [Operator MCP](operator-mcp.md): tools, modes, confirm and the log.
- [Agent control](agent-control.md): what every command and API method
  exposes.
