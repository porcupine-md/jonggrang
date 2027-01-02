# Useful commands

## Set up and run a team

| Command | What |
|---|---|
| `jonggrang onboard` | guided setup, re-runnable. Alias `setup`. Checks, harnesses, team, integrations, preferences, then a diff before writing. `--check` only reports the machine. See [Onboarding](onboarding.md) |
| `jonggrang team …` | `show [--global]` prints the team config. `set` changes it with the wizard's flags, no questions. `apply [--dry-run] [--now]` makes the running team match the team file |
| `jonggrang up` | set the project up and start the team. The first run on a terminal opens a wizard: Team, Session, Summary. The team opens as a space in the shared `default` session. `-s/--session NAME` joins that session, or creates it. When the team already runs, `up` attaches. Agents whose panes are gone come back with their own conversation; `--fresh` starts them fresh ([Automatic resume](teams.md#automatic-resume)). Also `--setup`, `--default`, `--no-interactive`, `--no-start`. See [Sessions](sessions.md) |
| `jonggrang attach` | join the team's session. With more than one session on a terminal, a picker comes first. `-s/--session NAME` skips it. `--remote <ssh-target>` joins a team on another machine. `--follow-size` makes this client a second view that never resizes the panes another client is sizing ([A second view](sessions.md#a-second-view-follow-size)) |
| `jonggrang down` | stop this project's team. Its space closes and its agents are marked gone. Other teams' spaces and the `default` session keep running. Asks first when the team is busy. `-y/--yes` skips the question. See [Sessions](sessions.md#stop-one-team-down) |
| `jonggrang branch …` | `[name]` starts a second team on its own branch worktree, from `--base BRANCH` ([base branch](branches.md#the-base-branch)). `list`, `close`. Old name: `clone` |
| `jonggrang machine …` | saved SSH machines: `add`, `list`, `rm`, `status`, `reconnect`, `rename`, `enable`, `disable`; each honours `--json`. `machine install <ssh-target> [--version vX.Y.Z]`: install or update jonggrang on that host as `~/.local/bin/jonggrang`, see [Remote teams](remote.md#installing-jonggrang-on-the-host). `machine mcp …`: MCP servers kept on this machine for your remote teams, see [Local MCP servers](local-mcp.md) |
| `jonggrang tunnel …` | remote access to this host's teams over iroh (QUIC p2p), no sshd: `up [--relay URL]… [--no-relay] [--ssh] [--service]`, `down [--service]`, `status`, `pair [--mode read-only\|control\|full] [--expires 30d] [--session S]`, `join <ticket>`, `machines`, `devices`, `revoke <device>`, `mode <device> <mode>`, `log [-n N]`; each honours `--json`. `status` also shows the number of peers. `attach --remote <machine>` reaches a tunnel machine. See [Tunnel](tunnel.md) |
| `jonggrang peer invite [--mode read-only\|control] [--project P]… [--expires D] [--lite] [--no-qr] [--yes] [--as NAME]` | invite another jonggrang server as a peer: prints a ticket, a one-time code (10 minutes), a `jonggrang://pair?…&peer=1` URI and a QR code, then asks you to approve the request (`--yes`: approve without asking, for scripts). `--mode` and `--project` say what the other server may do here; `--as` is the name you ask to be known by there (default: this server's name). Needs the tunnel daemon (`tunnel up`; `--lite` needs `tunnel up --lite`). See [Peers](peers.md) |
| `jonggrang peer add <ticket\|uri> [--code C] [--name N] [--as NAME] [--grant M] [--project P]…` | pair with the server of a `peer invite` ticket or URI over iroh. Both sides approve: you are asked what the other server may do here (mode and projects); `--grant` and `--project` answer without a prompt (scripts, e2e). `--name` is what you call it here (`name@peer`; default: the name it asks for, made unique); `--as` is the name you ask to be known by there (default: this machine's hostname), which it may override |
| `jonggrang peer add --lite ADDR[:PORT] --host ID [--code C] [--name N] [--as NAME] [--grant M] [--project P]…` | the same over the lite transport to a LAN or VPN address (port 7394 by default); the peer is pinned to lite |
| `jonggrang peer list` | peers: name, id prefix, mode granted (here) and received (there), scope (here, and `/ there:` the projects it gives us; `+agents` where agents are shared), transport, online, queued messages |
| `jonggrang peer rename <peer> <new>` | rename a peer here (`name@peer` changes; the peer is not told); a name another peer has is refused. Not for agents |
| `jonggrang peer remove <peer>` | revoke a peer here and close its links (name, id or id prefix) |
| `jonggrang peer mode <peer> <read-only\|control>` | change what a peer may do here (its live link closes and reconnects); the peer is told at once and its `peer list` shows the mode it received |
| `jonggrang peer scope <peer> [--project P…] [--agents on\|off]` | replace the projects here a peer sees, and/or share our agents there (name, role, status, current task id; off by default); the peer is told, as for `peer mode`. See [Peers: agent sharing](peers.md#agent-sharing) |
| `jonggrang peer log [-n N]` | peer events (pair, connect, messages, refusals, revokes) from the tunnel log |
| `jonggrang peer offers [--all]` | task offers from peers to this project (`task_add {board: "@peer"}` there), with the gate each would run here under `sh -c`; `--all` adds accepted, refused and finished ones. See [Peers: delegation](peers.md#delegation) |
| `jonggrang peer accept <peer/id> [--yes]` | accept a task offer (a bare id when one peer offered it): shows the gate and asks, `--yes` skips that; it becomes a normal local task and its status and result go back to the peer. The user or the lead only |
| `jonggrang peer refuse <peer/id> [--reason T]` | refuse a task offer; the peer's proxy task ends with the reason. The user or the lead only |
| `jonggrang autostart …` | bring running teams back at login/boot: `enable` installs a user service (systemd user unit on Linux, launchd agent on macOS), `disable` removes it, `--project P` on either leaves one project out or takes it back, `status` lists what it would start; each honours `--json`. See [Run on a server: autostart](guide.md#run-on-a-server-autostart) |
| `jonggrang agent …` | `add`, `stop`, `restart`, `forget`, `prune`, `hide`, `show`, `list`, `place`, `rename`, `register`. `restart NAME [--resume] [--force]` or `restart --pane PANE` restarts an agent (also one that quit to a shell, the lead too) or any pane jonggrang started, in place; `restart --idle` or `--all [--include-lead] [--dry-run]` gives agents a fresh context; `add --fresh` reuses the lowest gone worker name ([teams](teams.md)) |
| `jonggrang layout <tab> [preset]` | show or change a tab's layout. `layout apply` moves agents to their placement tabs. `layout reset [--dry-run]` puts the whole workspace back to jonggrang.yaml |
| `jonggrang compact on\|off\|status` | small-screen mode: workers and reviewers hidden, the board on its own tab. `off` undoes it |
| `jonggrang pane …` | candi inside the team's space: `list`, `read`, `wait`, `send`, `keys`. Lead only: `prompt`, `split`, `close`, `move`, `focus`, `run`, `tab-create`, `tab-close`, `tab-rename` |

## Tasks, messages and memory

| Command | What |
|---|---|
| `jonggrang task …` | `import`, `add`, `list`, `get`, `next`, `current`, `done`, `block`, `handoff`, `wait`, `retry`, `cancel`, `revert`. See [Hand a task off](#hand-a-task-off), [Cancel a task](#cancel-a-task) and [Undo a done task](#undo-a-done-task) |
| `jonggrang task get id@peer` | a task delegated to a [peer](peers.md#delegation)'s board (the proxy): its status here and there, the id there, the gate, the result; as MCP `task_get` |
| `jonggrang task import FILE` | add the tasks of a plan YAML file. Ids already on the board are skipped. `--dry-run` lists them |
| `jonggrang task import --github [QUERY]` | add a task for each GitHub issue that matches QUERY (default `is:open label:jonggrang`) and has none yet. `--dry-run`, `--limit N`. See [GitHub issues](github.md) |
| `jonggrang task import --gitlab [QUERY]` / `--issues [QUERY]` | the same for GitLab issues (default `label:jonggrang`), or for the forge detected from the remote. See [Forges](forges.md) |
| `jonggrang lease …` | `list`: who holds which glob. `release`: free stuck leases, lead or human only. See [below](#free-a-stuck-lease) |
| `jonggrang review …` | `list`, `next`, `approve tN [--note]`, `reject tN --reason`: the review flow of tasks awaiting approval, as the `review_*` tools. Reviewers act in their lane; the lead and the human approve or reject the whole task. See [Review from the command line](guards.md#review-from-the-command-line) |
| `jonggrang diff tN` | that task's changes, from its base to the file now. On a terminal it opens the [diff viewer](files-and-git.md#diffs). Piped or with `--json` it prints plain text |
| `jonggrang link …` | `send`, `inbox`, `list`. `quote --pane ID` sends text selected in a pane to the lead with its source. candi's **Send to lead…** runs it |
| `jonggrang link send --root OTHER name MESSAGE` | message an agent of another project on this machine (e.g. its `lead`). See [Messages to another project](#messages-to-another-project) |
| `jonggrang link send name@peer MESSAGE` | message an agent on a [peer](peers.md) server, as `link_send {to: "name@peer"}` does. See [Messages to peers](#messages-to-peers) |
| `jonggrang memory …` | `list`, `show`, `search`, `doctor`, `add`, `drop`. See [Memory](memory.md) |
| `jonggrang security …` | the security review lane: `install`, `packet tN`, `gate`, `audit`. See [Security](security.md) |

### Messages to another project

`jonggrang link send --root /path/to/B lead "…"` stores the message in
project B's inbox. When the caller's own project (`$JG_ROOT`, else the one
found from the cwd) is another jonggrang project, the caller is an outside
party in B:

- The sender is shown there as `name@<own project>`, e.g. `From "lead@alpha":`.
  `name` is the caller's agent (`--agent` / `$JG_AGENT`, an id shown as its
  name in the caller's own project, never looked up in B), or `human`.
  The `@` keeps it apart from B's agent names, so it cannot pose as one of
  B's agents; a sender name that contains `@` is refused.
- So lead → lead works: A's `lead` is not B's `lead`. B replies the same way:
  `jonggrang link send --root /path/to/A lead "…"`.
- Inside one project the self check stays: `cannot send a message to yourself`.
- A shell outside any project keeps its plain name.

### Messages to peers

`link send` and `link_send` take a peer address besides a local name
(details: [Peers](peers.md#messages-across-servers)):

| Address | Goes to |
|---|---|
| `name@peer` | the agent `name` (name or id) on the peer called `peer` in `peer list`, in the one project of its scope |
| `*@peer` | one copy to each agent of the scoped project there |
| `name@peer/project` | the agent in that project, needed when the peer's scope holds more than one |

- The message is queued in this project's ledger first (`peer.queued`) and
  `tunnel up`'s daemon sends it: it reads the queues of the recent
  projects (`jonggrang projects`) that hold a ledger, about once a second,
  and dials the peer. With the daemon down or the peer offline the sender
  sees `queued for <peer> (offline)`; the message waits, survives
  restarts and leaves when both are up. `peer list` shows the queued
  count.
- Once it is in the peer's ledger the peer acks it and a `peer.delivered`
  event is logged here. There it arrives as `From "lead@a":` (sender
  `name@<what that server calls this one>`); a reply to that address comes
  back the same way.
- A refusal (unknown agent, project out of scope, mode, too large,
  rate limited, peer removed) is final: it comes back as a link message
  from `jonggrang` naming the reason, and a `peer.refused` event.
- `link list` (`link_list`) ends with one row per peer: its name, status,
  address (`<agent>@peer`), queued, delivered, refused and expired counts. The peer's agents are listed
  (`<agent>@peer` rows) only when it shares them (`peer scope --agents on` there; not shared by default).
- Bodies pass the secret redactor on both sides and are capped at 64 KiB.

## Watch and inspect

| Command | What |
|---|---|
| `jonggrang board` | the interactive board. It runs the orchestrator loop |
| `jonggrang board hide\|show\|toggle\|status` | take the board pane out of the layout (it keeps running) and put it back. See [Hide the board](teams.md#hide-the-board) |
| `jonggrang watch` | the same loop as plain text. Exits when every task is done |
| `jonggrang status [--watch] [--peers]` | the board once: tasks, agents, leases, recent events. `--watch` redraws every second. `--peers` adds each paired peer's board within the scope it gives us (tasks, approvals; agents only if shared), the proxy tasks delegated to it, and offline peers with when they were last seen and what is queued for them. See [Peers: combined board](peers.md#combined-board) |
| `jonggrang files` | the read-only file viewer. `--diffs` opens on the uncommitted changes, `--changes` on recent task commits, `--issues` on the open issues. See [Files and git](files-and-git.md) |
| `jonggrang git` | the git UI: stage, commit, branches, stash, push and pull |
| `jonggrang tab kinds` | what candi's **New tab** choice offers here: `shell files git board`, plus `changes` / `issues` when the team file has those tabs. `--json` |
| `jonggrang tab new KIND [--workspace WS]` | a new tab in the team's candi space running KIND (`files`, `git`, `board`, `changes`, `issues`) the way `up` starts that pane, its command recorded for **Restart pane**. `board` shows and focuses the running board instead of starting a second one; a new board pane is recorded as the team's board, so the next one reuses it. Lead or human only. See [keybindings](keybindings.md) |
| `jonggrang events` | the event log as NDJSON |
| `jonggrang report` | session report: tasks, times, gate failures, commits, tokens and cost. `--json`, `--html FILE` |
| `jonggrang issues …` | the repository's open issues (gh or glab): `list`, `show N`, `pickup N` (a branch team whose lead plans the issue), `pr N` (push and open the pull request; never merges). See [Issues](issues.md) |
| `jonggrang bot …` | the repository bot on its own forge account: `login` (gh/glab login into the bot's own config dir), `run [--once]` (poll and act), `status`. See [Repository bot](bot.md) |
| `jonggrang ci …` | CI reactions: `status` shows the watched commits, their runs and fix tasks. `watch [--sha SHA]` watches a pushed commit now. See [CI reactions](ci.md) |
| `jonggrang doctor` | versions, candi, agent CLIs, hooks, database, stuck leases, gone agents, disk space. `--report` for a bug report. See [below](#doctor) |
| `jonggrang clean` | free disk: remove stale gate dirs and prune cargo build units no build used for `--older-than` (default `3d`). `--dry-run`, `--force`, `--target-dir DIR`, `--gates-only`. See [below](#clean) |
| `jonggrang notify` | `test`: send a sample notification through every channel. `show`: the settings in effect and the OS channel. See [Notifications](notifications.md) |

## Install, update and internals

| Command | What |
|---|---|
| `jonggrang update` | replace this binary with the latest release. `--check`, `--version vX.Y.Z`, `--channel stable\|beta`, `-y/--yes`. See [Updating](update.md) |
| `jonggrang harness list` | each harness: supported, installed, path, version, integration |
| `jonggrang skill` | the playbook agents read first. `skill --list` lists the topics |
| `jonggrang e2e …` | `run [SCENARIO…] [--real claude\|pi] [--keep]`, `list`: end-to-end scenarios in throwaway sandboxes. `review tN [--plan] [--here]`: the e2e review lane |
| `jonggrang runtime …` | the embedded candi CLI, e.g. `runtime session list` |
| `jonggrang hook` / `mcp` | used by the agents' harnesses, not typed by hand: the hook entry point and the MCP server. `mcp --operator`: the operator server for an outside agent, see [Operator MCP](operator-mcp.md) |

Every command takes `--root DIR`. Without it the project root is `$JG_ROOT`,
else the nearest ancestor with `.jonggrang/`, else the git toplevel, else
the current directory. Every command that prints state takes `--json` for
machine-readable output. With `--json`, an error is one `{"error": "..."}`
line on stdout and a non-zero exit (2 for a usage error). The coverage
matrix is [Agent control](agent-control.md).

`jonggrang <command> --help` is the contract. If this file and `--help`
disagree, trust `--help`.

## Doctor

`jonggrang doctor` checks the machine, the candi session and the project.
Each line has a level. A line that needs action shows the command to type
after `→`.

| Mark | Level | Exit code |
|---|---|---|
| `✔` | ok | 0 |
| `·` | info | 0 |
| `!` | warn | 0 |
| `✗` | fail | 1 |

What it checks:

| Check | Fails or warns when |
|---|---|
| `jonggrang` | never: the version, embedded candi version, OS and binary path |
| `candi server` | the session does not answer (fail), runs a different candi (warn), or no session runs (warn) |
| each harness | a harness the team file starts is not on PATH (fail). Installed ones show their `--version`. Others are listed under `not installed`. |
| `<harness> hooks` | old project files from an earlier `init` are still there (warn) |
| `database` | `.jonggrang/state.db` is missing or does not open (fail) |
| `stuck lease` | a task that is not claimed, running or waiting still holds a lease, or the holder is gone (warn). The fix depends on the task's status, see below. |
| `gone agents` | info only. `jonggrang agent prune` forgets them; the board forgets gone workers with no task after `prune_gone_after` minutes ([teams](teams.md)). |
| `stale agent` | an agent marked working was not seen for 30 minutes (warn) |
| `graphics` | never: the image protocol of the terminal doctor runs in, e.g. `kitty (detected)` or `none (detected; images off)`. JSON and `--report` read only the environment. See [Images in panes](images.md) |
| `.gitignore` | `.jonggrang/` is not ignored (warn) |
| `disk` | less than 1 GB free where `.jonggrang/` lives (warn), less than 100 MB (fail) |
| `target` | the cargo target dir is over 50 GB on a disk over 85% used (warn): run `jonggrang clean`. Shown only when there is a target dir |
| `git`, `node`, `security skill` | missing (warn): only the security review lane needs them |

```bash
jonggrang doctor                     # the checks, with fixes
jonggrang --json doctor              # {ok, checks: [{name, level, detail, fix}]}
jonggrang doctor --report            # plain text to paste into a bug report
jonggrang doctor --remote my-server  # also the jonggrang version on that SSH host
```

What frees a stuck lease:

| Task status | Fix |
|---|---|
| review, blocked | `jonggrang task retry <task>` |
| queued | `jonggrang task retry <task>` (the board also releases them by itself each round) |
| claimed, running, waiting, holder gone | `jonggrang agent restart <holder>`, or cancel the task as above |
| done, approval, cancelled, or the task is gone | `jonggrang lease release --task <task>` |

`--report` prints a fenced plain-text block. It holds no environment values
and no tokens. Your home directory shows as `~`.

### Free a stuck lease

`jonggrang lease release` frees leases that no agent will give up. Only the
lead or a human may run it. MCP `lease_release` only gives up the caller's
own globs.

```bash
jonggrang lease release --task t7             # every lease of task t7
jonggrang lease release 'docs/**'             # every lease glob that docs/** covers
jonggrang lease release 'src/**' --task t7    # only t7's leases under src/**
jonggrang lease release --task t7 --dry-run   # show what would be freed
jonggrang lease release --task t7 --force     # t7 is still running
```

| Rule | What happens |
|---|---|
| The task is done, approval, cancelled, review, blocked, queued, or missing from the ledger | freed |
| The task is claimed, running or waiting | refused. With `--force`: freed, and its agent gets a link message |
| The glob is inside a lease glob, such as `src/a.rs` for `src/**` | refused. The error names the whole glob to give |
| Nothing matches | refused, nothing freed |

Each freed task gets a `lease.freed` event. Open lease requests for the
freed paths are closed.

### Hand a task off

```bash
jonggrang task handoff --note "parser done; emit path left"   # as the agent (JG_AGENT)
jonggrang task handoff --to worker-2                           # reuse the latest task note
```

The CLI twin of MCP `task_handoff`. The agent's current task goes back in
the queue with the note (default: its latest checkpoint note). Every lease
of the task is released at once; the files it touched that are still
uncommitted stay [parked](guards.md#parked-leases) for it. `--to` offers
the task to that agent first (and tells it). The agent may claim nothing
until it is restarted with a fresh session, which the board's watchdog
does ([guards](guards.md#restart-fresh-before-claiming-again)).

`jonggrang task retry <task>` puts a review or blocked task back in the
queue. On a queued task that still holds leases (an older jonggrang kept
them on a handoff), it releases them so the task can be claimed; on a
queued task with none it is refused.

### Cancel a task

```bash
jonggrang task cancel bot-e2e --reason "replaced by bot-e2e-2"
jonggrang task cancel bot-e2e --reason "redo it" --replaced-by bot-e2e-2
```

Lead or human only. Not for done or approval tasks. The task's leases are
released, its agent goes idle and is told, and queued tasks that depend on
it become blocked. Uncommitted edits stay in the checkout.

The task's uncommitted [memory nodes](memory.md#cancelled-tasks) are kept.
The replacement task commits them when it is done. `--replaced-by ID` names
it, and the task need not exist yet. Without the flag, a task id in the
reason names it, if exactly one live task is named. The output says where
the nodes go. `--json` has `replaced_by` and `kept_memory`.

### Undo a done task

`jonggrang task revert <task>` undoes a done task's commits. Only the lead
or a human may run it.

```bash
jonggrang task revert t7 --dry-run   # list the commits and files, change nothing
jonggrang task revert t7             # revert, asks first if later tasks may break
jonggrang task revert t7 --yes       # do not ask
```

What it does:

1. Finds the task's commits by their `Jonggrang-Task: t7` trailer.
2. Refuses when a file those commits touched has uncommitted changes.
3. Lists later done tasks that depend on t7 or touched the same files. It
   asks before going on. `--yes` skips the question. Without a terminal it
   refuses unless you pass `--yes`.
4. Reverts the commits newest first into one commit,
   `revert t7: <title>`. The commit has the trailers `Jonggrang-Reverts: t7`
   and `Co-authored-by`. It has no `Jonggrang-Task` trailer, so `diff t7`
   still shows the task's own work.
5. Marks t7 `cancelled` with the note `reverted`. There is no separate
   reverted status. Queued tasks that depend on t7 become blocked, as with
   `task cancel`.

If the revert conflicts, it is aborted. The files t7 touched go back to
`HEAD` and nothing is committed. Other files in the checkout are not
touched. The event log gets a `task.reverted` event.

On the board, `R` on a done task asks, then reverts it
([Keybindings](keybindings.md)).

## Clean

`jonggrang clean` frees the disk that gates and builds fill:

- **Gate dirs** under `.git/jg-gate/`: copy dirs of older versions
  (`<task>-<pid>-<nanos>`) whose process is gone, and free slots that are
  no longer a worktree. Slots in use and healthy free slots stay: the next
  gate reuses them ([gates](guards.md#isolated-re-run)).
- **Build units** in the cargo target dir (`--target-dir`, else
  `$CARGO_TARGET_DIR`, else `<root>/target`) that no build used for
  `--older-than` (default `3d`; `s`, `m`, `h`, `d`, `w`). A unit is
  `build/<pkg>/<hash>` (cargo's newer layout) or `.fingerprint/<pkg>-<hash>`
  with its `build/` dir and `deps/` files (older layout), plus
  `incremental/<crate>-<hash>`. "Used" is the newest access or change time
  of its fingerprint files, which cargo reads whenever a build checks the
  unit. The target dir is never deleted wholesale.

It refuses to prune the target dir while a `cargo`, `rustc`, `rustdoc` or
clippy process works in the project (its cwd or command line names the
project or the target dir) and exits 1; `--force` prunes anyway. Gate dirs
are still cleaned then. Linux reads `/proc`; macOS and other systems ask
`ps` (and one `lsof` run for the cwds). When the process list cannot be
read at all, `lsof` is missing, or a live build process of your own user
has a cwd that cannot be read, `clean` treats the project as busy (fail
safe), and the board's automatic prune skips the round. A process that
exited between `ps` and `lsof`, or another user's process whose cwd `lsof`
cannot read, does not count. The refusal names each process found and why,
e.g. `cargo 4242 (cwd /src/app)`.

```bash
jonggrang clean --dry-run            # what would go, and how much
jonggrang clean                      # gate dirs + units unused for 3 days
jonggrang clean --older-than 12h     # a stricter cut
jonggrang clean --gates-only         # leave the target dir alone
jonggrang --json clean --dry-run     # {gates, units, unit_bytes, freed_bytes, …}
```

Without `--force` it also stops partway when a build starts while it prunes (it looks again
every 25 units) and exits 1.

A pruned unit that is needed again is simply rebuilt. The board runs the
equivalent of `jonggrang clean --older-than 2h` by itself when the disk is
85% full and no build runs ([guards](guards.md#disk)).

## Session report

`jonggrang report` summarises a session from the event log. Per task it shows
the title, assignees, wall time from claim to done, gate runs and failures
(with the failing check's tail while the task still holds it), waits,
handoffs, review rejections and the commit. Per agent it shows the tasks done
and the busy time (time holding a task, minus waits). Totals cover the whole
window.

```bash
jonggrang report                        # since the last `jonggrang up`
jonggrang report --since 2h             # or an event seq, or an RFC 3339 time
jonggrang report --all                  # the whole event log
jonggrang --json report                 # machine-readable
jonggrang report --html report.html     # also write one self-contained page (light and dark, no scripts)
```

## Session summary

When every task is done, the board writes a short summary. It is the same
moment `all_done` automations fire. `jonggrang watch` writes it too before
it exits. It is written once per drained board.

| Where | What you get |
|---|---|
| `.jonggrang/reports/<time>.md` | the summary file, time in UTC, e.g. `20261225-070000.md` |
| the lead | a board update: one headline line, the file path, tasks still open |
| the board | a green banner with the headline and the path. Press `s` to dismiss it. |
| `jonggrang status` | the same line under the header. `--json` has a `summary` field. |

The summary lists:

- tasks done and cancelled
- tasks done after a failed gate
- commits and wall time since the last `jonggrang up`
- tokens and cost, from [Tokens and cost](#tokens-and-cost)
- open follow-ups: tasks in review or blocked, gotchas added to project memory

Turn it off in `jonggrang.yaml`:

```yaml
session_summary: false
```

## Tokens and cost

`jonggrang report` also shows tokens and cost per agent and per task.
The board shows the same per agent in its `usage` column:
`1.2M $3.10`, or `1.2M` when there is no cost, or `—` when there is no data.

The hook reads each agent's own session file on every tool call. It adds
what is new to the task the agent holds at that moment. Use while holding
no task is listed as `(no task)`.

| Harness | What jonggrang reads |
|---|---|
| Claude Code | tokens from the transcript. A cost only when the transcript has `cost-state` lines, which recent Claude Code versions do not write. |
| Pi | tokens and cost from the session file. The jonggrang Pi extension sends its path. |
| other harnesses | nothing: `—` |

- Tokens are input, output, cache read and cache write, summed.
- Cost is in US dollars, as the harness reports it. jonggrang does not
  price tokens itself.
- Usage covers the whole ledger. `--since` and `--all` do not change it.
- `--json`: a `usage` object with `agents`, `tasks`, `no_task` and `total`.
  `jonggrang --json status` has a `usage` field on each agent.
- A Pi agent started on an older jonggrang runs an extension that does not
  send the session file. It shows `—` until it restarts. Each start writes
  the current extension.
