# Peers: jonggrang talking to jonggrang

`jonggrang peer` pairs two jonggrang servers so that each knows the other
and both can talk. Agents on one server message agents on the other, and a
lead hands a task to the other server's board and gets the result back.

Peers are **pairwise links**. Each pair of servers has its own pairing, its
own modes and its own scope. Nothing is routed through a third server: a
message from A to B goes from A to B directly, never through C. Each server
keeps its own ledger, leases and gates, and a peer never edits the other's
checkout.

![Peers overview: server A and server B each run a jonggrang tunnel daemon with a team, a ledger and a link bus. They are joined by one peer link: iroh first (mDNS on the LAN, direct QUIC, relay fallback), or lite (TCP plus Noise, optional WebSocket) to a configured LAN or VPN address. Over the peer stream flow agent messages (name@peer, store and forward, acks), delegated tasks, task_wait results (commit, learnings) and board status. Both directions are authenticated by public keys and encrypted end to end; each side keeps its own mode and project scope for the other.](img/peers-overview.svg)

## Contents

- [Peers and the tunnel](#peers-and-the-tunnel)
- [Quick start](#quick-start)
- [Pairing and trust](#pairing-and-trust)
- [Modes and project scope](#modes-and-project-scope)
- [Agent sharing](#agent-sharing)
- [Messages across servers](#messages-across-servers)
- [Delegated tasks](#delegated-tasks)
- [Revoking a peer](#revoking-a-peer)
- [Transports](#transports)
- [Command and tool reference](#command-and-tool-reference)
- [Status and monitoring](#status-and-monitoring)
- [Security](#security)
- [Troubleshooting](#troubleshooting)
- [See also](#see-also)

## Peers and the tunnel

The [tunnel](tunnel.md) gives **one direction of control**: a joined
device drives the host's teams through the [operator MCP](operator-mcp.md),
in the mode the host gave it, and the host cannot call back. Peers make
**one pairing work both ways**, with a mode per direction, and add agent
messages and tasks across servers. The tunnel itself is unchanged.

| | Tunnel + operator MCP | Peers |
|---|---|---|
| Who can call whom | the device calls the host, never back | both sides call each other |
| Pairings for two-way | two, independent (code, mode, scope, revoke each) | one, with a mode per direction |
| Modes | `read-only`, `control`, `full`, set by the host for the device | `read-only`, `control`, each side for the other; never `full` |
| Agent messages across servers | no | yes: `name@peer`, store and forward |
| Tasks across servers | only by hand as an operator (`task_add`), no `task_wait`, no result back | `task_add {board: "@peer"}`, `task_wait`, result comes back |
| Transports | iroh by default; lite for lite devices | iroh by default; lite only when configured |

![The tunnel: machine A, a device of B, runs tunnel connect B --operator over iroh to B's tunnel daemon, which runs mcp --operator in the mode B gave A and drives B's teams; B cannot call A over that pairing.](img/operator-tunnel.svg)

*The tunnel: the device (here A) drives the host (here B). For the host to
drive the device, pair again the other way, or pair as peers.*

With the tunnel alone, two-way control means pairing twice: each server
runs `tunnel up` and `tunnel pair`, and joins the other
([Operator MCP: over the tunnel](operator-mcp.md#over-the-tunnel-another-server)).
That gives two independent pairings, each with its own code, mode, scope
and revoke, and nothing ties them together. Neither carries agent
messages: `link_send` only writes rows in the local ledger
([jg-link](architecture.md#jg-link-the-link-bus)). A host also has a
device's key in `devices.json`, but no address or name to reach it by.

![Two-way with the tunnel alone: server A is a device of B (pairing 1, A drives B; code, mode, scope, log and revoke on B) and server B is a device of A (pairing 2, B drives A; all set on A). Nothing ties the two together, and neither carries agent messages or tasks.](img/peers-pair-twice.svg)

*Two-way with the tunnel alone is two separate pairings. Revoking one
leaves the other.*

## Quick start

Both servers need the tunnel daemon. A daemon serves the projects of its
recent projects list (`jonggrang projects`) that have a ledger; a peer
names a project by its directory name. To try it on one machine, give each
server its own `XDG_CONFIG_HOME` and `XDG_RUNTIME_DIR`, as the e2e
scenarios do.

**1. Pair the servers** (iroh, the default):

```bash
# server A, project `api` (a project where `up` ran is listed already)
jonggrang projects add ~/src/api          # the daemon serves projects in the recent list
jonggrang tunnel up --no-relay            # keep it running
jonggrang peer invite --mode control --project api

# server B, project `web`
jonggrang tunnel up --no-relay
jonggrang peer add <ticket> --code ABCD-EFGH --name a --grant read-only --project web
```

**2. Send a message:**

```bash
jonggrang link send lead@a "hello from B"   # on A, lead gets: From "human@<B's name>"
```

**3. Delegate a task.** A gave B `control`, so B's lead can offer a task
to A's board:

```text
task_add {id: "users-schema", board: "@a", title: "Users schema", goal: "...", paths: ["src/users/**"], accept: "cargo test -p api"}
```

On A, the user or the lead accepts it, and B's agents can wait for it:

```bash
jonggrang peer offers                     # on A: waiting offers, with the gate each would run
jonggrang peer accept b/users-schema      # on A: shows the gate and asks
```

```text
task_wait {on: "users-schema@a"}          # on B: woken when A's task is done
```

**Lite instead of iroh.** Add `--lite 127.0.0.1:7394` to both
`tunnel up`s, run `peer invite --lite` on A (it prints A's host id), and
pair with `peer add --lite ADDR --host ID` on B.

The e2e scenarios `peers-iroh`, `peers-lite`, `peers-tasks` and
`peers-lifecycle` ([End-to-end tests](e2e.md)) script all of it,
delegation, expiry and an offline revoke included.

## Pairing and trust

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

- **One pairing, both directions.** `peer add` is the tunnel's pairing
  with one extra step. After A approves B, B sends its own host id,
  addresses and a name over the same stream, and **B's user is asked**
  which mode and scope A gets on B. Both sides end with one row in
  `peers.json` for the other, holding the mode in each direction. Neither
  side grants anything it was not asked about.
- **A human yes on each side**, at the terminal or in candi, through the
  confirm broker. For scripts, `--yes` on `invite` and `--grant` /
  `--project` on `add` answer without a prompt. A decline on either side
  is reported as `declined` (not `no answer`) on either transport.
- **The code** is one-time, lives 10 minutes, and has the same rate limits
  as tunnel pairing. `--expires D` on `invite` makes the pairing itself
  expire (default: no expiry).
- **Only people pair.** Agents cannot run `peer invite`, `peer add`,
  `peer rename`, `peer remove`, `peer mode` or `peer scope` (`$JG_AGENT`
  is refused, as for `tunnel pair`).
- **Names.** `peer invite --as NAME` / `peer add --as NAME` pick the name
  you ask to be known by on the other side (default: the server's name,
  the hostname). The other side may still override it with `--name`, and a
  taken name gets `<name>-<id prefix>`. `peer rename <peer> <new>` renames
  a peer here only (`name@peer` changes; duplicates refused; the peer is
  not told).

A peer's identity is its server's host key, the same key the tunnel uses:
one key per server. `peers.json` lives in the tunnel dir (`0600`, a
credential store agents cannot read), one row per peer: host id, local
name, addresses (iroh and lite), mode granted, mode received, projects,
projects received, agents (shared with it) and agents received (kept up
to date by the peer's `mode` envelopes), added, expiry. The outbox lives
in each project's ledger.

## Modes and project scope

![Peer modes. Each side grants the other a mode and a project scope, stored on the granting side, so the two directions are independent. read-only: read boards in scope and message agents in scope. control: also offer tasks, each accepted by a human or the local lead. full: not offered to peers; shell, exec, ssh, term and fwd stay tunnel-device features. Scope is by project, none until named. peer remove on either side ends both directions; peer mode and peer scope change only what the other side may do here. A peer can never run a command, type into a pane, attach, read files, touch memory or leases, approve reviews, add agents or reach a project outside its scope.](img/peers-modes.svg)

*A mode is per direction: what you grant a peer limits it here, and says
nothing about what it lets you do there.*

Each side stores, per peer:

- **mode**: `read-only` (board views, messages; the default both ways) or
  `control` (also delegated tasks), never `full`. A peer gets no shell, no
  exec, no ssh, no term and no fwd streams in any mode: those stay
  tunnel-device features.
- **projects**: which of this server's projects the peer may see and
  message into. Default: none until named at approval. A message to an
  agent in another project is refused.
- **agents**: whether the peer sees this server's agents in those
  projects (`peer scope <peer> --agents on|off`). Default: off.

Unlike tunnel devices, scope is **per peer**, not per daemon.

`peer mode <peer> <read-only|control>` and `peer scope <peer> [--project
P…] [--agents on|off]` change what the peer may do **here**. The change
reaches the other side at once: the hello carries the mode and scope each
side grants the other, and `peer mode` / `peer scope` send a `mode`
envelope right away (queued until the link is up). The other side updates
the mode it received and the projects it may name in its `peers.json`,
its `peer list` shows them, and its `tunnel.log` gets a `mode_changed`
line. So after you raise a peer to `control`, its lead may delegate to you
without pairing again; after you lower it, its own `task_add` is refused
there before anything is sent. A peer on an older jonggrang (no grant in
its hello) still links; it keeps the mode from pairing.

## Agent sharing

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
  in a `mode` envelope at once (`mode_changed` in its `tunnel.log`,
  `mode_out` in ours). The live link closes and reconnects, so the next
  read already follows the new setting. `peer list` shows `+agents` after
  the scope it applies to (ours, and `/ there:` the peer's).
- **On the other side**, `link_list` and `jonggrang link list` list the
  peer's agents as `<agent>@peer` rows (`<agent>@peer/project` when it
  shares more than one project), read live through the tunnel daemon
  (`unavailable: offline` when it cannot be reached), and
  `jonggrang status --peers` shows `agents: worker-1 (worker, working t3)`
  under each board. Without sharing, the row says `agents: not shared`.
  Messages still go to any agent name in scope, shared or not; an unknown
  one is still refused (`unknown_agent`).
- **An older peer** (no `agents` in its grant) reads as not sharing, and
  sees our setting only as a richer board.

Agent names and what they work on say a lot about a team, so sharing them
is an explicit choice per peer, like the scope.

## Messages across servers

An agent on B writes:

```text
link_send {to: "lead@a", message: "t7 on B needs the /v2/users schema; can A's team add it?"}
```

The CLI equivalent is `jonggrang link send lead@a "…"`.

- **Addressing.** `name@peer` addresses an agent by name (or id) on the
  peer called `peer` (the local name from `peer list`). `*@peer` sends one
  copy to each agent of the scoped project there. `name@peer/project`
  (e.g. `lead@a/api`) picks the project, needed only when the peer's scope
  holds more than one. A bare name stays local.
- **Store and forward.** The body is redacted and capped at 64 KiB, then
  queued in the project's `peer_outbox` (event `peer.queued`). The sender
  sees `queued for a (message N): the tunnel daemon sends it when a is
  reachable`. The tunnel daemon sends it when the peer is reachable,
  retrying with backoff; a queued message survives restarts and is
  delivered once when the peer is back.
- **Acks.** The peer acks a message once it is in its ledger (delivered),
  not when an agent read it. The ack settles it: `peer.delivered`, or
  `peer.refused` with the reason. A refusal comes back to the sender as a
  message from `jonggrang`.
- **Delivery.** On A the message lands in the project's link bus with
  sender `worker-2@b`. The agent gets it the normal way: `[Link: …]` then
  `From "worker-2@b":`. A reply to `worker-2@b` goes back the same way.
- **Expiry.** An envelope still undelivered after `peers.outbox_expiry`
  (jonggrang.yaml, default `7d`; `0` = never; [Config](config.md#peers))
  is dropped and marked `expired` (event `peer.expired`). Its sender gets
  a message from `jonggrang` saying which message or task offer to which
  peer expired, and why. The daemon sweeps on each outbox pass for a link
  and on its queue poll (at most once a minute). `peer list` does not count
  expired envelopes as queued; `link_list` shows an `expired` count.
- **Counts.** `link_list` (MCP) and `jonggrang link list` have one row per
  peer: its address (`<agent>@peer`), status, and queued, delivered,
  refused and expired counts.

Messages pass the secret redactor on both sides.

## Delegated tasks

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
  board until it is accepted, because the `accept` command comes from B
  and runs on A under `sh -c`:

  ```bash
  jonggrang peer offers                       # waiting offers, with the gate each would run; --all adds decided ones
  jonggrang peer accept b/users-schema        # shows the gate and asks; --yes skips the question
  jonggrang peer refuse b/users-schema --reason "not on this server"
  ```

  The user, or A's lead (role `lead`), runs these; other agents are
  refused. `peer_tasks: auto` in A's `jonggrang.yaml` accepts every offer
  without asking (default: `accept`, each one is decided by hand;
  [Config](config.md)).
- **On A** the accepted offer is a normal task, with A's leases, A's gate
  and A's commit. It keeps its id, or becomes `users-schema-b` when that
  id is taken. Its goal says who delegated it.
- **On B** the board shows a **proxy task** `users-schema@a`. Its status
  follows A's task: queued, claimed, running, review, blocked, done.
  `refused` and `revoked` show as blocked. Each step is a `peer.task_*`
  event.
- **Expiry.** A task offer that stays undelivered past
  `peers.outbox_expiry` expires like a message, and its proxy becomes
  `blocked` with `offer expired: <peer> was unreachable for 7d`.

### Waiting and results

- `task_wait {on: "users-schema@a"}` works across servers: B's agent
  keeps its task and is woken with `▶ resume` when A's task is done,
  blocked, refused or expired (or the peer is revoked).
- `task_get {id: "users-schema@a"}` (and `jonggrang task get
  users-schema@a`) shows the remote status and, once done, the result:
  the status, the commit hash and message, the files touched, the gate
  result, and the task's learnings. The resume prompt shows the same
  summary. Learnings are **not** written into B's memory (they are about
  A's code); B's lead may add them.
- The delegating agent (or B's lead) also gets a message from `jonggrang`
  when the proxy is refused, blocked, in review, done or revoked.
- The code itself stays in A's repository. Getting it to B (a push, a
  pull request, `tunnel cp`) is up to you.

## Revoking a peer

A peer is one record, so one `peer remove` on either side ends both
directions, while `peer mode` and `peer scope` change only what the other
side may do here.

- **Live links close at once** with the `revoked` close code. The outbox
  for the removed peer is dropped, and its delegated tasks end: proxies
  become `revoked`, and each waiting agent is woken.
- **The other side learns it.** It marks us `revoked by peer`, drops its
  outbox for us (each waiting sender is told) and stops dialing.
- **An offline peer is told too.** `peers.json` remembers removed keys
  until the key is paired again, so a later dial from it is refused with
  `revoked`. It does not have to dial first: after `peer remove`, the
  tunnel daemon dials the removed peer (its last known iroh and lite
  addresses) to deliver the revoke, retrying from 30 s doubling to 1 h,
  until the peer acks or 7 days pass. The peer applies it as over a live
  link. Meanwhile `peer list` shows `removing (revoke pending)`, and
  `peer log` records `revoke_sent`, `revoke_acked`, `revoke_retry` (a
  failed try) and `revoke_gave_up`.
- **Pairing the same peer again** cancels a pending revoke.

## Transports

![Transport order when one peer dials the other: 1, iroh on the LAN, found by mDNS; 2, iroh direct across the internet with hole punching; 3, iroh through a relay that sees only ciphertext; 4, lite (TCP plus Noise) only when a lite address is saved, such as a VPN or Tailscale IP. peer add --lite pins lite for that peer.](img/peers-transports.svg)

*iroh is the default and needs no setup; lite is used only when you give a
peer a lite address.*

Both transports authenticate both ends by their ed25519 public keys and
encrypt end to end. A relay or a router in between sees only ciphertext.

| Transport | What | When to use it |
|---|---|---|
| **iroh** | QUIC with TLS 1.3 between the two keys. Finds the peer by mDNS on the LAN, then direct addresses, then n0's DNS lookup; hole punching; a relay when no direct path works | the default. Works on a LAN with no internet (mDNS), behind NAT, and across the internet |
| **lite** | plain TCP to a configured address, with a `Noise_IK` handshake and ChaCha20-Poly1305 records; optionally WebSocket on the same port (default 7394) | a LAN or VPN (Tailscale, WireGuard) where UDP or multicast is blocked, or a host where iroh cannot run. No NAT traversal, no relay |

**How one is picked.** A daemon dials a peer when it has queued envelopes
for it and no link is up:

1. **iroh, local first.** mDNS on the LAN, then the addresses saved at
   pairing (the ticket, else by id alone). A direct path is used whenever
   one works.
2. **iroh, relay.** When no direct path works and relays are on.
3. **lite.** When the iroh attempt failed and the peer has a lite address
   saved.

A peer paired with `peer add --lite ADDR` is **pinned** to lite: its
`peers.json` row has `transport: lite`, and the daemon dials only lite
(for example a Tailscale IP with UDP blocked). A failed dial is retried
with backoff from 1 s up to 60 s. `peer list` shows the transport each
live link uses.

In short: on the same Wi-Fi or office LAN, iroh finds the other server by
mDNS and connects directly. Across the internet, iroh connects directly
after hole punching, or through a relay. On a VPN that blocks UDP, or a
machine without iroh, use lite with the VPN address.

## Command and tool reference

Every command takes `--json` (`jonggrang peer --help`). `invite`, `add`,
`rename`, `remove`, `mode` and `scope` refuse to run for an agent.

| Command or tool | What |
|---|---|
| `jonggrang peer invite [--mode M] [--project P]… [--expires D] [--lite] [--no-qr] [--yes] [--as NAME]` | print a ticket, a one-time code, a `jonggrang://pair` URI and a QR code for another server, then wait for it |
| `jonggrang peer add <ticket\|uri> [--code C] [--name N] [--as NAME] [--grant M] [--project P]…` | pair with the server of the ticket; both sides approve |
| `jonggrang peer add --lite ADDR[:PORT] --host ID [--code C] [--name N] [--as NAME] [--grant M] [--project P]…` | the same over lite to a LAN or VPN address |
| `jonggrang peer list` | peers, modes both ways, scope, transport, online, queued, state |
| `jonggrang peer remove <peer>` | revoke a peer here and close its links |
| `jonggrang peer rename <peer> <new>` | rename a peer here only (duplicates refused) |
| `jonggrang peer mode <peer> <read-only\|control>` | change what the peer may do here (the peer is told) |
| `jonggrang peer scope <peer> [--project P…] [--agents on\|off]` | change which projects the peer sees, and whether it sees our agents there (the peer is told) |
| `jonggrang peer log [-n N]` | peer events (pair, connect, message in/out, refuse, revoke); also in `tunnel log` |
| `jonggrang peer offers [--all]` | task offers from peers, with the gate each would run here |
| `jonggrang peer accept <peer/id> [--yes]` | accept an offer: it becomes a local task (user or lead only) |
| `jonggrang peer refuse <peer/id> [--reason T]` | refuse an offer; the peer's proxy ends with the reason |
| `link_send {to: "name@peer"}`, `jonggrang link send name@peer …` | message an agent on a peer (store and forward) |
| `link_list`, `jonggrang link list` | also lists peers, with queued, delivered, refused and expired counts, and their agents as `<agent>@peer` rows when they share them |
| `task_add {board: "@peer"}` (lead) | delegate a task to a peer's board |
| `task_wait {on: "id@peer"}` | wait for a peer's task |
| `task_get {id: "id@peer"}`, `jonggrang task get id@peer` | a peer task's status and result |
| `jonggrang status --peers [--watch] [--json]` | the combined board: the local board plus each peer's board in scope, proxy tasks, offline peers with last seen and queued |
| operator `peer_list`, `peer_log`, `peer_status`, `link_list`, `link_send` | the same from a browser or SDK client ([Operator API](#operator-api)) |

<a id="open-questions"></a>

### Operator API

Browser and SDK clients read peer state and message peers' agents through
the [operator MCP](operator-mcp.md): `peer_list` (with `project`: that
project's queued, delivered, refused and expired counts and the peer's
shared agents), `peer_log` (limit, offset), `peer_status`, `link_list`
(agents and peer rows) and, in control mode, `link_send` to `name@peer`.
A project-scoped operator sees only the peers sharing one of its projects.

Remote clients **never** pair, revoke, or change a peer's mode or scope:
those settings decide what another server may do here, so they need the
host's user, not a remote client ([Feature → API](api.md#feature--api)).

## Status and monitoring

**`jonggrang peer list`** shows each peer: name, id prefix, the mode
**you** granted it, the mode it granted you, scope (here, and `/ there:`
the projects it gives you, with `+agents` where agents are shared),
transport, online (`yes/iroh`, `yes/lite`, `no`), queued count and state
(`active`, `expired`, `revoked by peer`, `removing (revoke pending)`).

**`jonggrang peer log [-n N]`** lists peer events from `tunnel.log`:
pair, connect, messages in and out (ids and sizes, not bodies), refusals,
task offers, mode changes, revokes and revoke retries.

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
  read live over the peer link through this server's tunnel daemon. Each
  board has the project, its tasks (id, title, status, deps), approvals
  with their review lanes, and counts per status. The peer builds it from
  its ledger with the same fields as the operator's `team_status` and cuts
  it to our scope before it leaves: **agents (name, role, status, current
  task id), and the assignee names that would reveal them, only when the
  peer shares them** (`peer scope --agents on` there; else
  `agents: not shared`). Leases, events, goals, paths, gates and memory
  never leave; titles go through the secret redactor and are cut to 200
  characters. A peer may read 30 boards a minute (then `rate_limited`). A
  board too large for one line drops its finished tasks first
  (`finished tasks left out`).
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

### The board's Peers tab

`p` in `jonggrang board` (shown only when this server has a peer) opens a
read-only peers view: each peer's mode, scope, transport, online state,
queued and expired counts, state and shared agents, the proxy tasks
delegated to or from peers, and the last `peer log` lines
([Keybindings: Peers view](keybindings.md#peers-view)).

## Security

- **Who can talk.** Only keys in `peers.json`, paired with a code and a
  human yes on both sides.
- **Key separation.** A tunnel device is not a peer, and a peer is not a
  tunnel device: a key in `devices.json` cannot open the `peer` stream,
  and a peer key cannot open term, exec, ssh, candi, fwd or operator
  streams.
- **What a peer can do here**, by mode: `read-only` reads the boards in
  scope and sends messages to agents in scope; `control` also offers
  tasks.
- **What a peer sees of our agents.** Nothing by default: boards leave
  without agents or assignee names. Only after `peer scope <peer> --agents
  on` does a board it reads carry, per project in its scope, each agent's
  name, role, status and current task id (and the assignees of tasks and
  approvals). Never pane output, context use, the harness, leases or
  goals.
- **What a peer can never do**, in any mode: run a command or a shell,
  type into a pane, attach, read files, read or write memory, edit leases,
  approve reviews, add agents, change this side's peer settings, or reach
  a project outside its scope. A delegated task's `accept` runs only after
  a human (or this side's own lead, or `peer_tasks: auto`) accepted it.
- **Agents.** Agents cannot pair, revoke or change peers, and cannot read
  `peers.json`. An agent can message a peer only through `link_send`,
  inside the peer's scope. Incoming messages are marked `From "x@peer"`
  so agents and leads know where they came from.
- **Logging.** Every pair, connect, message in and out (ids and sizes,
  not bodies), refusal, task offer and revoke goes to `tunnel.log`
  (`peer log`).
- **Revoke.** `peer remove` and `peer mode` close live links at once (QUIC
  close codes as for devices). The outbox for a removed peer is dropped.
  A peer that was offline is dialed until it acks the revoke (7 days at
  most). See [Revoking a peer](#revoking-a-peer).
- **Rate limits.** Per peer: 60 messages a minute and 1000 an hour,
  64 KiB each, 10 task offers an hour, 30 board reads a minute. Over the
  limit: refused with `rate_limited`, and logged.
- **Redaction.** Message bodies, task titles, goals and results pass the
  secret redactor on the way out and on the way in; so does every string
  of a board a peer reads (titles above all).
- **Task offer paths.** An offer may lease only paths inside the project:
  absolute, `~`, `..`, drive, `\`, `.git` and `.jonggrang` paths are
  refused back to the sender and logged, whatever `peer_tasks` says.

### Threat model

Peers are covered in the [threat model](threat-model.md) as P8, S9 and W9
to W12, with their status there. In short:

- **P8 Peer server**: another jonggrang server paired as a peer, and every
  agent on it (which may be prompt-injected). Controls: messages, task
  offers and board reads within the mode and scope granted to it.
  Trusted for: nothing beyond that scope.
- **S9 Peer stream** (`jonggrang/peer/1`): the hello, envelopes, acks,
  delegated tasks.
- **W9** A peer, or an injected agent on it, gets code to run here: an
  `accept` command in a task offer, text in a message that a local agent
  obeys (prompt injection across servers, P1 through P8), or a crafted
  envelope. Offers need a human yes (or `peer_tasks: auto`), and offers
  that would lease paths outside the project are refused back whatever the
  setting; messages are marked `From "x@peer"`.
- **W10** A peer reaches a project outside its scope or a stream kind
  outside its mode (address tricks such as `lead@a/../other`, a `*`
  broadcast, a forged `project`).
- **W11** Floods and replays: message storms, board-read storms, huge
  bodies, replayed envelopes. Rate limits (board reads included), size
  caps and the seen-id window cover it.
- **W12** A stolen `host.key` makes the thief this server for every peer.
  Revoke the peer on the other side; a new key needs a new pairing.

## Troubleshooting

### Failure cases

| Symptom | Cause | Fix |
|---|---|---|
| `link_send` says `queued`; `peer list` shows a queue | the peer is offline or unreachable | nothing: messages wait in the outbox and go out when it is back. Check `peer list` (online) and `peer log` |
| sender gets a `jonggrang` message that a message or task offer **expired**; a proxy is `blocked` with `offer expired: <peer> was unreachable for 7d` | still undelivered after `peers.outbox_expiry` (default 7 days): dropped as `expired` (event `peer.expired`); a `task_wait` on the proxy is woken | bring the peer back online and send again; raise `peers.outbox_expiry` (`0` = never) if peers are often down longer ([Config](config.md#peers)) |
| `peer list` shows `revoked by peer`; waiting senders are told their messages were dropped | the peer removed us: the link closed with code `revoked` and our outbox for it was dropped | pair again if both sides want it (`peer invite` / `peer add`) |
| `peer list` shows `removing (revoke pending)` | we removed a peer that was offline; our daemon dials it to deliver the revoke (30 s doubling to 1 h, up to 7 days); a dial from it is refused with `revoked` | nothing: it clears when the peer acks. `peer log` shows `revoke_retry` / `revoke_gave_up`. Pairing it again cancels the revoke |
| sender is told a message was refused with `project_gone` | a project left the daemon's served projects after its messages got a `seq`; later seqs are not held behind them (the link resyncs). Unnumbered messages wait for the project to come back | add the project back (`jonggrang projects add`) and send again |
| link refused with `peer protocol N is newer than ours …: upgrade jonggrang here` (or `… is older than ours …: upgrade jonggrang on the peer`) | the hello carries the protocol version `v` and `features`; the two sides speak different versions | upgrade the side the message names ([Update](update.md)) |
| a tool says the peer lacks a feature (e.g. `task` on an older peer); messages still work | the peer's jonggrang predates the feature | upgrade jonggrang on the peer |
| a lite peer stays offline after it moved | its address changed; iroh peers are found again by id (mDNS, DNS, relay), lite peers are not | pair again with `peer add --lite NEWADDR`, or use an iroh path |
| message refused with `unknown_agent` | the recipient agent is unknown or gone; the sender is told | check the peer's agents (`link_list` when shared) or use `*@peer` |
| message refused with `out_of_scope`, `mode`, `too_large` or `rate_limited` | the peer's scope or mode does not allow it, the body is over 64 KiB, or a rate limit was hit | ask the peer to widen scope or mode (`peer scope`, `peer mode` there), shorten the body, or wait |
| a delegated proxy task is `blocked` | A refused or blocked the task; the proxy carries A's reason and a `task_wait` on it is woken | read the reason with `task_get {id: "id@peer"}` and act on it |
| the link dropped mid-stream | network loss | nothing: unacked envelopes are resent after reconnect and duplicates are dropped by id |

## See also

[Tunnel](tunnel.md) · [Client protocol](protocol.md) ·
[Operator MCP](operator-mcp.md) · [Security](security.md) ·
[Threat model](threat-model.md) · [Architecture](architecture.md) ·
[Design note: peers](../docs/design/peers.md) (goals, reused pieces, wire
protocol, design questions)
