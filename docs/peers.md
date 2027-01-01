# Peers: jonggrang talking to jonggrang

**Status: complete.** Phase 1 (pairing and `name@peer` messages), phase 2
(delegated tasks, `task_wait` across servers, `jonggrang status --peers`)
and the lifecycle pieces (revoke delivered to an offline peer, outbox
expiry, opt-in agent sharing), the board's peers view and the operator API
are built and tested end to end over iroh and lite: see
[What shipped](#what-shipped). What remains are design questions, not gaps:
[Open questions](#open-questions).
The one-way [tunnel](tunnel.md) is unchanged.

`jonggrang peer` lets jonggrang on one server and jonggrang on another
know each other and talk both ways. Agents send messages across servers,
and a lead hands a task to the other server's board and gets the result
back.

![Peers overview: server A and server B each run a jonggrang tunnel daemon with a team, a ledger and a link bus. They are joined by one peer link: iroh first (mDNS on the LAN, direct QUIC, relay fallback), or lite (TCP plus Noise, optional WebSocket) to a configured LAN or VPN address. Over the peer stream flow agent messages (name@peer, store and forward, acks), and in phase 2 delegated tasks, task_wait results (commit, learnings) and board status. Both directions are authenticated by public keys and encrypted end to end; each side keeps its own mode and project scope for the other.](img/peers-overview.svg)

## Contents

- [In one picture](#in-one-picture)
- [What shipped](#what-shipped)
- [Try it on one machine](#try-it-on-one-machine)
- [Before peers: the one-way tunnel](#before-peers-the-one-way-tunnel)
- [Goals and non-goals](#goals-and-non-goals)
- [What is reused](#what-is-reused)
- [Transports and how one is picked](#transports-and-how-one-is-picked)
- [Phase 1: pairing and messages](#phase-1-pairing-and-messages)
- [Phase 2: tasks across servers](#phase-2-tasks-across-servers)
- [Commands and tools](#commands-and-tools)
- [Wire protocol sketch](#wire-protocol-sketch)
- [Security](#security)
- [Threat model additions](#threat-model-additions)
- [Failure cases](#failure-cases)
- [Open questions](#open-questions)

## In one picture

Today one pairing gives **one direction of control**: a joined device
drives the host's teams through the [operator MCP](operator-mcp.md), and
the host cannot call back. Peers make **one pairing work both ways**, with
a mode per direction, and add agent messages and tasks across servers.

![Today: machine A, a device of B, runs tunnel connect B --operator over iroh to B's tunnel daemon, which runs mcp --operator in the mode B gave A and drives B's teams; B cannot call A over that pairing.](img/operator-tunnel.svg)

*The tunnel: the device (here A) drives the host (here B). For the host to
drive the device, pair again the other way, or pair as peers.*

| | Tunnel + operator MCP | Peers |
|---|---|---|
| Who can call whom | the device calls the host, never back | both sides call each other |
| Pairings for two-way | two, independent (code, mode, scope, revoke each) | one, with a mode per direction |
| Modes | `read-only`, `control`, `full`, set by the host for the device | `read-only`, `control`, each side for the other; never `full` |
| Agent messages across servers | no | yes: `name@peer`, store and forward |
| Tasks across servers | only by hand as an operator (`task_add`), no `task_wait`, no result back | `task_add {board: "@peer"}`, `task_wait`, result comes back |
| Transports | iroh by default; lite for lite devices | iroh by default; lite only when configured |

## What shipped

Built, and covered by unit tests and the e2e scenarios `peers-iroh`,
`peers-lite`, `peers-tasks` and `peers-lifecycle` ([End-to-end tests](e2e.md)):

- **Pairing** with one code and a human answer on each side: `peer invite`
  / `peer add` over iroh (ticket or `jonggrang://pair?…&peer=1` URI) and
  over lite (`--lite ADDR --host ID`). `--yes` on `invite` and `--grant` /
  `--project` on `add` answer without a prompt, for scripts. A decline on
  either side is reported as `declined`, not as no answer.
- **`peer list`** with the mode granted and received, scope, transport,
  online (`yes/iroh`, `yes/lite`), queued count and state (`active`,
  `expired`, `revoked by peer`, `removing (revoke pending)`) and the scope the peer gives us (`/ there:`);
  `peer mode`, `peer scope`, `peer rename`, `peer remove`, `peer log`
  (`+agents` in the scope where agents are shared).
  `invite`, `add`, `rename`, `remove`, `mode` and `scope` refuse to run
  for an agent.
- **Mode and scope changes reach the other side.** The hello carries the
  mode and scope each side grants the other, and `peer mode` / `peer scope`
  send a `mode` envelope at once (queued until the link is up). The other
  side updates `received` and the projects it may name in its `peers.json`
  live, `peer list` shows them, and `tunnel.log` gets a `mode_changed`
  line. So after you raise a peer to `control`, its lead may delegate to
  you without pairing again; after you lower it, its own `task_add` is
  refused there before anything is sent. A peer from before this change
  (no grant in its hello) still links; it just keeps the mode from pairing.
- **Names.** `peer invite --as NAME` / `peer add --as NAME` pick the name
  you ask to be known by on the other side (default: the server's name,
  the hostname); the other side may still override it with `--name`, and
  a taken name gets `<name>-<id prefix>`. `peer rename <peer> <new>`
  renames a peer here only (`name@peer` changes; duplicates refused).
- **Messages**: `link_send {to: "name@peer"}` (and `jonggrang link send
  name@peer …`), `*@peer` and `name@peer/project`. The body is redacted and
  capped at 64 KiB, queued in the project's `peer_outbox` (event
  `peer.queued`), sent by the tunnel daemon when the peer is reachable and
  settled by its ack (`peer.delivered`, or `peer.refused` with the reason).
  A refusal comes back to the sender as a message from `jonggrang`. On the
  receiving side it lands in the link bus as `From "name@peer"`. Messages
  queued while the peer is down are delivered once when it is back.
- **`link_list`** (MCP) and `jonggrang link list` have one row per peer: its address
  (`<agent>@peer`), status, and queued, delivered, refused and expired counts.
  Its agents are listed as `<agent>@peer` rows when it shares them, else
  `agents: not shared`.
- **Agent sharing, opt-in per peer.** `peer scope <peer> --agents on`
  lets that peer see our agents (name, role, status, current task id) in
  the projects of its scope; off by default. It reaches the other side
  like mode and scope, and its `link_list` and `status --peers` show them
  ([Agent sharing](#agent-sharing)).
- **Delegated tasks**: `task_add {board: "@peer"}` (lead), the offer
  waiting for `peer accept` / `peer refuse` (or `peer_tasks: auto`), proxy
  tasks `id@peer`, `task_wait` and `task_get` (and `jonggrang task get
  id@peer`) across servers with the commit, files, gate and learnings,
  `peer.task_*` events.
- **`jonggrang status --peers`**: each peer's board in the scope it gives
  us, proxy tasks, offline peers with last seen and queued.
- **Key separation and revoke**: a tunnel device's key cannot open the peer
  stream, and a peer's key cannot open term, exec, ssh, candi, fwd or
  operator streams. `peer remove` closes live links with `revoked`.
- **A revoke reaches an offline peer.** After `peer remove`, the tunnel
  daemon dials the removed peer (its last known iroh and lite addresses)
  to deliver the revoke, retrying from 30 s doubling to 1 h, until the
  peer acks or 7 days pass. The peer applies it as over a live link. Our
  `peer list` shows `removing (revoke pending)` until then; `peer log`
  records `revoke_sent`, `revoke_acked`, `revoke_retry` and
  `revoke_gave_up`. Pairing the peer again cancels it.
- **Outbox expiry.** An envelope still undelivered after
  `peers.outbox_expiry` (jonggrang.yaml, default `7d`; `0` = never;
  [Config](config.md#peers)) is dropped and marked `expired`, with the
  event `peer.expired`. Its sender gets a message from `jonggrang` saying
  which message or task offer to which peer expired, and why. A delegated
  task offer's proxy becomes `blocked` with `offer expired: <peer> was
  unreachable for 7d`, so a `task_wait` on it wakes. The tunnel daemon
  sweeps on each outbox pass for a link and on its queue poll (at most once
  a minute). `peer list` no longer counts expired envelopes as queued;
  `link_list` shows an `expired` count.
- **Hardening**: task offers that would lease paths outside the project
  are refused back to the sender and logged; board reads are limited to
  30 a minute per peer and their titles redacted ([Security](#security)).
- **Board peers view**: `p` in `jonggrang board` (only when this server
  has a peer) shows each peer's mode, scope, transport, online state,
  queued and expired counts, state and shared agents, the proxy tasks
  delegated to or from peers and the last `peer log` lines; read-only
  ([Keybindings: Peers view](keybindings.md#peers-view)).
- **Operator API and SDKs**: browser and SDK clients read peer state and
  message peers' agents through the [operator MCP](operator-mcp.md):
  `peer_list` (with `project`: that project's queued, delivered, refused
  and expired counts and the peer's shared agents), `peer_log` (limit,
  offset), `peer_status`, `link_list` (agents and peer rows) and, in
  control mode, `link_send` to `name@peer`. A project-scoped operator sees
  only the peers sharing one of its projects. They never pair, revoke, or
  change mode or scope ([Open questions](#open-questions)).

Nothing from the plan is left to build; the [Open questions](#open-questions)
are choices to make from use, not missing pieces.

## Try it on one machine

Two servers, each in its own terminal (on one machine, give each its own
`XDG_CONFIG_HOME` and `XDG_RUNTIME_DIR`, as the e2e scenarios do):

```bash
# server A, project `api` (a project where `up` ran is listed already)
jonggrang projects add ~/src/api          # the daemon serves projects in the recent list
jonggrang tunnel up --no-relay            # keep it running
jonggrang peer invite --mode control --project api

# server B, project `web`
jonggrang tunnel up --no-relay
jonggrang peer add <ticket> --code ABCD-EFGH --name a --grant read-only --project web
jonggrang link send lead@a "hello from B"   # on A, lead gets: From "human@<B's name>"
```

A daemon serves the projects of its recent projects list
(`jonggrang projects`) that have a ledger; a peer names a project by its
directory name. Add `--lite 127.0.0.1:7394` to both `tunnel up`s and use
`peer invite --lite` / `peer add --lite ADDR --host ID` for the lite
transport. The e2e scenarios `peers-iroh`, `peers-lite`, `peers-tasks`
and `peers-lifecycle` script all of it, delegation, expiry and an offline
revoke included.

## Before peers: the one-way tunnel

- **One-way control.** Server A runs `jonggrang tunnel up`. Server B pairs
  with `tunnel join <ticket> --code …` and saves A as a tunnel machine.
  B can then run `jonggrang tunnel connect A --operator` and drive A's
  teams through the [operator MCP](operator-mcp.md), in the mode A gave it
  (`read-only`, `control` or `full`).
  How to set that up: [Operator MCP: over the tunnel](operator-mcp.md#over-the-tunnel-another-server).
- **Tunnel pairing is one-way.** The device can reach the host; the host
  cannot reach the device. Two-way without peers means pairing twice: each server
  runs `tunnel up` and `tunnel pair`, and joins the other. That gives two
  independent pairings, each with its own code, mode, scope and revoke,
  and nothing ties them together.

  ![Two-way today: server A is a device of B (pairing 1, A drives B; code, mode, scope, log and revoke on B) and server B is a device of A (pairing 2, B drives A; all set on A). Nothing ties the two together, and neither carries agent messages or tasks.](img/peers-pair-twice.svg)

  *Two-way with the tunnel alone is two separate pairings. Revoking one
  leaves the other.*
- **What the tunnel alone is missing** (what peers add):
  - A does not know B. A has B's device key in `devices.json`, but no
    address, no name to call it by, and no way to reach it.
  - Agents cannot message across servers. `link_send` only writes rows in
    the local ledger ([jg-link](architecture.md#jg-link-the-link-bus)).
  - There are no cross-server tasks. A lead on B can add a task on A only
    as an outside operator, by hand, with no `task_wait` and no result
    flowing back into B's board.

## Goals and non-goals

Goals:

- Two-way: one pairing makes A and B peers of each other.
- Each side decides, for itself, what the other may do (mode and project
  scope), and can revoke it at once.
- Agent messages across servers, durable when the other side is offline.
- Phase 2: tasks delegated to a peer's board, with the result coming back.
- Work on a LAN with no internet, over a VPN, and across the internet.

Non-goals:

- No shared ledger. Each server keeps its own `state.db`, leases and
  gates. A peer never edits the other's checkout directly.
- No mesh routing. A message goes from A to B directly, never through C.
- No new crypto. The tunnel's keys, handshakes and encryption are reused.

## What is reused

| Piece | From | Used for |
|---|---|---|
| host key, device key, endpoint ids | [Tunnel: files](tunnel.md#files) (`host.key`, `device.key`) | a peer's identity is its host key; one key per server |
| iroh endpoint, relays, mDNS lookup | [Tunnel: relays](tunnel.md#relays), [mDNS](tunnel.md#finding-the-host-on-the-lan-mdns) | the main transport |
| lite transport (`Noise_IK`, TCP, WebSocket) | [Tunnel: lite devices](tunnel.md#lite-devices), [Client protocol: lite](protocol.md#lite-transport-embedded-clients) | the LAN/VPN transport |
| pairing: ticket, one-time code, `jonggrang://pair` URI, QR, human approval, rate limits | [Tunnel: pairing](tunnel.md#pairing-in-practice), [Pairing URI](protocol.md#pairing-uri) | `peer add` |
| modes and scope (`--project`, `--session`) | [Tunnel: modes](tunnel.md#modes-in-practice), [scope](tunnel.md#scope-sessions-and-projects) | what a peer may do |
| stream header `JGT\x01`, one ALPN per stream kind | [Client protocol: stream kinds](protocol.md#stream-kinds) | the new `peer` stream kind |
| `tunnel.log`, `revoke`, `mode`, QUIC close codes | [Tunnel: security model](tunnel.md#security-model) | logging and cutting off |
| link bus (`messages` table, inbox delivery, stop gate) | [`crates/jg-link`](architecture.md#jg-link-the-link-bus) | delivering remote messages to local agents |
| operator MCP tools (`task_list`, `task_get`, `team_status`, `events_wait`) | [Operator MCP](operator-mcp.md) | phase 2 board views and task results |
| secret redactor, credential-store guard | [Security](security.md), [guards](guards.md#credential-stores) | messages and results pass the same redaction; agents cannot read `peers.json` |

The new code is small: a `peer` stream kind in `crates/jg-tunnel`, a
`peers.json` store next to `devices.json`, an outbox table, and the
`peer` CLI and MCP pieces.

## Transports and how one is picked

![Transport order when one peer dials the other: 1, iroh on the LAN, found by mDNS; 2, iroh direct across the internet with hole punching; 3, iroh through a relay that sees only ciphertext; 4, lite (TCP plus Noise) only when a lite address is saved, such as a VPN or Tailscale IP. peer add --lite makes lite first for that peer; --transport pins one.](img/peers-transports.svg)

*iroh is the default and needs no setup; lite is used only when you give a
peer a lite address.*

Both transports authenticate both ends by their ed25519 public keys and
encrypt end to end. A relay or a router in between sees only ciphertext.

| Transport | What | When it is used |
|---|---|---|
| **iroh** | QUIC with TLS 1.3 between the two keys. Finds the peer by mDNS on the LAN, then direct addresses, then n0's DNS lookup; hole punching; a relay when no direct path works | the default. Works on a LAN with no internet (mDNS), behind NAT, and across the internet |
| **lite** | plain TCP to a configured address, with a `Noise_IK` handshake and ChaCha20-Poly1305 records; optionally WebSocket on the same port | a LAN or VPN (Tailscale, WireGuard) where UDP or multicast is blocked, or a host where iroh cannot run. No NAT traversal, no relay |

Selection order when B dials A:

1. **iroh, local first.** mDNS on the LAN, then the addresses saved at
   pairing. A direct path is used whenever one works.
2. **iroh, relay.** When no direct path works and relays are on.
3. **lite.** Only when the peer was added with a lite address
   (`peer add --lite 10.0.0.5:7394`) or the iroh attempt failed and a lite
   address is saved. Port 7394 is the default.

`peer add --lite ADDR` makes lite the first choice for that peer (e.g. a
Tailscale IP with UDP blocked). `--transport iroh|lite` pins one and turns
the fallback off. `peer list` shows the transport each live link uses.

Plainly: on the same Wi-Fi or office LAN, iroh finds the other server by
mDNS and connects directly. Across the internet, iroh connects directly
after hole punching, or through a relay. On a VPN that blocks UDP, or a
machine without iroh, use lite with the VPN address.

## Phase 1: pairing and messages

### Pairing

```bash
# on server A
jonggrang peer invite --mode control --project api   # prints a ticket, a code, a jonggrang://pair URI and a QR code

# on server B
jonggrang peer add <ticket|uri> --code ABCD-EFGH --name a
jonggrang peer add --lite 10.0.0.5:7394 --host <A's host id> --code ABCD-EFGH --name a
```

![Peer pairing as a sequence: A's user runs peer invite and gets a ticket and a one-time code; the code goes to B's user out of band; B's user runs peer add; B's daemon dials A with the code; A's user approves B (a human yes); A tells B its mode on A; B sends its host id, addresses and name; B's user is asked what A may do on B; B sends that grant; both sides write one row in peers.json, with a mode per direction.](img/peers-pairing.svg)

*One code, two human answers: A's user decides what B may do on A, B's
user decides what A may do on B.*

- **One pairing, both directions.** Today two-way needs two tunnel
  pairings. `peer add` does it with one code exchange: it is the tunnel's
  pairing with one extra step. After A approves B, B sends its own host
  id, addresses and a name over the same stream, and **B's user is asked**
  which mode and scope A gets on B. Both sides end with one row in
  `peers.json` for the other, holding the mode in each direction. Neither
  side grants anything it was not asked about.
- A peer is one record, so one `peer remove` on either side ends both
  directions (the other side is told), while `peer mode` and `peer scope`
  change only what the other side may do **here**.
- Default mode both ways: `read-only` for the board, plus messages. A peer
  must be raised to `control` to delegate tasks (phase 2).
- Approval is a human yes on each side, at the terminal or in candi,
  through the existing confirm broker. Agents cannot run `peer invite`,
  `peer add`, `peer rename`, `peer remove` or `peer mode` (`$JG_AGENT` is
  refused, as for `tunnel pair`).
- The code is one-time, lives 10 minutes, and has the same rate limits as
  tunnel pairing.

`peer list` shows each peer: name, id prefix, the mode **you** granted it,
the mode it granted you, scope (here, and `/ there:` the projects it
gives you), transport, online or not, and queued messages.
`peer mode <peer> <mode>` and `peer scope <peer> --project P` (or
`--agents on|off`) change what it may do here; the peer is told at once (a `mode` envelope) and its
`peer list` shows the new mode and scope it received. `peer rename <peer>
<new>` changes only the name you use here. `peer remove <peer>` revokes it here and closes
its links at once; the other side sees `revoked` and stops retrying. If
the other side was offline at the time, its next dial is refused with the
`revoked` close code (`peers.json` remembers removed keys, until the key is
paired again), so it still learns it, marks the peer `revoked by peer`
and stops dialing. It does not have to dial first: your tunnel daemon
dials it to deliver the revoke (retrying from 30 s doubling to 1 h, for at
most 7 days), and your `peer list` shows it as `removing (revoke pending)`
until it acks. `peer log` records `revoke_sent`, `revoke_acked`,
`revoke_retry` (a failed try) and `revoke_gave_up`. Pairing the same peer
again cancels the pending revoke. If B's user declines a pairing, A's `peer invite` reports
`declined` (not `no answer`) on either transport.

### Per-peer mode and scope

![Peer modes. Each side grants the other a mode and a project scope, stored on the granting side, so the two directions are independent. read-only: read boards in scope and message agents in scope. control: also offer tasks (phase 2), each accepted by a human or the local lead. full: not offered to peers; shell, exec, ssh, term and fwd stay tunnel-device features. Scope is by project, none until named. peer remove on either side ends both directions; peer mode and peer scope change only what the other side may do here. A peer can never run a command, type into a pane, attach, read files, touch memory or leases, approve reviews, add agents or reach a project outside its scope.](img/peers-modes.svg)

*A mode is per direction: what you grant a peer limits it here, and says
nothing about what it lets you do there.*

Each side stores, per peer:

- **mode**: `read-only` (board views, messages), `control` (also delegated
  tasks), never `full`. A peer gets no shell, no exec, no ssh, no term and
  no fwd streams in any mode: those stay tunnel-device features.
- **projects**: which of this server's projects the peer may see and
  message into. Default: none until named at approval. A message to an
  agent in another project is refused.
- **agents**: whether the peer sees this server's agents in those
  projects (`peer scope <peer> --agents on|off`). Default: off.

Unlike tunnel devices, scope here is **per peer**, not per daemon.

### Agent sharing

A peer does not see your agents unless you share them with it:

```bash
jonggrang peer scope lab --agents on     # lab sees our agents in its projects
jonggrang peer scope lab --agents off    # and no longer
jonggrang peer scope lab --project api --agents on   # both at once
```

- **What leaves**, per project in the peer's scope: each agent's name,
  role, status (`working`, `idle` …) and current task id. Task titles
  stay what the board already shows the peer; pane output, context use,
  harness, leases and goals never leave. With sharing on, the board's
  tasks and approvals also carry their assignee names.
- **How it travels.** The agents ride on the board the peer reads
  (`board_get`), so each read counts against the 30 board reads a minute
  that peer may make (then `rate_limited`). Nothing is pushed.
- **It reaches the other side** as mode and scope do: in every hello and
  in a `mode` envelope at once (`mode_changed` in its `tunnel.log`, `mode_out` in
  ours). The live link closes and reconnects, so the next read already
  follows the new setting. `peer list` shows `+agents` after the scope it
  applies to (ours, and `/ there:` the peer's).
- **On the other side**, `link_list` and `jonggrang link list` list the
  peer's agents as `<agent>@peer` rows (`<agent>@peer/project` when it
  shares more than one project), read live through the tunnel daemon
  (`unavailable: offline` when it cannot be reached), and
  `jonggrang status --peers` shows `agents: worker-1 (worker, working t3)`
  under each board. Messages still go to any agent name in scope, shared
  or not; an unknown one is still refused (`unknown_agent`).
- **An older peer** (no `agents` in its grant) reads as not sharing, and
  sees our setting only as a richer board.

### Messages across servers

An agent on B writes:

```text
link_send {to: "lead@a", message: "t7 on B needs the /v2/users schema; can A's team add it?"}
```

- `name@peer` addresses an agent by name (or id) on the peer called
  `peer` (the local name from `peer list`). `*@peer` sends one copy to each
  agent of the scoped project there. A bare name stays local, as today.
- `@peer` with a project: `lead@a/api`. Needed only when the peer scope
  holds more than one project.
- **Store and forward.** The message goes to a local `peer_outbox` table
  first, then out over the peer stream. A stays down: it waits, survives
  restarts, and is sent when A comes back (retry with backoff). The sender
  sees `queued for a (message N): the tunnel daemon sends it when a is
  reachable`, and the project's events get `peer.delivered` (or
  `peer.refused`) once the peer acks it. Still undelivered after
  `peers.outbox_expiry` (default 7 days): dropped as `expired`
  (`peer.expired`) and the sender is told.
- **On A**, the peer daemon writes it into the project's link bus
  (`messages` table) with sender `worker-2@b`. The agent gets it the
  normal way: `[Link: …]` then `From "worker-2@b":`. A reply to
  `worker-2@b` goes back the same way.
- **Acks.** A acks a message once it is in A's ledger (delivered), not
  when an agent read it. `link_list` shows queued, delivered, refused and
  expired counts per peer.
- Messages pass the secret redactor on both sides and are capped
  (64 KiB each).

## Phase 2: tasks across servers

### Delegation

A lead on B adds a task to A's board:

```text
task_add {id: "users-schema", board: "@a", title: "...", goal: "...", paths: [...], accept: "cargo test -p api"}
```

`board` is `@peer`, or `@peer/project` when A's scope for B holds more
than one project. The task needs an `id` (it becomes `users-schema@a` on
B) and cannot have `deps`.

- **Checks on B.** A must have given B mode `control` (`peer list`,
  column *received*); else `task_add` is refused. At most 10 offers an
  hour go to one peer.
- **Checks on A.** A's tunnel refuses a `task_offer` from a peer it gave
  only `read-only`, or for a project outside that peer's scope; B's proxy
  then ends as `refused`.
- **Paths stay inside the project.** A path that is absolute, starts with
  `~`, has a `..` component, names a drive or uses `\`, or names a `.git`
  or `.jonggrang` directory (also inside `{a,b}`) is refused by B's
  `task_add`. If one reaches A anyway, A refuses the offer back with the
  reason (B's proxy ends `refused`) and logs it (`peer.task_refused`); it
  is never listed as waiting, so `--yes` and `peer_tasks: auto` cannot
  accept it. An offer that fails any other task check (a bad glob, no
  title) is refused back the same way.
- **Acceptance.** The offer is stored on A and A's lead gets a message
  with the title, the paths and the gate command. Nothing reaches A's
  board until it is accepted, because the `accept` command comes from B and
  runs on A under `sh -c`:

  ```bash
  jonggrang peer offers                       # waiting offers, with the gate each would run
  jonggrang peer accept b/users-schema        # shows the gate and asks; --yes skips the question
  jonggrang peer refuse b/users-schema --reason "not on this server"
  ```

  The user, or A's lead (role `lead`), runs these; other agents are
  refused. `peer_tasks: auto` in A's `jonggrang.yaml` accepts every offer
  without asking (default: `accept`, each one is decided by hand).
- **On A** the accepted offer is a normal task, with A's leases, A's gate
  and A's commit. It keeps its id, or becomes `users-schema-b` when that
  id is taken. Its goal says who delegated it.
- **On B** the board shows a **proxy task** `users-schema@a`. Its status
  follows A's task (`task_event`): queued, claimed, running, review,
  blocked, done. `refused` and `revoked` show as blocked.

### Waiting and results

- `task_wait {on: "users-schema@a"}` works across servers: B's agent
  keeps its task and is woken with `▶ resume` when A's task is done,
  blocked or refused (or the peer is revoked).
- `task_get {id: "users-schema@a"}` shows the remote status and, once
  done, the result (`task_result`): the status, the commit hash and
  message, the files touched, the gate result, and the task's learnings.
  The resume prompt shows the same summary. Learnings are **not** written
  into B's memory (they are about A's code); B's lead may add them.
- The delegating agent (or B's lead) also gets a message from `jonggrang`
  when the proxy is refused, blocked, in review, done or revoked.
- **Revoke.** Removing the peer (`peer remove`) ends its delegated tasks:
  B's proxies become `revoked` (each waiting agent is woken).
- The code itself stays in A's repository. Getting it to B (a push, a
  pull request, `tunnel cp`) is outside this design.

### Combined board

`jonggrang status --peers` shows the local board plus a **PEERS** section,
one block per paired peer (`--json`: a `peers` array next to the local
board; `--watch` redraws both):

```
 PEERS
   @a  online/iroh · read-only here, control there
     api  3 tasks · 1 approval · 1 done · 1 running
       ✔ api-schema  done      Users schema
       ● api-routes  running   Routes
       ◇ api-docs    approval  Docs
       approval api-docs  code ✔, security …
       agents: worker-1 (worker, working api-routes), lead (lead, idle)
     delegated from here:
       ● users-schema@a  running  Users schema
   @c  offline, last seen 3h ago · control here, read-only there · 2 queued
     delegated from here:
       ◆ ci-fix@c  blocked  Users schema  (needs a token)
     1 task offer(s) waiting here: jonggrang peer offers
```

- **Online peer**: its boards, one per project in the scope it gives us,
  read live over the peer link (`board_get` / `board`, below) through
  this server's tunnel daemon. Each board has the project, its tasks (id,
  title, status, deps), approvals with their review lanes, and counts per
  status. The peer builds it from its ledger with the same fields as the
  operator's `team_status` and cuts it to our scope before it leaves:
  **agents (name, role, status, current task id), and the assignee names
  that would reveal them, only when the peer shares them** (`peer scope
  --agents on` there; else `agents: not shared`).
  Leases, events, goals, paths, gates and memory never leave; titles go
  through the secret redactor and are cut to 200 characters. A peer may
  read 30 boards a minute (then `rate_limited`). A board
  too large for one line drops its finished tasks first (`finished tasks
  left out`).
- **Offline peer** (or no daemon here): `offline, last seen …` from the
  last link event in `tunnel.log`, and how many messages and task
  envelopes from this project wait in its outbox (`N queued`).
- **What this side knows** about each peer, online or not: the proxy
  tasks delegated to it from here (`id@peer` and their status), and its
  task offers waiting here. These are read from the local ledger and
  never sent.
- A peer whose jonggrang predates boards shows `board: the peer's
  jonggrang does not serve boards (upgrade it)`; messages and tasks still
  work.

The interactive board has a read-only **peers view** (`p`, shown only
when this server has a peer): each peer's mode, scope, transport, online
state, queued and expired counts, state and shared agents, the proxy tasks
delegated to or from peers, and the last `peer log` lines. See
[Keybindings: Peers view](keybindings.md#peers-view).

## Commands and tools

All of these exist (`jonggrang peer --help`).

| Command or tool | Phase | What |
|---|---|---|
| `jonggrang peer invite [--mode M] [--project P]… [--expires D] [--lite] [--no-qr] [--as NAME]` | 1 | print a ticket, a one-time code, a `jonggrang://pair` URI and a QR code for another server |
| `jonggrang peer add <ticket\|uri> [--code C] [--name N] [--as NAME]` | 1 | pair with the server of the ticket; both sides approve |
| `jonggrang peer add --lite ADDR[:PORT] --host ID [--code C] [--name N] [--as NAME]` | 1 | the same over lite to a LAN or VPN address |
| `jonggrang peer list` | 1 | peers, modes both ways, scope, transport, online, queued messages |
| `jonggrang peer remove <peer>` | 1 | revoke a peer here and close its links |
| `jonggrang peer rename <peer> <new>` | 1 | rename a peer here only (duplicates refused) |
| `jonggrang peer mode <peer> <read-only\|control>` | 1 | change what the peer may do here (the peer is told) |
| `jonggrang peer scope <peer> [--project P…] [--agents on\|off]` | 1 | change which projects the peer sees, and whether it sees our agents there (the peer is told) |
| `jonggrang peer log [-n N]` | 1 | peer events (pair, connect, message in/out, refuse, revoke); also in `tunnel log` |
| `link_send {to: "name@peer"}` | 1 | message an agent on a peer (store and forward) |
| `link_list`, `jonggrang link list` | 1 | also lists peers, with queued, delivered, refused and expired counts, and their agents as `<agent>@peer` rows when they share them |
| operator `peer_list`, `peer_log`, `link_list`, `link_send` | 1 | the same from a browser or SDK client ([Operator MCP](operator-mcp.md)); no pairing, revoke, mode or scope |
| `task_add {board: "@peer"}` (lead) | 2 | delegate a task to a peer's board |
| `jonggrang peer offers [--all]` | 2 | task offers from peers, with the gate each would run here |
| `jonggrang peer accept <peer/id> [--yes]` | 2 | accept an offer: it becomes a local task (user or lead only) |
| `jonggrang peer refuse <peer/id> [--reason T]` | 2 | refuse an offer; the peer's proxy ends with the reason |
| `task_wait {on: "id@peer"}` | 2 | wait for a peer's task |
| `task_get {id: "id@peer"}`, `jonggrang task get id@peer` | 2 | a peer task's status and result |
| `jonggrang status --peers [--watch] [--json]` | 2 | the combined board: the local board plus each peer's board in scope, proxy tasks, offline peers with last seen and queued |

Every command takes `--json`. `invite`, `add`, `rename`, `remove`, `mode`
and `scope` refuse to run for an agent.

New file, in the tunnel dir (`0600`, a credential store agents cannot
read): `peers.json`, one row per peer: host id, local name, addresses
(iroh and lite), mode granted, mode received, projects, projects
received, agents (shared with it) and agents received (kept up to date by
the peer's `mode` envelopes), added, expiry.
The outbox lives in each project's ledger.

## Wire protocol sketch

A new stream kind over the existing tunnel, both transports:

| Kind | ALPN | Who may open |
|---|---|---|
| peer | `jonggrang/peer/1` | a key in `peers.json`, not a plain tunnel device |

- Either side may dial. One connection per pair of peers; if both dial at
  once, the connection from the lower host id wins and the other closes.
- After `JGT\x01`, a hello line each way:
  `{"v": 1, "host": "<id>", "name": "b", "version": "0.48.0", "features": ["msg", "task"]}`,
  plus `"grant": {"mode": "control", "projects": ["api"], "agents": true}`: what
  the sender gives the receiver there (`agents` left out while off; a `mode`
  envelope carries the same object when it changes).
  The intersection of `features` is what the link may carry.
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
- Types: `msg` (phase 1); `task_offer`, `task_accept`, `task_refuse`,
  `task_event`, `task_result` (phase 2).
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

The pairing exchange rides the tunnel's `pair` stream (iroh, or lite on
port 7394), one JSON line each step, B being the side that runs `peer add`:

1. B → A: `{"code": "ABCD-EFGH", "name": "b", "peer": true}`. Only a peer
   invite's code matches a request with `peer`, and only a device offer's
   code matches one without it. A mismatch counts as a wrong code (same rate
   limits).
2. A's user approves. A → B:
   `{"ok": true, "peer": true, "mode": "control", "host": "<A's id>", "name": "a", "iroh": "jgt1…", "lite": ["10.0.0.5:7394"]}`
   (or `{"ok": false, "peer": true, "error": "…"}`).
3. B's user decides what A may do on B. B → A:
   `{"ok": true, "granted": "read-only", "iroh": "jgt1…", "lite": […]}`
   (or `{"ok": false, "error": "…"}`, and A saves nothing).
4. A saves its `peers.json` row for B and answers `{"ok": true}`. Then B
   saves its row for A.

A daemon dials a peer when it has queued envelopes for it and no link is
up: iroh first (the saved ticket, else by id alone), then lite when lite
addresses are saved, unless `transport` pins one. A failed dial is retried
with backoff from 1 s up to 60 s. On every tick (2 s) the daemon re-reads
`peers.json`: a removed or expired peer's link closes with `revoked`, and a
peer whose mode or scope changed is closed with `mode changed`.

## Security

- **Who can talk.** Only keys in `peers.json`, paired with a code and a
  human yes on both sides. A tunnel device is not a peer, and a peer is
  not a tunnel device: one key in `devices.json` cannot open the `peer`
  stream, and a peer key cannot open term, exec, ssh, candi or fwd.
- **What a peer can do here**, by mode: `read-only` reads the boards in
  scope and sends messages to agents in scope; `control` also offers tasks.
- **What a peer sees of our agents.** Nothing by default: boards leave
  without agents or assignee names. Only after `peer scope <peer> --agents
  on` does a board it reads carry, per project in its scope, each agent's
  name, role, status and current task id (and the assignees of tasks and
  approvals). Never pane output, context use, the harness, leases or
  goals. These reads share the 30 a minute limit.
- **What a peer can never do**, in any mode: run a command or a shell,
  type into a pane, attach, read files, read or write memory, edit leases,
  approve reviews, add agents, change this side's peer settings, or reach
  a project outside its scope. A delegated task's `accept` runs only after
  a human (or this side's own lead, if configured) accepted it.
- **Agents.** Agents cannot pair, revoke or change peers, and cannot read
  `peers.json`. An agent can message a peer only through `link_send`,
  inside the peer's scope.
- **Logging.** Every pair, connect, message in and out (ids and sizes,
  not bodies), refusal, task offer and revoke goes to `tunnel.log`
  (`peer log`).
- **Revoke.** `peer remove` and `peer mode` close live links at once (QUIC
  close codes as for devices). The outbox for a removed peer is dropped.
  A peer that was offline is dialed until it acks the revoke (7 days at most).
- **Rate limits.** Per peer: 60 messages a minute and 1000 an hour,
  64 KiB each, 10 task offers an hour, 30 board reads a minute. Over the
  limit: refused with `rate_limited`, and logged.
- **Redaction.** Message bodies, task titles, goals and results pass the
  secret redactor on the way out and on the way in; so does every string
  of a board a peer reads (titles above all).
- **Task offer paths.** An offer may lease only paths inside the project:
  absolute, `~`, `..`, drive, `\`, `.git` and `.jonggrang` paths are
  refused back to the sender and logged, whatever `peer_tasks` says.

## Threat model additions

These are in the [threat model](threat-model.md) (P8, S9, W9 to W12), with
the status reached there. In short:

- **P8 Peer server**: another jonggrang server paired as a peer, and every
  agent on it (which may be prompt-injected). Controls: messages, task
  offers and board reads within the mode and scope granted to it.
  Trusted for: nothing beyond that scope.
- **Surface S9 Peer stream** (`jonggrang/peer/1`): the hello, envelopes,
  acks, delegated tasks.
- **W9** A peer, or an injected agent on it, gets code to run here: an
  `accept` command in a task offer, text in a message that a local agent
  obeys (prompt injection across servers, P1 through P8), or a crafted
  envelope. Status: offers need a human yes (or `peer_tasks: auto`), and
  offers that would lease paths outside the project are refused back
  whatever the setting; messages are marked `From "x@peer"` so agents and
  leads know where they came from.
- **W10** A peer reaches a project outside its scope or a stream kind
  outside its mode (address tricks such as `lead@a/../other`, a `*`
  broadcast, a forged `project`).
- **W11** Floods and replays: message storms, board-read storms, huge
  bodies, replayed envelopes. Rate limits (board reads included), size
  caps and the seen-id window cover it.
- **W12** A stolen `host.key` makes the thief this server for every peer.
  Revoke the peer on the other side; a new key needs a new pairing.

## Failure cases

| Case | What happens |
|---|---|
| peer offline | messages wait in the outbox and go out when it is back; `link_send` says `queued`; `peer list` shows the queue. Still undelivered after `peers.outbox_expiry` (default 7 days, `0` = never): the envelope is dropped as `expired` (event `peer.expired`), the sender gets a `jonggrang` message naming the message or task offer and the peer, and a delegated offer's proxy becomes `blocked` (`offer expired: <peer> was unreachable for 7d`), waking a `task_wait` on it |
| peer revoked us | the link closes with code `revoked`; the outbox for it is dropped and each waiting sender is told; `peer list` shows `revoked by peer` |
| we revoked the peer | its links close at once (a bye with code `revoked`). If it was offline, our tunnel daemon dials it to deliver the revoke, retrying with backoff (30 s to 1 h) until it acks or 7 days pass, and `peer list` shows `removing (revoke pending)` meanwhile; a dial from it is refused with code `revoked` too. It applies the revoke as over a live link: `revoked by peer`, its outbox for us dropped, each waiting sender told |
| a project leaves the daemon's served projects | its messages that already had a `seq` are refused (`project_gone`) and the sender is told; later seqs are not held behind them (the link resyncs). Unnumbered ones wait for the project to come back |
| version mismatch | the hello carries `v` and `features`. A higher `v`: refused with `upgrade jonggrang on <peer>`. A missing feature (`task` on an older peer): the tools that need it say so; messages still work |
| peer's address changed | iroh finds it again by id (mDNS, DNS, relay); a lite peer needs `peer add --lite NEWADDR` again, or a saved iroh path |
| recipient agent unknown or gone | refused with `unknown_agent`; the sender is told |
| delegated task refused or blocked on A | B's proxy task becomes `blocked` with A's reason; a `task_wait` on it is woken |
| link drops mid-stream | unacked envelopes are resent after reconnect; duplicates are dropped by id |

## Open questions

Decided: a peer does **not** see the other side's agents by default; each
side opts in per peer with `peer scope <peer> --agents on`
([Agent sharing](#agent-sharing)). Agent names and what they work on say
a lot about a team, so sharing them is an explicit choice, like the scope.

Decided: browser and SDK clients stay **operator clients**. They read peer
state (`peer_list`, `peer_log`, `peer_status`, `link_list`) and send
messages to `name@peer` (`link_send`, control mode), but never pair,
revoke, or change a peer's mode or scope: those set what another server
may do here, so they need the host's user, not a remote client
([Feature → API](api.md#feature--api)).

Still to decide, once peers are in use:

- Is `@peer` addressing enough, or do people want `@peer/project` always?
- Should delegated task results carry a patch, so B can apply the change
  without access to A's remote?
- One mode set for both messages and tasks, or separate switches?
- Should peers get `full`-like trust for one's own machines (auto-accept
  offers, no human yes)?
- Groups of more than two servers: pairwise only, or a shared invite?

## See also

[Tunnel](tunnel.md) · [Client protocol](protocol.md) ·
[Operator MCP](operator-mcp.md) · [Security](security.md) ·
[Threat model](threat-model.md) · [Architecture](architecture.md)
