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
| `branch.base` | the remote's default branch | [Branches](branches.md#the-base-branch) |
| `notify` | | [Notifications](notifications.md) |
| `bot` | | [Repository bot](bot.md) |
| `context_budget` | each model's own window | [below](#context-budget) |
| `ask.allow_jonggrang_tools` | `true` | [below](#ask-mode) |

## Context budget

`context_budget` is the number of prompt tokens that count as 100 % context
use, for every agent: the board's bar, `status --json`'s `context_used`, and
the watchdog's percentages (`context_checkpoint`, `context_handoff`,
`restart_fresh_above`, `fresh_after_task_min`;
[How context use is measured](teams.md#how-context-use-is-measured)).

```yaml
context_budget: 200000    # optional: cap every agent at 200k, even on 1M models
```

Leave it out (the default) and each agent's budget is its model's real
window, decided in this order:

1. `JG_CONTEXT_WINDOW` (tokens) in the environment, else `context_budget:`
   here: an **explicit** budget, used as is.
2. The window the harness reports in its hook payload, when it sends one.
3. The model id: a `[1m]` suffix (`opus[1m]`, `claude-sonnet-5-5[1m]`)
   means 1,000,000. The launch model (`--model`, a profile's `model:`)
   wins over the id in the transcript.
4. 200,000.

An inferred budget (2–4) is never exceeded: once an agent's prompt grows past
it, the real window must be bigger, so the budget steps up to the next known
size (200k → 1M) and stays there for that agent and model. `context_used` is
above 1.0 only with an explicit budget the agent has outgrown.

## Ask mode

`jonggrang up --ask` starts agents that ask you before they act, instead of
in full automation: Claude Code in its `default` permission mode asks before
every Bash command (its own read-only ones such as `ls` excepted), edits
outside the project and other MCP servers' tools; edits inside the project
run without a prompt. What each harness asks:
[Security: `--ask` mode](security.md#--ask-mode). The `ask:` block says what
they still ask about:

```yaml
ask:
  allow_jonggrang_tools: true   # default; false: ask for jonggrang's own tools too
```

| Key | Values | What it does |
|---|---|---|
| `ask.allow_jonggrang_tools` | `true` (default), `false` | With `up --ask`, agents run jonggrang's own MCP tools (`task_next`, `task_done`, `link_send`, `mem_search` …) without a permission prompt. Everything else still asks. `false` brings back one prompt per jonggrang tool per agent |

How each harness gets it, for that run only (nothing goes into your own
harness settings):

| Harness | How |
|---|---|
| Claude Code | `--allowedTools mcp__jonggrang` on the launch command line: every tool of the `jonggrang` MCP server, nothing else (the same flag always carries `Edit(/<project root>/**)`, with or without this key) |
| Pi, opencode | Nothing needed: they do not ask before MCP or extension tools |
| Codex and the others | Nothing yet: they still ask for jonggrang's tools in `--ask` mode |

Without `--ask` (the default) agents ask for nothing, so the key changes
nothing there. `agent add`, `agent restart` and autoscale follow the team:
under `up --ask` they start agents that ask too
([`--ask` is kept across restarts](security.md#--ask-is-kept-across-restarts)). Why this is safe:
[Security: `--ask` mode](security.md#--ask-mode).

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
