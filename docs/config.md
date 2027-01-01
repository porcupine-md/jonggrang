# Project config keys

A project's `jonggrang.yaml` holds its team (agents, tabs, placement,
autoscale, watchdog …: see [Teams](teams.md)) and the settings of the
features below. This page lists the keys outside the team layout. Keys
documented on their feature's page are linked from here.

| Key | Default | Page |
|---|---|---|
| `peer_tasks` | `accept` | [Peers: delegation](peers.md#delegation) |
| `peers.outbox_expiry` | `7d` | [below](#peers) |
| `forge` | from the git remote | [Forges](forges.md) |
| `notify` | | [Notifications](notifications.md) |
| `bot` | | [Repository bot](bot.md) |

## Peers

Settings for [links to other jonggrang servers](peers.md).

```yaml
peer_tasks: accept        # or `auto`: accept every task offer from a peer without asking
peers:
  outbox_expiry: 7d       # drop envelopes still undelivered after this long; 0 = never
```

| Key | Values | What it does |
|---|---|---|
| `peer_tasks` | `accept` (default), `auto` | `auto` accepts task offers from peers without a human's yes ([Delegation](peers.md#delegation)) |
| `peers.outbox_expiry` | a duration: `45s`, `90m`, `12h`, `7d`, `2w`, a sum such as `1h30m`, or a bare number of seconds; `0` or `never` | How long a message or task envelope for a peer may wait undelivered in the project's outbox. Past it, the envelope is dropped and marked `expired` (event `peer.expired`), its sender gets a message from `jonggrang`, and a delegated task offer's proxy becomes `blocked`. Default `7d`. A value that does not parse counts as the default. |

The limit is checked by the tunnel daemon on each outbox pass and queue
poll. An envelope past it also counts as `expired`, not `queued`, in
`link_list` and `jonggrang link list` before that check marks it
([Failure cases](peers.md#failure-cases)).
