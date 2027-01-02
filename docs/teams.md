# Teams

`jonggrang.yaml` (written by `up`'s wizard or `up --no-start`, committed)
says what `up` starts:

```yaml
max_agents: 6          # the most agents the team may have, the lead included
placement: tab         # tab (default: a tab per worker/reviewer) | role | pane (see below)
tabs:                  # one per candi tab, in order
  - name: team
    layout: main-top   # rows | columns | grid | main-top | main-left
    board: right       # right | bottom | none; the board goes beside agents here...
  - name: review
    layout: columns
# - name: board
#   kind: board        # ...or in a full-size tab of its own (then no `board:` above)
  - name: files
    kind: files        # agents (default) | board | files | changes | git | issues
  - name: changes
    kind: changes      # recent task commits and the uncommitted diff
  - name: git
    kind: git
  - name: issues
    kind: issues       # the repository's open issues: pickup, pull requests
agents:                # the agents `up` starts, one pane each
  - name: lead
    role: lead         # lead | worker | reviewer; at most one lead
    harness: claude    # claude | pi | codex | opencode
    tab: team
    model: opus        # optional: the harness's model form
    effort: high       # optional: off | minimal | low | medium | high | xhigh | max
  - name: checker
    role: reviewer     # any harness can be lead, worker or reviewer
    profile: deep      # harness, model and effort from `profiles:` (own fields override)
    tab: review
    focus: code        # reviewers: the review lane it works (default code; e.g. security)
    placement: pane    # optional: this agent's own placement (pane: in `tab` above)
profiles:              # optional: named harness + model + effort
  deep: {harness: pi, model: openai/gpt-5.5, effort: high}
env_passthrough: [DATABASE_URL, AWS_*]   # secret-looking env agents may still see (default none)
projects:              # optional, read from the global file: the projects folder,
  dir: ~/workspaces    # where clone and New project put projects (the default; the older
                       # key clone_dir is still read; see sessions.md "Recent projects")
autoscale:             # optional: let the board size the team (off by default)
  enabled: true
  min_workers: 1       # never stop below this many workers
  harnesses: [claude, deep] # harnesses or profiles; added workers take these in turn, balanced
  idle_secs: 300       # an idle worker is stopped after this long without work
watchdog:              # optional: on by default with these values
  enabled: true
  stuck_minutes: 15    # minutes of work with no progress before an agent is stuck
  context_handoff: 90  # context use (percent) at which an agent is stuck
  context_checkpoint: 60 # context use (percent) at which it is asked for a checkpoint note; 0 = off
  disk_prune_percent: 85 # disk use (percent) at which the board prunes the target dir; 0 = off
  disk_prune_older_than: 2h # age of the build units that prune removes
context_budget: 200000 # optional: tokens of prompt that count as 100 % context use (default: each model's window)
```

**Tab kinds.** `kind:` says what a tab shows:

| `kind` | Shows |
|---|---|
| `agents` (default) | agent panes, laid out by `layout:`; one of them may hold the board |
| `board` | the board TUI, full-size |
| `files` | the file viewer at the project root (`jonggrang files`) |
| `changes` | recent task commits and the uncommitted diff (`jonggrang files --changes`) |
| `git` | the git view (`jonggrang git`) |
| `issues` | the repository's open issues, pickup and pull requests (`jonggrang files --issues`, see [Issues](issues.md)) |

The default team has the tabs `team`, `files`, `changes`, `git` and
`issues`, in that order. A project with its own `jonggrang.yaml` keeps its
tabs: add a `changes` or `issues` tab there to get one. `up --no-files`
drops the `files`, `changes` and `issues` tabs (they all run the file
viewer). `--no-files` on `onboard` and `team set` does the same, except that
`--changes` keeps the `changes` tab.

One tab holds the board in total: either `board: right|bottom` on one agents
tab, or exactly one `kind: board` tab (the board TUI full-size, nothing else),
never both. With a board tab, new agents (`agent add`, `--workers`,
autoscale) go to the first agents tab. `jonggrang onboard` offers the board
`right`, `bottom` or `tab`.

**Placement.** Where workers and reviewers go; the lead and the board stay
in the main tab:

| `placement` | Panes |
|---|---|
| `tab` (default) | a tab per agent, named after it |
| `role` | one `workers` and one `reviewers` tab, each laid out with that tab's preset (a tab of that name in the file, else grid) |
| `pane` | agents share the agents tab their entry names (`tab:`), laid out by its preset |

An agent's own `placement:`, `agent add --placement/--tab`, and `jonggrang
agent place` (the lead's `agent_place`) override it. Tabs run in this order:
the main tab, workers by number, reviewers, files, changes, git, `hidden` last; a new
agent's tab is put in its place. Hiding an agent parks its pane in `hidden`
(its own tab closes) and showing it reopens the tab; stopping it closes its
tab. After changing `placement:`, `jonggrang layout apply` moves the running
agents (`team set` and candi Settings → Team do it themselves). Compact mode
with `placement: tab` only collapses the sidebar.

`jonggrang layout reset` puts the whole running workspace back to what
`jonggrang.yaml` and `up` build. It does these steps in order:

- turns compact mode off;
- drops running layout overrides, so each tab gets its preset from the file;
- shows every hidden agent;
- reopens the board and the `files`/`changes`/`git`/`issues` tabs if they were closed;
- moves every agent to the tab its placement gives it;
- lays out and orders the tabs.

It never stops an agent, closes a pane or touches tasks and leases. Your own
shells that sit in a team tab are moved into one tab named `extra`; shells
in tabs of your own stay where they are. A viewer in a tab the file does
not list (a `changes` tab opened later, a `tab new` viewer) is not taken
for your shell. `--dry-run` prints the plan
(`Compact: off`, `Reopen: …`, `Show: …`, `Move: …`, `Layout: …`,
`Gather: …`, `Keep: …`) and changes nothing; with `--json` it is
structured. candi's space menu (right-click a space in the sidebar) has
**Reset layout…**, which shows that plan in a confirmation before it runs.

Errors name the field and its line. Layout presets:

| Preset | Panes |
|---|---|
| `rows` | stacked top to bottom |
| `columns` | side by side |
| `grid` | near-square, `ceil(sqrt(n))` columns |
| `main-top` | the first agent (the lead) wide on top, the rest below: stacked, two per row from three up |
| `main-left` | the first agent tall on the left, the rest stacked on the right |

A personal default can live in `~/.config/jonggrang/jonggrang.yaml`
(`$XDG_CONFIG_HOME`), same format. When both files exist, `up` asks which to
use; without a terminal it takes the project file. `--config
project|global|<path>` picks one without asking. With neither, the lead
starts alone.

With a global file, `up` writes no `jonggrang.yaml` into a new project, also
without a terminal. 0.54.1 and older wrote the example file (lead `claude`),
which then won over the global one. If you see that file in a project and did
not change it, delete it to use your global team.

## Apply an edited team file

![The git tab shows a reviewer entry added to jonggrang.yaml; back on the team tab, a right-click on the space in the sidebar opens the space menu; Apply team config… shows the plan "Add: reviewer (claude:sonnet@low)"; a click on apply opens the reviewer's pane below worker-1 and the board lists it](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/teams/team-apply.gif)

A reviewer added to `jonggrang.yaml` (the git tab shows the diff), then
**Apply team config…** from the space menu. The plan is confirmed and the
reviewer's pane opens.

`jonggrang team apply` makes the running team match its team file (the one
`up` used) after you edit it. It pairs each agent in the file with the
running agent of the same name:

- **Restart**: its harness, model, effort, role or review focus changed. It
  is stopped and started with the new spec. It keeps its id, name, task and
  leases. The new process gets the kickoff and picks its task back up.
- **Later (busy)**: the same change, for an agent that holds a task or is
  working. The board restarts it once it is idle.
- **Add**: in the file but not running (never started, or gone).
- **Stop**: running but no longer in the file. Workers added at runtime
  (autoscale, `agent add`, the lead) stay while the team is within
  `max_agents`. The plan lists them as **Keep**. A busy agent is not
  interrupted. It is listed as `Later (busy): worker-4 → stop`, and the
  board stops it once it is idle.
- **Move**: agents outside their placement's tab are moved, as `layout
  apply` does.

The lead is never restarted, because it may be the one running the
command. A changed lead is listed with "restart it yourself".

| Flag | Does |
|---|---|
| `--dry-run` | prints the plan and changes nothing: `Restart: worker-1 claude → claude:opus@high`, `Add: reviewer (pi)`, `Stop: worker-4`, `Later (busy): worker-2 …` |
| `--json` | the plan as JSON: `lines`, `restart`, `add`, `stop`, `later`, `keep`, `lead`, `moves`, `changes` |
| `--now` | acts on busy agents at once. A restarted one loses its current context but keeps its task and leases. A stopped one's task goes back to the queue. |

candi's space menu has **Apply team config…**. It shows the plan in a
confirmation: Apply, or **apply now** (`--now`) when busy agents would wait
([keybindings](keybindings.md)).

## Change a running team

![A right-click on worker-1's pane opens the pane menu; Add worker (claude) opens worker-2's pane below it, and worker-2 finds no task and goes idle; a right-click on worker-2's pane, Stop agent and confirm close the pane, and the board shows worker-2 gone](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/teams/agent-add-stop.gif)

The pane menu (right-click a pane): **Add worker (claude)** opens
worker-2's pane. **Stop agent** asks to confirm, then closes it. The CLI
does the same with `jonggrang agent add` and `jonggrang agent stop worker-2`.

```bash
jonggrang agent add --harness pi --save   # next free worker-N, in the board's agents tab (else the first)
jonggrang agent add --harness pi --model openai/gpt-5.5 --effort high
jonggrang agent add --profile deep        # harness/model/effort from profiles: (flags override)
jonggrang agent add --role reviewer --name checker --tab review
jonggrang agent add --role reviewer --focus security   # reviews the security lane (see review:)
jonggrang agent stop worker-2             # closes its pane; its task goes back to the queue
jonggrang agent restart worker-2          # a gone agent: same id, name, harness, tab; keeps its task
jonggrang agent restart lead              # its harness quit to a shell: start it again in that pane
jonggrang agent restart lead --resume     # ... with its own last conversation
jonggrang agent restart worker-2 --force  # still running: a fresh context, same pane; keeps its task
jonggrang agent restart --pane w1:p4      # any pane jonggrang started: agent, board or viewer
jonggrang agent restart --idle --dry-run  # who a fresh-context restart of the idle agents would hit
jonggrang agent restart --idle            # ... restart them (live agents only)
jonggrang agent restart --gone            # start every gone agent again
jonggrang agent restart --all             # working ones too: their task and leases stay theirs
jonggrang agent forget worker-2           # drop a gone agent (no task): its name is free again
jonggrang agent prune                     # forget every gone agent not holding a task
jonggrang agent hide worker-2             # park its pane on a `hidden` tab; it keeps running
jonggrang agent show worker-2             # ... and bring it back (`agent show --all`)
jonggrang agent rename worker-1 alice --save
jonggrang agent place worker-1 worker-2 --to pane --tab duo --layout columns   # side by side, now
jonggrang agent place all --to tab --save # a tab each again, and in jonggrang.yaml
jonggrang layout apply                    # after editing `placement:`: move the running agents
jonggrang layout team grid --save         # rearrange a tab without restarting anyone
jonggrang layout team                     # print its preset
jonggrang layout reset --dry-run          # what a reset would change; `layout reset` does it
jonggrang team apply --dry-run            # after editing jonggrang.yaml: what would restart/add/stop
jonggrang team apply                      # ... do it (busy agents when idle; `--now` restarts them now)
jonggrang compact on                      # small screen: hide workers/reviewers, board to its own tab (placement pane/role)
jonggrang compact off                     # ... undo exactly that (`compact status [--json]` shows it)
jonggrang board hide                      # take the board out of the layout; it keeps running
jonggrang board show                      # ... put it back (`board toggle`, `board status [--json]`)
```

**Reuse.** `agent add` first looks for a gone agent that holds no task and
has the same role. When a harness, model, effort or profile is given, those
must match too. It restarts the lowest-numbered match like `agent restart`:
same id, name and tab. The team hears `worker-3 rejoined …`. The lead's
`agent_add`, the board's `a` and autoscale do the same.

- `--fresh` always starts a new session and never restarts a gone agent.
  Without `--name` it takes the lowest free name of a gone agent with that
  role and harness that holds no task and is not in the team file. That
  gone entry is forgotten and the new agent gets a new id. When there is
  no such name, or the next new `worker-N` is lower, it takes `worker-N`.
  So names stay small. A running agent or one holding a task is never
  reused.
- `reuse_gone: false` at the top of `jonggrang.yaml` turns reuse off.
- `--name` of a gone agent restarts that agent.

**Limits.** `agent add` stops at `max_agents`. `--force` overrides it.
`agent stop` refuses the lead without `--force`. `--save` writes the change
to the team file `up` used.

The lead has the same commands as tools: `agent_add`, `agent_stop`,
`agent_restart`, `agent_forget`, `agent_hide`, `agent_show` and
`agent_rename`. Other roles are refused. The lead cannot pass `--force`, so
`max_agents` is its hard cap.

Every change is broadcast to all agents (a message to `*`), for example:

- `worker-3 joined as worker (pi)`
- `worker-2 left; its task t4 is back in the queue`
- `worker-1 is now alice (id a2); messages to the old name still arrive`

### Automatic resume

When `up` starts a team whose agents' panes are gone (the candi server
died, the machine rebooted, the session was stopped, or `jonggrang down`
ran), each agent comes back with **its own last conversation** where its
harness can resume one, instead of a fresh kickoff. Its task and leases
survive either way. A resumed agent gets a short "you were restarted" note.

Every hook call records the harness session the agent runs (per agent, in
the ledger), and jonggrang resumes exactly that one:

| Harness | Recorded from its hooks | Resumed with |
|---|---|---|
| claude | `session_id` (else the transcript name) | `claude --resume <id>` |
| codex | `session_id` | `codex … resume <id>` |
| opencode | `session_id` | `opencode --session <id>` |
| pi | its session file | `pi --session <file>` |
| any other | nothing | always fresh |

An agent starts fresh instead, and `up` prints why (event
`agent.resume_skipped`), when:

- `up --fresh` was given, or `resume_agents: false` is in jonggrang.yaml;
- no session is recorded, or it was recorded for another harness or
  another project root, or a pi session file is gone;
- its last context use was above `restart_fresh_above` (default 70 %): it
  starts fresh with a handoff note and a `▶ resume` prompt for its task
  rather than resume a near-full context;
- jonggrang runs as root;
- the same session already runs (another process has it on its command
  line, or another agent of this start resumes it).

A resume the harness cannot do falls back to a fresh start with the
kickoff, in the same pane (event `agent.resume_failed`, its recorded
session forgotten). `up` notices it when the harness quits saying the
session is gone (claude's `No conversation found with session ID: …`,
codex's `No saved session found …`, opencode's or pi's `session not
found`). `agent restart --resume` does not fall back: it logs
`agent.resume_failed` and tells you to restart without `--resume`. Whenever jonggrang starts an agent fresh (a
fresh `up`, `agent restart` without `--resume`, the fresh-after-task
round), its recorded session is forgotten, so a later restart never brings
back a conversation it had already left. To bring teams back by themselves
after a reboot, see [autostart](guide.md#run-on-a-server-autostart).

### Restart agents with a fresh context

![A right-click on the space in the sidebar opens the space menu; Restart agents… offers Idle agents only (safe), All agents, or Cancel; Idle agents only shows the plan of who restarts; after restart each pane starts a new claude session, which finds no task and goes idle](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/teams/restart-agents.gif)

**Restart agents…** from the space menu, idle agents only.

`jonggrang agent restart --idle` restarts every live idle agent (no task,
not working) with a fresh context. Each keeps its id, name, harness, model,
effort and home tab. A hidden agent is parked again.

### Restart an agent that quit

When an agent's harness exits (often the lead, by accident) its pane stays
open on a plain shell. The board marks the agent `exited`. To bring it back
in that same pane, right-click the pane and pick **Restart pane** (see
[keybindings](keybindings.md)), or type:

```bash
jonggrang agent restart lead
```

Viewer panes (files, git, changes, issues) and the board restart the same
way. A viewer opened by a team started before 0.43.0 has no recorded
command: jonggrang rebuilds it from the pane's name (`files`, `git`,
`changes`, `issues`), as `up` names them, or, when the pane has no such
name, from its tab's name if it is the first pane of that tab (a shell
you split off a viewer is not a viewer). candi's **Restart pane** item
follows the same rule. To open another viewer or board
tab later, use candi's **New tab** choice (see
[keybindings](keybindings.md)) or `jonggrang tab new KIND`.

It starts again with the same id, name, harness, model, role, env and tab,
and gets its kickoff (the lead gets the lead kickoff). The event is
`agent.restarted`. The pane's old exit message does not count against the
new launch.

- `--resume` brings back the agent's own last conversation: the session
  its hooks recorded (claude `--resume <id>`, codex `resume <id>`,
  opencode and pi `--session …`; see [Automatic resume](#automatic-resume)).
  It never uses `--continue`, because the newest conversation of a folder
  shared by several agents may be another agent's. A resumed agent gets a
  short "you were restarted" note instead of its kickoff. With no session
  recorded yet, or on a harness without resume, the command says so and
  exits non-zero.
- An agent whose harness still runs is refused unless you pass `--force`:
  its harness is stopped and started again in the same pane with a fresh
  context. Its task and leases stay its own and it gets a `▶ resume`
  prompt.
- `--pane PANE` restarts whatever jonggrang started in that pane: an agent
  (as above), the board, or a files / git / changes / issues viewer, whose
  recorded command runs again. A viewer that still runs (`--force`) closes
  its pane when it stops, so the new viewer opens beside it first and takes
  its place in the same tab; a viewer whose pane is already gone comes back
  in a new tab of its name. `--dry-run --json` prints the plan with
  `confirm: true` when something still runs there.
- `jonggrang agent list` marks such an agent `exited`; its `--json` rows
  carry `harness_exited`.

Gone agents (stopped, or their pane died) are not started by `--idle` or
`--all`. The plan lists each one under `Keep:` as `gone (--gone)`.

| To start gone agents | Type |
|---|---|
| one of them | `jonggrang agent restart <name>` |
| all of them | `jonggrang agent restart --gone` |
| all of them and the idle ones | `jonggrang agent restart --idle --gone` |

- `--all` also restarts working agents. They lose their current context but
  keep their task and leases. Each gets a `▶ resume` message to call
  `task_current` and carry on.
- `--gone` also starts every gone agent. It works alone or with `--idle` / `--all`.
- `--include-lead` includes the lead, which is left out by default.
- A gone worker whose last known context use was above
  `restart_fresh_above` (default `70`, a percent; `100` = never) restarts
  fresh, whether through `agent restart`, `--gone` or the reuse in
  `agent add`. Its task, if it holds one, stays its own. The task's note
  (what `task_current` shows) says the worker restarted fresh and
  should read the goal and `jonggrang diff` first, followed by any earlier
  note. The lead gets a message saying why (event `agent.restart_fresh`).
- `--dry-run` prints the plan and changes nothing: `Restart: …`,
  `Restart (working, loses its current context; task and leases kept): …`,
  `Keep: …`. With `--json` it is structured: `restart`, `skip`, `working`,
  `lines`, `changes`.

**Pruning.** The board forgets a gone worker that holds no task once it
has not been seen for `prune_gone_after` minutes (default `30`, `0` =
never), so its name is free again. This is quiet: the board log shows
`forgot gone worker-4 …` and no message goes to the agents. `jonggrang agent prune` does
it at once for every gone agent.

```yaml
restart_fresh_above: 70     # a gone worker above this context % restarts fresh
prune_gone_after: 30        # minutes before the board forgets a gone worker; 0 = never
```

candi's space menu has **Restart agents…**: idle only, or all, with the
number of working agents named. Each shows its plan for confirmation
([keybindings](keybindings.md)).

### A fresh session after each task

Workers mostly run out of context when one session takes task after task.
With `fresh_after_task: true` (the default), the board restarts a worker
with a fresh session once its task is accepted (`done`, or waiting in
`approval`) and the worker is idle. This happens before the worker takes
another task. It works like `agent restart --idle`: the worker keeps its id,
name, harness, model, effort and home tab, and a hidden worker is parked
again. The restart is quiet: other agents get no "left" or "is back"
message. The new session gets the normal kickoff. Project memory and the task
notes carry what matters. The board log shows `<name> restarted fresh (tN
accepted)` (event `agent.refreshed`).

The worker kickoff says to end the turn after a `task_done` that passed. The
board then restarts the worker, or nudges it toward the next ready task.

The board never restarts:

- the lead;
- a worker that holds a task (it already took the next one in the same
  session, so it keeps that session);
- a worker whose context is under `fresh_after_task_min` (default `20`, a
  percent), so a tiny task does not pay for a restart. When the harness
  reports no context use, the board restarts it.

A reviewer is restarted only with `fresh_after_reviews: N`, after `N`
reviews (approved or rejected lanes) and once it holds no review claim.
The default `0` turns this off.

```yaml
fresh_after_task: true      # default; false keeps one session per worker
fresh_after_task_min: 20    # percent of context below which the restart is skipped
fresh_after_reviews: 0      # restart a reviewer after N reviews; 0 = off
```

A rejected task goes back to the same agent name, which may now be a fresh
session. So the board messages that agent when a task is rejected. The
message names the task, the reviewer and its note, and the commit to start
from (`jonggrang diff tN`). It also tells the agent to take the task back
with `task_next`.

## Hide the board

`ctrl+b A` (candi action `toggle_board`, rebind it under `[keys]` in
`~/.config/candi/config.toml`), **Hide board** in the pane or space menu, or
`jonggrang board hide` takes the board pane out of the layout. Like `agent
hide`, the pane is parked on the `hidden` tab: the board process keeps
running, so rounds, kickoffs, notifications, auto-restart and lead updates
go on. `ctrl+b A` again, **Show board**, `ctrl+b a` or `jonggrang board show`
puts it back at the same place and size:

- in an agents tab that places the board (`board: right|bottom`), that tab
  runs with `board: none` while it is hidden and gets its layout back;
- anywhere else (a board split off with `ctrl+b a`), it goes back beside the
  pane it sat next to, with the same split direction and ratio; a tab that
  closed meanwhile is reopened.

Where it was is kept in the project's ledger (`board status [--json]`), so a
detach/attach or another client sees the same state.
`layout reset` shows a hidden board first. While it is hidden, the space's
entry in the sidebar gets an extra line with a team summary, e.g. `5/6 done
· 1 running · 1 approval · 1 blocked`. It is the space metadata token
`$jonggrang_team`; if your `[ui.sidebar.spaces] rows` place that token
themselves, it shows there instead.

## After a reinstall

Upgrading jonggrang (or a session upgrade, which
keeps the panes) leaves each agent's `jonggrang mcp` running the old binary,
and that agent's `task_done` is refused. The board notices. It stops and
restarts every idle worker and reviewer still on the old binary (same id,
name, harness, model and tab; a hidden one stays hidden), once per upgrade,
and tells the lead `worker-2 restarted on the new binary`. A busy agent is
restarted once its task is out of its hands (done, approval or review). The
lead is never restarted: it gets one message saying how to reconnect its own
server (`/mcp` in Claude Code). Set `auto_restart_stale: false` in
`jonggrang.yaml` to restart by hand instead (`agent stop` + `agent restart`).

`session_summary: false` stops the summary the board writes when every task
is done. It is on by default. See [Session summary](commands.md#session-summary).

Lead tools that run the CLI (`agent_add`, `agent_stop`, the `pane_*` tools
and others) keep working on an old server. They run the binary now at the
server's path. If nothing is there, they run `jonggrang` from PATH. If
that fails too, the error names both paths and says to restart the MCP
server.

The board (`jonggrang board`) and `jonggrang watch` restart themselves too.
Between two rounds they check whether their own binary was replaced: either
`/proc/self/exe` shows "(deleted)", or the installed file's fingerprint is
not the one seen at startup. If so they re-exec the installed binary with the
same arguments, directory and environment, so the board pane stays where it
is. The board leaves the alternate screen first. The new process logs `board
restarted on the new jonggrang build` and emits a `board.reexec` event. They
try once per new build: if the exec fails they keep running and the header
says `jonggrang was updated — press R to restart the board`. With
`auto_restart_stale: false` they only show that notice. `R` on the board
restarts it at any time. The board runs its rounds (kickoffs, wake-ups,
nudges, reviewer prompts) on their own thread. A pane whose output is not
being read therefore no longer stops orchestration. A failing round or read,
or rounds that stall, is shown in red in the board header.

## Models, profiles and names

**Model and effort.** Every agent can run its own model and thinking effort:
`model:` / `effort:` on the agent in `jonggrang.yaml`, `agent add --model M
--effort E`, the lead's `agent_add {model, effort}`, or a `profile`. The
ledger records them, so `agent restart` keeps them, and `jonggrang status`
and the board show them (`worker-2 pi openai/gpt-5.5@high`). Each harness maps
them to its own flags and refuses levels it cannot express, at load time:

| Harness | Model | Effort | Levels |
|---|---|---|---|
| `claude` | `--model M` | `--effort E` | low … max |
| `pi` | `--model provider/id` | `--thinking E` | all |
| `codex` | `-m M` | `-c model_reasoning_effort="E"` (`off` → `none`) | off … xhigh |
| `opencode` | `--model provider/model` | `reasoningEffort` in a generated config (`OPENCODE_CONFIG`, under `.jonggrang/launch/opencode/models/`) | off … xhigh; needs a model |

**Profiles** name a harness + model + effort. An agent's `profile:` fills
what it leaves out; a task's `profile` (`task add --profile P`, `task_add
{profile}`) is claimed only by agents started with that profile; autoscale's
`harnesses` may list profiles. A profile cannot be named like a harness.

Agents have a stable **id** (`a1`, `a2`, … in the ledger and in `JG_AGENT`)
and an editable, unique **name**. Old names stay as aliases, so any command
or tool takes a name, a former name or an id. Output shows the current name.
`jonggrang link send '*' …` messages everyone.

## Nudges

When a task becomes ready (its deps are done and no other task leases its
paths) and a worker is idle, the board (or `jonggrang watch`) prompts that
worker: `There is a ready task for you: call task_next.` This works the
same whether the team has a lead or not, for example a `lead: none` team,
or a branch team that another project's lead drives with `--root`. The
board running for that project root sends the nudge.

- **One nudge per ready set.** A worker that ignores the nudge is not
  prompted again until the set of tasks it could claim changes: a new task
  becomes ready, a lease is freed, or a task is retried or sent back (it gets
  a new revision).
- **One worker per task.** A nudge holds its task for the nudged worker for
  120 seconds, so a second idle worker is not sent to the same task. The
  hold ends early if that worker stops or claims another task. While held,
  the task's paths count as leased: another worker is not sent to a task
  whose paths overlap it, since the claim would block that one.
- **Same rule as `task_next`.** The board asks the ledger the same question
  `task_next` claims by (`claimable_for` in `jg-core/src/taskpick.rs`), so a
  nudge never points at a task `task_next` then refuses: deps done, no other
  task's lease on its paths, the task's role, `agent` (harness) and `profile`
  match the worker. A task handed off or sent back from review to one agent
  goes only to that agent; if that agent has stopped, any matching worker
  may take it. A worker waiting for a fresh restart is not nudged.
- **Never**: a worker or reviewer that holds a task, one that is still
  starting (the kickoff comes first), a stopped one, or the lead.
- **Autoscale** counts idle workers as supply, so it adds a worker only when
  no idle one can take the ready task. The new worker claims it after its
  kickoff.

## Autoscale

With an `autoscale:` block enabled, every orchestrator round sizes the team:

- **Add**: while ready tasks whose `paths` are disjoint from each other and
  from the leases held outnumber the workers that are idle or still starting,
  one worker is added per round (never past `max_agents`). A task's
  `profile` or `agent` picks what to add; otherwise `harnesses` (harness or
  profile names) are balanced over the live workers (a worker counts for its
  profile, else its harness).
- **Stop**: once no worker task is ready at all, workers idle for `idle_secs`
  are stopped, longest first — never below `min_workers`, never one holding a
  task, never a hidden or still-starting one.
- The lead gets one `[jonggrang] autoscale:` message per change (`added
  worker-2 (pi): 3 ready task(s), 2 can run now, 0 idle`) and one line when
  work waits at `max_agents`. The board log shows the same.

Autoscale adds workers only; add a reviewer yourself.

## Watchdog

Every orchestrator round the board checks each agent that holds a claimed
or running task. The agent is stuck when one of these is true:

| Reason | Shown as |
|---|---|
| Its context is at `context_handoff` % or more. | `context 92%` |
| For `stuck_minutes` it is working and its tokens rise, but it makes no file edit, task call or message. | `no progress for 15m` |
| The same tool call failed 3 times in a row, with no progress between. | `same call failed 3x (Bash: cargo test)` |

What the board does:

1. It sends the agent a message with the reason and what to do.
2. If the agent is still stuck `stuck_minutes / 2` later, or right away when
   its context is at 95% or more:
   - no uncommitted edits in the task's files: the task goes back to the
     queue and the agent restarts with a fresh context.
   - edits: the agent is asked to call `task_handoff` with a note.
3. If it still holds the task `stuck_minutes / 2` after that, the lead gets
   a message with the commands to restart it: `jonggrang agent stop <name>`,
   then `jonggrang agent restart <name>`.

The watchdog never discards edits. The lead is told about every restart.

An agent that holds no task but handed its last one off (`task_handoff`),
or a worker with no task whose context is at `context_handoff` %, is
restarted fresh at once (event `agent.refreshed`; at most once per
`stuck_minutes / 2`), not left as "recovered". Until then its `task_next`
is refused, so it cannot reclaim the task it just gave up (the handoff
released the task's leases already, so any other agent may claim it); see
[Restart fresh before claiming again](guards.md#restart-fresh-before-claiming-again).

The agent's board row shows `stuck: <reason>` until it recovers. The event
log records `agent.stuck` and `agent.recovered` (see `jonggrang events`).
The hook records each failed tool call as a `tool.failed` event.

### How context use is measured

Every context percent (the board's bar, `status --json`'s `context_used`,
`context_checkpoint`, `context_handoff`, `restart_fresh_above`,
`fresh_after_task_min`) is the agent's current prompt size over the
**context budget**:

- The budget is per agent: `JG_CONTEXT_WINDOW` (tokens) or
  `context_budget:` in the team file when set (explicit), else the agent's
  model window: the one the harness reports, else the one its model id tells
  (`…[1m]`: 1,000,000), else 200,000. An inferred budget steps up to the next
  known window (200k → 1M) as soon as a prompt outgrows it, so a 1M agent at
  250k shows 25 %, never 125 %; the percentages of the watchdog and fresh
  restarts then fire at 70 % of 1M, not of 200k. Details:
  [Context budget](config.md#context-budget).
- Claude: the hook reads the session's transcript on each tool call, prompt
  and stop. The prompt size is the last main-thread assistant turn's
  `usage` (input + cache read + cache creation tokens): what that turn sent,
  not a running total. Subagent (sidechain) and synthetic entries are
  skipped. After a compaction (`/compact` or auto) it is the
  compaction's `postTokens` until the next turn, and a new session (a fresh
  restart, `/clear`) starts at 0, so a previous session's value never stays
  on the row.
- Pi reports its own `context_used` (a fraction of its real window).

The board shows a Claude agent's tokens beside the bar (`▰▰▱▱ 21% 42k/200k`,
`▰▱▱▱ 25% 252k/1M`; in the TUI on a pane at least 96 columns wide).
`status --json` and the operator's `team_status` add `context_tokens` and
that agent's `context_budget` to each Claude agent, and `status --json`
adds `context_window` when the model id names it (`…[1m]`: 1,000,000).

**Checkpoint note.** Earlier, when an agent that holds a task reaches
`context_checkpoint` % context (default 60; 0 turns it off), the board asks
it once per task to call `task_note {text}`: what is done, the files
touched, what is left, how to verify. An agent may also call `task_note` at
any time. The latest note is shown as `checkpoint` by `task_next`,
`task_current` and `task_get` to whoever holds the task next, and
`task_handoff` without a `note` reuses it. The event log records
`task.checkpoint_asked` and `task.note`.

Turn it off with `watchdog: {enabled: false}`.

The same block sets the automatic prune of the cargo target dir when the
disk fills (`disk_prune_percent`, `disk_prune_older_than`; it runs even
with `enabled: false`): see [guards](guards.md#disk).

## Automations

An `automations:` list makes the board act on events by itself. Rules run
every orchestrator round (after autoscale):

```yaml
automations:
  - name: fix-failing          # unique
    on: gate_failed            # a task failed its gate...
    count: 2                   # ...for the 2nd time (default 1)
    do: add_task               # queue `<task>-fix`: same paths, role, harness and gate
  - name: tell-lead
    on: task_blocked           # a task was blocked (task_block)
    do: message
    to: lead                   # an agent, a role (lead/worker/reviewer) or *
    text: "{task} is blocked: {note}"
  - name: nightly
    on: every
    interval: 30m              # 45s | 30m | 2h | 1d
    do: run
    command: cargo test        # sh -c from the project root, in the background
  - name: wrap-up
    on: all_done               # every task is done (once per drained board)
    do: message
    to: "*"
    text: "All tasks done."
```

| Trigger | Fires | Extra field |
|---|---|---|
| `gate_failed` | a task's `count`th gate failure | `count` (default 1) |
| `task_blocked` | a task is blocked | |
| `every` | each `interval`, first one interval after the board saw the rule | `interval` |
| `all_done` | every task is done, once per drained board | |

| Action | Does | Fields |
|---|---|---|
| `add_task` | queues a fix task `<task>-fix` with the source task's paths, role, harness and gate (`gate_failed` / `task_blocked` only) | `title`, `goal` (defaults name the failure and the gate output tail) |
| `message` | sends `text` from `jonggrang` | `to`, `text` |
| `run` | runs `command` with `sh -c` from the project root, in the background; it gets `JG_AUTOMATION` and `JG_TASK` | `command` |

`title`, `goal` and `text` are templates: `{rule}`, `{task}`, `{title}`,
`{goal}`, `{note}`, `{output}` (last lines of the task's note, i.e. the gate
output) and `{count}`. A field that does not fit the rule's trigger or action
is an error that names its line. Each firing is an `automation.fired` event
(in `jonggrang events` and the board's RECENT list), and a rule fires at most
once per trigger key, even across board restarts or with several boards. A
`run` adds an `automation.run` event with its exit code and output tail.

## Harnesses

Each agent's `harness` picks the coding agent CLI that runs in its pane. Every
harness is one module in `crates/jg-hook/src/harness/` (a registry): how its
hook payloads become jonggrang's universal input, how decisions are rendered
back, how its hooks and tools are handed over at launch, how old project
files are migrated, and its launch flags. Adding a harness does not touch the CLI, the MCP schema
or the hook dispatcher.

Shared launch files live in `~/.config/jonggrang/harness/<harness>/<bin-hash>/`
(`$XDG_CONFIG_HOME`); nothing is written into the project, except for
antigravity, which loads hooks and MCP only from the project's `.agents/`
([below](#antigravity-cli-agy)). Model and effort
come from `--model` / `--effort` (or the team file); a level a harness cannot
express is refused with the levels it takes. "Docs only" means the adapter
was built from the CLI's docs and source and has not been run against the
real CLI yet.

| Harness | Hooks and tools at launch | Model / effort | Jonggrang tools | Status |
|---|---|---|---|---|
| `claude` | `--settings settings.json --mcp-config mcp.json` | `--model`; `--effort` low..max | MCP `mcp__jonggrang__*` | tested |
| `pi` | `--extension jonggrang.ts` | `--model`; `--thinking` off..max | `jg_*` | tested |
| `codex` | `-c mcp_servers.jonggrang={…} -c hooks={…}` (no files) | `-m`; `-c model_reasoning_effort` (off = none; no max) | MCP `mcp__jonggrang__*` | docs only |
| `opencode` | `OPENCODE_CONFIG_DIR=<shared>` (plugin, `opencode.json`) | `--model provider/model`; effort as the model's `reasoningEffort` in a generated `OPENCODE_CONFIG` (needs provider/model; no max) | MCP `jonggrang_*` | docs only |
| `gemini` | `GEMINI_CLI_SYSTEM_SETTINGS_PATH` (hooks + MCP), `--skip-trust` | `--model`; minimal..high as `thinkingLevel`/`thinkingBudget` in a generated system-defaults file | MCP `mcp_jonggrang_*` | docs only |
| `qwen` | `QWEN_CODE_SYSTEM_SETTINGS_PATH` (hooks), `--mcp-config` | `--model`; `model.reasoningEffort` in a generated system-defaults file | MCP `mcp__jonggrang__*` | docs only |
| `copilot` | `--plugin-dir` (hooks), `--additional-mcp-config @file` | `--model`; `--effort` (off = none) | MCP `jonggrang-*` | docs only |
| `kimi` | `--config-file` (the user's config plus our `[[hooks]]`), `--mcp-config` | `--model`; effort `off` (`--no-thinking`) or `high` (`--thinking`) only | MCP, bare tool names | docs only |
| `omp` | `--extension jonggrang.ts` (the Pi extension) | `--model provider/id`; `--thinking` off..max | `jg_*` | docs only |
| `qodercli` | `--settings settings.json --mcp-config mcp.json` (`qoder` binary) | `--model`; `--reasoning-effort` off, low..max | MCP `mcp__jonggrang__*` | docs only |
| `crush` | `CRUSH_GLOBAL_CONFIG=<shared>`: a `crushrc` that sources the user's own, then adds our hooks and MCP server | refused (the interactive `crush` takes no model flag) | MCP `mcp__jonggrang__*` | docs only |
| `kilo` | `KILO_CONFIG_DIR=<shared>` (plugin), `KILO_CONFIG=kilo.json` (MCP) | `-m provider/model`; effort refused | MCP `jonggrang_*` | docs only |
| `antigravity` | project files written at each launch: entry `jonggrang` in `.agents/hooks.json`, servers `jonggrang` and `local-<name>` in `.agents/mcp_config.json` (see below); `--dangerously-skip-permissions`; trust as a session setting (`--settings '{"trustedWorkspaces":[…]}'`) | `--model`; `--effort` low..max (the model decides which) | MCP server `jonggrang` (`call_mcp_tool`, or `mcp_jonggrang_*` when eager) | docs only |

Not supported (stub slots, `available: false`: `up` and `agent add` refuse
them), each because jonggrang's hooks or tools cannot reach it at launch
without writing into the project or the CLI's home config. Each module's
doc comment in `crates/jg-hook/src/harness/` has the sources.

| Harness | Why not |
|---|---|
| `droid` | MCP servers only from `~/.factory/mcp.json` or `.factory/` (no flag) |
| `cursor` | Hooks are not documented for the CLI (`cursor-agent`); users report them failing open; no launch-time hooks file |
| `amp` | Its pre-tool hook is a plugin, and plugins load only from `.amp/plugins/` or `~/.config/amp/plugins/` |
| `goose` | Hook plugins only in `~/.agents/plugins/` or the project; `GOOSE_PATH_ROOT` moves config, data and sessions together |
| `devin` | Hooks and MCP only from `.devin/` or `~/.config/devin/`; `--config` is undocumented |
| `hermes` | Only `HERMES_HOME`, which replaces the whole home (credentials and sessions too) |
| `mastracode` | No flag or env for extra hooks/MCP; needs a custom `runTui` launcher instead of the binary |
| `grok` | For the TUI only `GROK_HOME` (a full home swap); `--plugin-dir` is for `grok agent stdio` |
| `letta` | Hooks deprecated for mods, which load from `~/.letta/mods/` only (per the docs) |

`jonggrang harness list [--json]` shows every harness: whether jonggrang
supports it, whether its CLI is on PATH (and where), its `--version`, and
where its integration lives (launch flags, launch env, or project files
written at each launch).

Each harness lists how its config can be handed over, in order of
preference: launch flags, then an env variable pointing at an extra config,
then project files (a last resort for a harness that takes neither). The
launch uses the first that works. Project files left by an older jonggrang
win over all of them until `up` removes them.

### Login status

The operator API's `harness_status` (and `host_info.harnesses`) reports
`logged_in` (`true`, `false` or `"unknown"`) for claude, codex, pi and
opencode, with `logged_in_source`: `credential_file`, `env`, `none` or
`unknown`. It is a cheap local guess: no network call, no login attempt.
A credential file is parsed only to see whether an entry is present and
non-empty, and an environment variable only to see whether it is set.
Secret values are never returned, printed or logged. `how` names the file
or the variable, never its value.

| Harness | Logged in when | Env variables checked |
|---|---|---|
| claude | `~/.claude/.credentials.json` exists (or in `$CLAUDE_CONFIG_DIR`), or on macOS the keychain entry `Claude Code-credentials` | `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `CLAUDE_CODE_OAUTH_TOKEN` |
| codex | `~/.codex/auth.json` (or in `$CODEX_HOME`) holds a token or an `OPENAI_API_KEY` | `OPENAI_API_KEY`, `CODEX_API_KEY` |
| pi | `~/.pi/agent/auth.json` (or in `$PI_CODING_AGENT_DIR`) has at least one provider | the provider keys pi reads: `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `OPENROUTER_API_KEY`, `XAI_API_KEY`, `ZAI_API_KEY` … |
| opencode | `~/.local/share/opencode/auth.json` (or under `$XDG_DATA_HOME`) has at least one provider | the provider keys opencode reads: `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `GITHUB_TOKEN` … |

The credential file wins over the environment. Nothing found gives `false`
(`none`). `"unknown"` means jonggrang cannot tell: a codex, pi or opencode
credential file that is not readable JSON, or, with no provider found, a pi
`models.json` or an opencode global config
(`~/.config/opencode/opencode.json[c]`) that may set provider keys inline.
jonggrang does not inspect those files. The environment checked is the one of the
jonggrang process that answers, usually the same shell the agents start
from.

### Antigravity CLI (`agy`)

Antigravity loads hooks and MCP servers only from `~/.gemini/config/` and
from the workspace's `.agents/`; `--settings` holds neither. jonggrang
never touches `~/.gemini`, so every launch of an antigravity agent writes
jonggrang's entries into the project:

- `.agents/hooks.json`: the named entry `jonggrang`, which runs
  `jonggrang hook <event> --agent antigravity` on `SessionStart`,
  `PreToolUse`, `PostToolUse`, `PreInvocation` (before each model call:
  messages from other agents arrive here) and `Stop`.
- `.agents/mcp_config.json`: the server `jonggrang` (`jonggrang mcp`) and
  one `local-<name>` server per forwarded
  [local MCP server](local-mcp.md#which-agents-get-them).

Your own entries in both files stay; ours are rewritten at each launch (a
new binary path, a new set of forwarded servers; stale `local-*` entries
go). `init` writes nothing there and `up` does not migrate the files away.
The files are shared by every antigravity agent of the project: each one's
identity comes from its pane variables (`JG_AGENT`, `JG_ROLE`, `JG_KIND`,
`JG_ROOT`), which the hook and the MCP server inherit from `agy`. A human
running `agy` in the project gets the hooks too (as an unmanaged session) and
the jonggrang tools. Add `.agents/hooks.json` and `.agents/mcp_config.json`
to `.gitignore` unless you commit your own entries there: ours carry this
machine's binary path.

Tool calls: a denied call gets `{"decision":"deny","reason":…}`; context
after a tool is appended to its result (`overwriteResult`); session-start
and inbox context arrive as injected system steps; the stop gate answers
`{"decision":"continue"}` once (`continuationActive` lets the next stop
through). Without `--ask` agents start with `--dangerously-skip-permissions`
and with the project in the session's `trustedWorkspaces`, so the startup
trust prompt does not stop them. The adapter follows the docs
(<https://antigravity.google/docs/hooks?tab=cli>,
<https://antigravity.google/docs/mcp>,
<https://antigravity.google/docs/cli/reference>) and has not been run with
the real CLI yet.

Codex loads a project's own `.codex/` config only in a
trusted directory, and it would normally ask about that once per directory.
An unattended agent can't answer that question. Agents started by `up`
without `--ask`, or by `agent add` or autoscale in such a team, therefore get a per-run
override (`-c projects={"<root>"={trust_level="trusted"}}`, for the project
root and its git root). Nothing is written to `~/.codex/config.toml`. With
`up --ask` (and every restart or `agent add` in that team) the override is left out and Codex asks as usual. Codex also runs
with `--dangerously-bypass-hook-trust`, so our hooks need no `/hooks` review.

Claude Code asks "Trust this folder?" the first time it runs in a folder,
with "No, exit" preselected, and quits when that is the answer. Claude takes
no per-run override, so before it starts a Claude agent in full automation
(`up` without `--ask`, and `agent add`, `agent restart`, autoscale in such a team) jonggrang
pre-trusts the project root, as its real path (symlinks resolved, macOS
`/var` read as `/private/var`), in Claude's own config: it sets
`projects["<root>"].hasTrustDialogAccepted` to `true` in `~/.claude.json`, or
in `$CLAUDE_CONFIG_DIR/.claude.json` when `CLAUDE_CONFIG_DIR` is set. That is
the same entry Claude writes when you choose "Yes, I trust this folder".
The file is changed only when neither the root nor a parent folder is
trusted yet. Only that entry is inserted and every other byte stays as it
was. The write goes to a temp file that is renamed over the original, with
the file's mode kept. A missing or unparsable file is never touched.
`up` also answers the dialog when it still shows: it moves off a preselected
"No, exit" before it presses Enter. If an agent quits at a startup dialog
anyway, `up` starts it once more and says so; if it quits again, `up` tells
you to attach and look at its pane. With `up --ask` jonggrang leaves
`~/.claude.json` alone and the dialog to you.

## Global team config

`jonggrang onboard` (alias `setup`) creates or edits
`~/.config/jonggrang/jonggrang.yaml` (`$XDG_CONFIG_HOME`), the team `up` uses
in projects without their own file. On a terminal it opens the full-screen
onboarding wizard ([Onboarding](onboarding.md)); without one, or with `--yes`,
`--print` or `--json`, the flags below drive it.
The project's own `jonggrang.yaml` comes from `up`: its first-run wizard
(Customize, see [Getting started](guide.md#the-first-run-wizard)) or
`up --setup` edits it on a terminal, and `up --no-start` writes the flags it
is given (`--lead`, `--workers`, `--reviewer`, `--max-agents`, `--placement`,
`--no-files`, `--no-git`).

The questions cover the lead, starter workers (how many; all the same or
each its own), a reviewer (or none), profiles, `max_agents`, team tab
layout, board position, files, changes and git tabs, and `reuse_gone`. Every agent is
a SPEC, `KIND[:MODEL][@EFFORT]`: `claude`, `claude:opus@max`,
`pi:openai/gpt-5.5@high`, `codex@high` (split on the first `:` and the last
`@`). An existing file is loaded and every answer is pre-filled with its
current value (Enter keeps it). Writing edits the file in place: only the
top-level keys whose value changed are rewritten; comments, order and the
keys the wizard does not ask about (`autoscale:`, `automations:`,
`env_passthrough:`) stay as they are. The change is shown as a diff and
confirmed. Comments inside a rewritten key are lost: then the old file is
kept as `jonggrang.yaml.bak`, and the run says so. A new file starts from
the defaults (for a project, the commented example).

```bash
jonggrang onboard                                 # the full-screen wizard (also: setup)
jonggrang onboard --lead claude:opus@max --worker pi:openai/gpt-5.5@high --workers 2 --yes
jonggrang onboard --reviewer codex@high --profile deep=pi@high --print   # show, write nothing
jonggrang up --no-start --agents claude,codex --lead claude@high --workers 1
jonggrang team show [--global] [--json]           # the config as the wizard sees it
jonggrang team set [--global] --reviewer none     # the same flags, no questions, writes
```

Flags (all optional; unspecified keys keep the file's values):
`--lead SPEC`, `--worker SPEC` (repeat; replaces the workers),
`--workers N` (with `--worker` the last one is repeated up to N; alone the
workers are cut or the last one repeated), `--reviewer SPEC|none`,
`--profile NAME=SPEC` (repeat; `NAME=none` removes one), `--max-agents N`,
`--layout`, `--board right|bottom|tab`, `--files`/`--no-files`,
`--changes`/`--no-changes`, `--git`/`--no-git`,
`--reuse-gone`/`--no-reuse-gone`, `--yes`, `--print`;
`up` takes `--agents` (harnesses to wire), `--lead`, `--workers SPECS|N`,
`--reviewer`, `--max-agents`, `--placement`, `--no-files` and `--no-git`
(written to `jonggrang.yaml` with `--no-start`). Without a terminal:
`onboard` writes only with `--yes` (else it prints the YAML); `up
--no-start` and `team set` write. A bad SPEC is refused naming its flag. The file is validated like
`jonggrang.yaml` and written atomically. `up --lead/--workers` and
`agent add --spec` take the same SPEC form.
