# Design note: peers

This note records the design behind [peers](../peers.md): the goals, the
pieces reused from the tunnel, the wire protocol and the questions left
to settle from use. For how to pair servers and use them, read the
[user documentation](../peers.md).

## Goals

- Two-way: one pairing makes A and B peers of each other.
- Each side decides, for itself, what the other may do (mode and project
  scope), and can revoke it at once.
- Agent messages across servers, durable when the other side is offline.
- Tasks delegated to a peer's board, with the result coming back.
- Work on a LAN with no internet, over a VPN, and across the internet.

## Non-goals

- No shared ledger. Each server keeps its own `state.db`, leases and
  gates. A peer never edits the other's checkout directly.
- No mesh routing. A message goes from A to B directly, never through C.
- No new crypto. The tunnel's keys, handshakes and encryption are reused.

## Reused building blocks

| Piece | From | Used for |
|---|---|---|
| host key, device key, endpoint ids | [Tunnel: files](../tunnel.md#files) (`host.key`, `device.key`) | a peer's identity is its host key; one key per server |
| iroh endpoint, relays, mDNS lookup | [Tunnel: relays](../tunnel.md#relays), [mDNS](../tunnel.md#finding-the-host-on-the-lan-mdns) | the main transport |
| lite transport (`Noise_IK`, TCP, WebSocket) | [Tunnel: lite devices](../tunnel.md#lite-devices), [Client protocol: lite](../protocol.md#lite-transport-embedded-clients) | the LAN/VPN transport |
| pairing: ticket, one-time code, `jonggrang://pair` URI, QR, human approval, rate limits | [Tunnel: pairing](../tunnel.md#pairing-in-practice), [Pairing URI](../protocol.md#pairing-uri) | `peer add` |
| modes and scope (`--project`, `--session`) | [Tunnel: modes](../tunnel.md#modes-in-practice), [scope](../tunnel.md#scope-sessions-and-projects) | what a peer may do |
| stream header `JGT\x01`, one ALPN per stream kind | [Client protocol: stream kinds](../protocol.md#stream-kinds) | the `peer` stream kind |
| `tunnel.log`, `revoke`, `mode`, QUIC close codes | [Tunnel: security model](../tunnel.md#security-model) | logging and cutting off |
| link bus (`messages` table, inbox delivery, stop gate) | [`crates/jg-link`](../architecture.md#jg-link-the-link-bus) | delivering remote messages to local agents |
| operator MCP tools (`task_list`, `task_get`, `team_status`, `events_wait`) | [Operator MCP](../operator-mcp.md) | board views and task results |
| secret redactor, credential-store guard | [Security](../security.md), [guards](../guards.md#credential-stores) | messages and results pass the same redaction; agents cannot read `peers.json` |

The new code is small: a `peer` stream kind in `crates/jg-tunnel`, a
`peers.json` store next to `devices.json`, an outbox table, and the
`peer` CLI and MCP pieces.

## Wire protocol

A stream kind over the existing tunnel, on both transports:

| Kind | ALPN | Who may open |
|---|---|---|
| peer | `jonggrang/peer/1` | a key in `peers.json`, not a plain tunnel device |

- Either side may dial. One connection per pair of peers; if both dial at
  once, the connection from the lower host id wins and the other closes.
- After `JGT\x01`, a hello line each way:
  `{"v": 1, "host": "<id>", "name": "b", "version": "0.48.0", "features": ["msg", "task"]}`,
  plus `"grant": {"mode": "control", "projects": ["api"], "agents": true}`:
  what the sender gives the receiver there (`agents` left out while off; a
  `mode` envelope carries the same object when it changes). The
  intersection of `features` is what the link may carry. A newer `v` than
  ours is refused with `upgrade jonggrang here`, an older one with
  `upgrade jonggrang on the peer`, and a hello whose `host` is not the key
  that connected is refused.
- Then one JSON line per envelope, both directions:

```json
{"id": "01JH…", "seq": 42, "type": "msg", "from": "worker-2", "to": "lead", "project": "api", "at": 1767225600, "body": "…"}
{"type": "ack", "id": "01JH…", "seq": 42, "status": "delivered"}
```

- `id`: a ULID made by the sender, unique; the receiver keeps seen ids for
  7 days and drops duplicates, so a resend after a lost ack is harmless.
- `seq`: per direction, per peer, increasing. The receiver delivers in
  `seq` order and acks each; the sender keeps everything unacked in its
  outbox and resends from the lowest unacked `seq` after a reconnect.
  So the receiver takes the first envelope of each new link as its new
  position: seqs below it are settled or gone on the sender's side. When a
  seq goes missing during a link (a project left the daemon's served
  projects after its message got a seq), the sender stops before the gap,
  waits for the acks of everything before it, then reconnects. The gone
  project's numbered messages are refused (`project_gone`), and each
  sender is told to send again.
- `ack.status`: `delivered`, or a refusal (`unknown_agent`,
  `out_of_scope`, `mode`, `too_large`, `rate_limited`). A refusal is final:
  the sender gets it as a link message from `jonggrang`.
- Types: `msg` for messages; `task_offer`, `task_accept`, `task_refuse`,
  `task_event`, `task_result` for delegated tasks; `mode` for grant
  changes.
- Board reads (feature `board` in the hello; sent only when both sides
  have it): `{"type":"board_get","id":ULID,"project":P}` (empty `P`:
  every project in our scope there) is answered on the same link with
  `{"type":"board","id":ULID,"board":{…}}` (`{"boards":[…]}` for an empty
  project) or `…,"error":"out_of_scope"}`. They are not stored, numbered
  or acked: a read lost with the link just fails (10 s timeout), and
  they do not count against the message rate limits. Logged as
  `board_out` / `board_in` (ids and projects, not contents). The tunnel
  control socket asks one with `{"op":"peer_board","peer":ID,"project":P}`.
- Flow control: at most 64 unacked envelopes in flight.

### Pairing exchange

The pairing exchange rides the tunnel's `pair` stream (iroh, or lite on
port 7394), one JSON line each step, B being the side that runs
`peer add`:

1. B → A: `{"code": "ABCD-EFGH", "name": "b", "peer": true}`. Only a peer
   invite's code matches a request with `peer`, and only a device offer's
   code matches one without it. A mismatch counts as a wrong code (same
   rate limits).
2. A's user approves. A → B:
   `{"ok": true, "peer": true, "mode": "control", "host": "<A's id>", "name": "a", "iroh": "jgt1…", "lite": ["10.0.0.5:7394"]}`
   (or `{"ok": false, "peer": true, "error": "…"}`).
3. B's user decides what A may do on B. B → A:
   `{"ok": true, "granted": "read-only", "iroh": "jgt1…", "lite": […]}`
   (or `{"ok": false, "error": "…"}`, and A saves nothing).
4. A saves its `peers.json` row for B and answers `{"ok": true}`. Then B
   saves its row for A.

### Dialing

A daemon dials a peer when it has queued envelopes for it and no link is
up: iroh first (the saved ticket, else by id alone), then lite when lite
addresses are saved, unless the row's `transport` pins one (`peer add
--lite` pins `lite`). A failed dial is retried with backoff from 1 s up to
60 s. On every tick (2 s) the daemon re-reads `peers.json`: a removed or
expired peer's link closes with `revoked`, and a peer whose mode or scope
changed is closed with `mode changed`.

## Decisions

- **Agent sharing is opt-in.** A peer does not see the other side's agents
  by default; each side opts in per peer with `peer scope <peer> --agents
  on` ([Agent sharing](../peers.md#agent-sharing)). Agent names and what
  they work on say a lot about a team, so sharing them is an explicit
  choice, like the scope.
- **Remote clients stay operator clients.** Browser and SDK clients read
  peer state (`peer_list`, `peer_log`, `peer_status`, `link_list`) and
  send messages to `name@peer` (`link_send`, control mode), but never
  pair, revoke, or change a peer's mode or scope: those set what another
  server may do here, so they need the host's user, not a remote client
  ([Feature → API](../api.md#feature--api)).

## Design questions

To settle once peers see more use:

- Is `@peer` addressing enough, or do people want `@peer/project` always?
- Should delegated task results carry a patch, so B can apply the change
  without access to A's remote?
- One mode set for both messages and tasks, or separate switches?
- Should peers get `full`-like trust for one's own machines (auto-accept
  offers, no human yes)?
- Groups of more than two servers: pairwise only, or a shared invite?
