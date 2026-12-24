# jonggrang

Many coding agents, one checkout. Jonggrang is a multi-agent orchestrator: a
task board, file leases, a link bus and guardrail hooks, all in **one binary**.
The terminal workspace (candi, a rebranded fork of herdr) is built in. Agents
run natively in panes of that workspace. There are **no worktrees** and no
per-agent branches: everyone edits the same tree, and hooks keep them apart.

Four agent harnesses are wired up: Claude Code, Pi, Codex and opencode.
Claude Code and Pi are used daily. The Codex and opencode adapters were built
from those tools' documentation and tested against recorded payloads. They have
**not yet been run against the real `codex` and `opencode` CLIs**, so expect
rough edges there (see [Harnesses](#harnesses)).

Deeper design: [ARCHITECTURE.md](ARCHITECTURE.md). Milestones: [ROADMAP.md](ROADMAP.md).
Source: [github.com/porcupine-md/jonggrang](https://github.com/porcupine-md/jonggrang).

## Install

Linux and macOS (x86_64 and arm64), no sudo:

```bash
curl -fsSL https://raw.githubusercontent.com/porcupine-md/jonggrang/main/install.sh | sh
```

The installer downloads the release binary for your platform from
[GitHub releases](https://github.com/porcupine-md/jonggrang/releases), checks it
against the release's `SHA256SUMS` (it refuses to install on a mismatch) and
puts it in `~/.local/bin/jonggrang`. There is no separate candi install.

```bash
# pin a version
curl -fsSL https://raw.githubusercontent.com/porcupine-md/jonggrang/main/install.sh | JONGGRANG_VERSION=v0.30.0 sh
# install somewhere else
curl -fsSL https://raw.githubusercontent.com/porcupine-md/jonggrang/main/install.sh | JONGGRANG_INSTALL_DIR=~/bin sh
```

Put the install directory on `PATH` (the installer tells you if it is not) so
agent hooks can call `jonggrang`. Windows is not supported yet. Upgrade later
with `jonggrang update`.

From source (needs Rust `cargo`), in a checkout:

```bash
scripts/install.sh                  # builds --release, installs ~/.local/bin/jonggrang
PREFIX=/usr/local scripts/install.sh
```

`PREFIX` defaults to `~/.local`; the script copies the binary into
`$PREFIX/bin` atomically.

To actually run a team you also need the CLI of each harness you use on
`PATH` (`claude`, `pi`, `codex`, `opencode`). Check with `jonggrang --version`
(prints `jonggrang X (candi Y)`) and `jonggrang doctor` (candi socket, agent
CLIs, hooks, database, gitignore, and for the security lane git, node and the
security-audit skill).

Every command takes `--root DIR` (else `$JG_ROOT`, else the nearest ancestor
with `.jonggrang/`, else the git toplevel) and most take `--json`.

## Coming from the JavaScript/npm version (≤0.20)

From 0.30.0 jonggrang is one Rust binary (`jonggrang`) with the terminal
workspace built in. The JavaScript/npm line (up to 0.20.2, also shipped as a
Docker image) is no longer developed. To move over,
uninstall the global npm package (`npm uninstall -g <package>`) so the old `jonggrang`
is not found first on `PATH`, then install the new binary as shown in
[Install](#install). Run `jonggrang init` in each project to set up the new
`.jonggrang/` state and hooks.

## Five-minute tour

From a git checkout:

```bash
cd your-project
jonggrang init                  # .jonggrang/ (git-ignored) and the team file
jonggrang doctor
```

`up` (and `task add` / `task import`) runs `init` on a fresh project by
itself. State lives in `.jonggrang/state.db` (git-ignored). Project memory
under `.jonggrang/memory/` is the exception: it is committed with the code.

Agents get jonggrang's hooks and tools when they launch: `up`, `agent add`
and `agent restart` pass each harness its config with launch flags or env
(see [Harnesses](#harnesses)). Files that only embed the jonggrang binary
path (hook settings, the Pi extension, the opencode plugin) live in
jonggrang's config dir, `$XDG_CONFIG_HOME/jonggrang/harness/<harness>/`
(default `~/.config/jonggrang/…`), one copy per binary shared by every
project and rewritten (atomically) only when it changes. Anything
project-specific goes under `.jonggrang/launch/<harness>/`. Nothing is
written into the project tree or into a harness's own home config
(`~/.claude`, `~/.codex`, …), and `init` writes no harness files.

So a harness you start by hand in the project, outside jonggrang (a bare
`pi` or `claude`), does not load jonggrang's hooks or tools: that is
intended. Run agents through `up` / `agent add`.

Older versions of `init` wrote project files (`.claude/settings.json` hooks,
`.mcp.json`, `.pi/extensions/jonggrang.ts`, `.codex/`, `.opencode/`). `init`
and `up` now remove them, printing each path: whole files only when they
carry jonggrang's header, and from shared files only jonggrang's entries
(the file is deleted when nothing else is left). Until then they win over
the launch config, so hooks never run twice. `jonggrang doctor` shows where
each harness's integration lives.

### Add work

One task:

```bash
jonggrang task add \
  --title "Todo store" \
  --goal "Store class in todo/store.py plus tests" \
  --paths "todo/**,tests/test_store.py" \
  --accept "python3 -m unittest tests.test_store -v"
```

Or a plan (validated as a whole, added in one transaction):

```bash
jonggrang task import examples/todo-demo/plan.yaml
jonggrang task list
jonggrang task get t1
```

A plan is YAML with a `tasks:` list. Each task needs an id (`t1`, or any
`^[A-Za-z0-9][A-Za-z0-9_.-]*$`), and may set `title`, `goal`, `paths` (lease
globs, root-relative, no `..`), `deps`, `agent` (`claude` or `pi`), `role`
(`lead`, `worker` or `reviewer`), `accept` (the gate), `reviews` (review
lanes, see Review lanes), `graph` and `preview`.
Unknown fields are errors. Ids already on the board are skipped. See
`examples/todo-demo/plan.yaml`.

The same flags exist on `task add`: `--title` (required), `--goal`, `--paths`
(comma-separated), `--deps`, `--agent`, `--role`, `--accept`, `--id`.

A task is ready when it is queued and every dependency is done. `task list
--status queued` filters the board. Statuses: `queued`, `claimed`, `running`,
`waiting`, `approval` (gate passed, awaiting a reviewer), `review` (gate
failed), `blocked`, `done`, `cancelled` (dropped by the lead with `task cancel
tN --reason "…"`; its queued dependents become blocked).

### Start the team

```bash
jonggrang up
# another terminal:
jonggrang attach
```

`up` starts a candi session (`--session`, else `$CANDI_SESSION`, else one per
project named after its directory, with a short hash suffix when another
project already owns that name) if none is listening, then opens the tabs and agents of the
team file (see [Teams](#teams)). With no team file the lead (claude) starts
alone with `jonggrang board` beside it, plus `files` and `git` tabs; the lead
plans, then adds workers sized to the work. `--lead SPEC|none` and
`--workers SPEC,SPEC,…` (worker-1, worker-2, …) replace the file's agents;
a SPEC is `KIND[:MODEL][@EFFORT]`, e.g. `--lead claude:opus@max --workers
pi:openai/gpt-5.5@high,codex`.
`--no-kickoff` does not send the opening prompts. `--no-files` skips the files
tab. `--ask` leaves Claude permission prompts on; the default is full
automation, with jonggrang's hooks still the guardrail. `up --dry-run` prints
the team it would start.

`attach` joins the session `up` recorded for this project (or `--session`).
`attach --remote <ssh-target>` joins a team on another machine (see
[Remote teams](#remote-teams-ssh)).

### Branches: a second team on its own branch

```bash
jonggrang branch                       # generated branch name, e.g. brisk-otter
jonggrang branch feat/login-page       # branch feat/login-page, folder feat-login-page
jonggrang branch list                  # slug, branch, path, workspace (open?)
jonggrang branch close feat/login-page # or by slug: branch close feat-login-page
```

`branch [name]` takes a git branch name as you would write it, usually
`<type>/<feature>` (`feat/login-page`, `fix/x`, `login`), and uses it
verbatim: no prefix, no rewriting. It must pass `git check-ref-format
--branch` and must not be checked out in another worktree (the parent's or
another branch team's); otherwise nothing is made. `branch` fetches, then adds a git
worktree beside the repository on that branch: an existing local branch is
checked out, one that exists only on origin is checked out tracking it, and a
new one starts from the latest main branch (origin's default branch after the
fetch; without a remote, local `main` or `master`).

Only the derived names use the branch's slug (`/` becomes `-`, lowercase,
only `a-z`, `0-9` and `-` kept: `feat/login-page` → `feat-login-page`; a
taken slug gets `-2`, `-3`, …): the folder
`<repo-parent>/<repo>.clones/<slug>` and the workspace (space) label `<slug>`.
Each branch worktree is recorded (branch, slug, path, workspace) in
`.git/jonggrang-clones.json` of the parent repository; a worktree directly in
`<repo>.clones/`, or an older one on a `clone/<name>` branch, is recognised
too. (`clone` is the old name of the command and still works: `jonggrang
clone …` runs `jonggrang branch …`; the folder keeps its `.clones` name.)

The branch worktree is a separate
project: a fresh `.jonggrang/` ledger (the committed memory comes with the
checkout). Its team is a new workspace (space) `<slug>` in the session
you are in, so it shows up in the sidebar beside the parent's team at once,
also under `attach --remote`: `$CANDI_SESSION` from a pane, else the parent
project's running session, else the parent's default session. No new session
is made; `--session <name>` puts it in another one. The worktree's
`.jonggrang/runtime.json` records that session and workspace, and `up` inside
it reuses the workspace while it is open. Its team starts with `up`,
so `branch` takes `up`'s flags (`--lead`, `--workers`, `--config`, `--ask`,
`--dry-run`, …). From the terminal, `branch` prints the workspace and leaves
the focus alone; "New branch…" in the candi space menu asks for a branch name
(e.g. `feat/login`), runs the same command on the server and switches to the
new workspace. `--no-team` only creates the worktree.

`branch close [branch-or-slug]` (no name: the branch worktree you are in) asks whether
to push the branch (`git push -u origin <branch>`, the real branch name). If
not, it warns that the worktree folder will be deleted, lists uncommitted
changes, and asks you to confirm. It then closes its workspace (the
team's panes go with it; no other workspace is touched), removes the
worktree and its record. The branch always stays in the repository. Without
a terminal, pass `--push`, or `--no-push --yes`.

Each agent is told its role and the work loop: claim a task, edit only leased
paths, run the gate, finish. You can watch without the TUI:

```bash
jonggrang watch          # board + reclaim + nudges + message delivery; exits when all done
jonggrang status         # one snapshot; --watch redraws every second
jonggrang events -f      # NDJSON log; --since N skips older events
```

`watch` and `board` share an orchestrator round (default every 2 seconds,
`--interval`). Dead panes and agents silent for 10 minutes have their
claimed work put back on the queue. A waiting agent is never reclaimed for
silence. Idle workers are nudged toward a ready task; idle reviewers are
prompted toward tasks awaiting approval; with an `autoscale:` block the
round also adds and stops workers (see [Teams](#teams)).

### Keybindings

**Terminal (candi).** Press the prefix `ctrl+b`, then the key. `ctrl+b ?`
lists every key; rebind them under `[keys]` in the candi config.

| Key | Action |
|---|---|
| `a` | show the board: focus it, or split one off the focused pane |
| `m` (also `shift+F10` / Menu, no prefix) | pane menu: everything right-click offers, from the keyboard |
| `i` | hide the focused agent pane (it keeps running; `agent hide`) |
| `I` | pick a hidden agent to show again (`agent show`) |
| `B` | next blocked agent |
| `v` / `-` | split right / down |
| `x` / `z` | close / zoom the pane |
| `h` `j` `k` `l` | focus a pane (`H` `J` `K` `L` swap) |
| `c` / `n` / `p` / `1`…`9` | new / next / previous / numbered tab |
| `w` / `g` | workspaces / find an agent, pane or workspace |
| `S` (`shift+s`) | Sessions…: list sessions with status; jump / stop / remove ([details](candi/docs/next/sessions.md)) |
| `r` / `[` | resize mode / copy mode |
| `P` | rename the pane |
| `b` | toggle the sidebar |
| `q` | detach (the team keeps running) |

The pane menu (right-click or `ctrl+b m`) has the jonggrang items inside a
project: Show board, Rename agent…, Stop agent, Hide agent pane, Hidden
agents ▸, Add worker (claude / pi). Right-clicking an agent in the sidebar's
agent list opens that agent's pane menu, so you can reach these items without
finding the pane first.

- **Hidden agents ▸** lists every parked agent of the project, on any pane
  (the board's too). Picking one brings it back to its home tab and re-applies
  that tab's layout. If the home tab is gone, it is recreated, or the agent
  lands in the agents tab. `ctrl+b I` and `jonggrang agent show` do the same.
- **Move to tab ▸** moves the pane, board or agent, into another tab of its
  workspace (never the `hidden` parking tab), or into a **New tab**, and
  focuses it there.
- **Send right-clicks to pane** hands right-clicks on that pane to the program
  running in it: a TUI with its own mouse menu gets the click, and candi's
  menu no longer opens there. It only applies while that program has turned
  on mouse reporting. The item then reads **Use Candi right-click menu**. To
  switch back, open the menu from the keyboard (`ctrl+b m` or `shift+F10`)
  and pick it. To pass right-clicks through only while holding a modifier,
  set `right_click_passthrough_modifier` (e.g. `"alt"`) in the candi config
  instead.

**Board.** `jonggrang board` stays open after everything is done (a "all
done" banner). `?` opens help.

| Key | Action |
|---|---|
| `j` / `k` | select a task (`g` / `G` first / last) |
| Enter | jump to that worker's pane |
| `d` | diff of the selected task (`jonggrang diff t1`) |
| `f` | open the task's file in the viewer |
| `D` | uncommitted changes |
| `r` | retry a review or blocked task (`task retry`) |
| `b` | block the task and tell its worker |
| `l` | link messages |
| `m` | project memory (Enter shows a node) |
| `[` / `]` | select an agent (▸) |
| `a` | add an agent: role, harness, name, tab (`agent add --save`) |
| `x` | stop the selected agent, after a confirm (`agent stop`) |
| `n` | rename the selected agent (`agent rename --save`) |
| `y` | cycle the selected agent's tab layout (`layout --save`) |
| `h` | hide or show the selected agent's pane (`agent hide` / `agent show`) |
| `o` | agent menu for the selected agent |
| `?` | help |
| `q` | quit |

`f` and `D` only work inside the candi session; the board will not take over
its own terminal.

### Teams

`jonggrang.yaml` (written by `init`, committed) says what `up` starts:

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
    kind: files        # agents (default) | board | files | git
  - name: git
    kind: git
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
autoscale:             # optional: let the board size the team (off by default)
  enabled: true
  min_workers: 1       # never stop below this many workers
  harnesses: [claude, deep] # harnesses or profiles; added workers take these in turn, balanced
  idle_secs: 300       # an idle worker is stopped after this long without work
```

One tab holds the board in total: either `board: right|bottom` on one agents
tab, or exactly one `kind: board` tab (the board TUI full-size, nothing else),
never both. With a board tab, new agents (`agent add`, `--workers`,
autoscale) go to the first agents tab. `jonggrang setup` offers the board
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
the main tab, workers by number, reviewers, files, git, `hidden` last; a new
agent's tab is put in its place. Hiding an agent parks its pane in `hidden`
(its own tab closes) and showing it reopens the tab; stopping it closes its
tab. After changing `placement:`, `jonggrang layout apply` moves the running
agents (`team set` and candi Settings → Team do it themselves). Compact mode
with `placement: tab` only collapses the sidebar.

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

Change a running team:

```bash
jonggrang agent add --harness pi --save   # next free worker-N, in the board's agents tab (else the first)
jonggrang agent add --harness pi --model openai/gpt-5.5 --effort high
jonggrang agent add --profile deep        # harness/model/effort from profiles: (flags override)
jonggrang agent add --role reviewer --name checker --tab review
jonggrang agent add --role reviewer --focus security   # reviews the security lane (see review:)
jonggrang agent stop worker-2             # closes its pane; its task goes back to the queue
jonggrang agent restart worker-2          # a gone agent: same id, name, harness, tab; keeps its task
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
jonggrang compact on                      # small screen: hide workers/reviewers, board to its own tab (placement pane/role)
jonggrang compact off                     # ... undo exactly that (`compact status [--json]` shows it)
```

`agent add` (and the lead's `agent_add`, the board's `a` and autoscale)
first reuses a gone agent of the same role, and of the same harness (and
model, effort and profile) when one is given, that holds no task. It picks the lowest-numbered one and restarts it
like `agent restart`: same id, name and tab. The team hears
`worker-3 rejoined …`. Pass `--fresh` to always add a new agent, or set
`reuse_gone: false` at the top of `jonggrang.yaml` to turn reuse off. A
`--name` of a gone agent restarts that agent.

**After a reinstall.** Upgrading jonggrang (or a session upgrade, which
keeps the panes) leaves each agent's `jonggrang mcp` running the old binary,
and that agent's `task_done` is refused. The board notices. It stops and
restarts every idle worker and reviewer still on the old binary (same id,
name, harness, model and tab; a hidden one stays hidden), once per upgrade,
and tells the lead `worker-2 restarted on the new binary`. A busy agent is
restarted once its task is out of its hands (done, approval or review). The
lead is never restarted: it gets one message saying how to reconnect its own
server (`/mcp` in Claude Code). Set `auto_restart_stale: false` in
`jonggrang.yaml` to restart by hand instead (`agent stop` + `agent restart`).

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

`agent add` stops at `max_agents` (`--force` overrides). `agent stop` refuses
the lead without `--force`. `--save` writes the change to the team file `up`
used. The lead does the same with its `agent_add`, `agent_stop`,
`agent_restart`, `agent_forget`, `agent_hide`, `agent_show` and `agent_rename`
tools (refused for other roles; the lead cannot pass `--force`, so
`max_agents` is its hard cap). Every change is broadcast to all agents (a
message to `*`), e.g. `worker-3 joined as worker (pi)`, `worker-2 left; its
task t4 is back in the queue`, `worker-1 is now alice (id a2); messages to the
old name still arrive`.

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

#### Autoscale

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

#### Automations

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

#### Harnesses

Each agent's `harness` picks the coding agent CLI that runs in its pane. Every
harness is one module in `crates/jg-hook/src/harness/` (a registry): how its
hook payloads become jonggrang's universal input, how decisions are rendered
back, how its hooks and tools are handed over at launch, how old project
files are migrated, and its launch flags. Adding a harness does not touch the CLI, the MCP schema
or the hook dispatcher.

Shared launch files live in `~/.config/jonggrang/harness/<harness>/<bin-hash>/`
(`$XDG_CONFIG_HOME`); nothing is written into the project. Model and effort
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
| `antigravity` | Hooks/MCP only from `~/.gemini/config/` or `.agents/`; plugins only via `agy plugin install` |
| `grok` | For the TUI only `GROK_HOME` (a full home swap); `--plugin-dir` is for `grok agent stdio` |
| `letta` | Hooks deprecated for mods, which load from `~/.letta/mods/` only (per the docs) |

`jonggrang harness list [--json]` shows every harness: whether jonggrang
supports it, whether its CLI is on PATH (and where), its `--version`, and
where its integration lives (launch flags or launch env).

Each harness lists how its config can be handed over, in order of
preference: launch flags, then an env variable pointing at an extra config,
then project files (a last resort for a harness that takes neither; none of
the supported ones needs it). The launch uses the first that works. Project
files left by an older `init` win over all of them until `init`/`up`
removes them.

Codex loads a project's own `.codex/` config only in a
trusted directory, and it would normally ask about that once per directory.
An unattended agent can't answer that question. Agents started by `up`
without `--ask`, by `agent add` or by autoscale therefore get a per-run
override (`-c projects={"<root>"={trust_level="trusted"}}`, for the project
root and its git root). Nothing is written to `~/.codex/config.toml`. With
`up --ask` the override is left out and Codex asks as usual. Codex also runs
with `--dangerously-bypass-hook-trust`, so our hooks need no `/hooks` review.

### Global team config

`jonggrang setup` creates or edits `~/.config/jonggrang/jonggrang.yaml`
(`$XDG_CONFIG_HOME`), the team `up` uses in projects without their own file.
`jonggrang init` runs the same team wizard on the project's `jonggrang.yaml`
(after asking which harnesses to wire, defaulting to the ones on PATH), with
the same flags.

On a terminal the wizard asks: the lead, starter workers (how many; all the
same or each its own), a reviewer (or none), profiles, `max_agents`, team tab
layout, board position, files and git tabs, and `reuse_gone`. Every agent is
a SPEC, `KIND[:MODEL][@EFFORT]`: `claude`, `claude:opus@max`,
`pi:openai/gpt-5.5@high`, `codex@high` (split on the first `:` and the last
`@`). An existing file is loaded and every answer is pre-filled with its
current value (Enter keeps it). Writing edits the file in place: only the
top-level keys whose value changed are rewritten; comments, order and the
keys the wizard does not ask about (`autoscale:`, `automations:`,
`env_passthrough:`) stay as they are. The change is shown as a diff and
confirmed. Comments inside a rewritten key are lost: then the old file is
kept as `jonggrang.yaml.bak`, and the run says so. A new file starts from
the defaults (for `init`, the commented example).

```bash
jonggrang setup                                   # interactive
jonggrang setup --lead claude:opus@max --worker pi:openai/gpt-5.5@high --workers 2 --yes
jonggrang setup --reviewer codex@high --profile deep=pi@high --print   # show, write nothing
jonggrang init --agents claude,codex --lead claude@high --workers 1 --yes
jonggrang team show [--global] [--json]           # the config as the wizard sees it
jonggrang team set [--global] --reviewer none     # the same flags, no questions, writes
```

Flags (all optional; unspecified keys keep the file's values):
`--lead SPEC`, `--worker SPEC` (repeat; replaces the workers),
`--workers N` (with `--worker` the last one is repeated up to N; alone the
workers are cut or the last one repeated), `--reviewer SPEC|none`,
`--profile NAME=SPEC` (repeat; `NAME=none` removes one), `--max-agents N`,
`--layout`, `--board right|bottom|tab`, `--files`/`--no-files`,
`--git`/`--no-git`, `--reuse-gone`/`--no-reuse-gone`, `--yes`, `--print`;
`init` adds `--agents` (harnesses to wire). Without a terminal: `setup`
writes only with `--yes` (else it prints the YAML); `init` and `team set`
write. A bad SPEC is refused naming its flag. The file is validated like
`jonggrang.yaml` and written atomically. `up --lead/--workers` and
`agent add --spec` take the same SPEC form.

### Files and git

```bash
jonggrang files                 # tree + viewer; inside the session, a files tab
jonggrang files src/lib.rs:40   # scroll to a line
jonggrang files --diffs         # uncommitted changes
jonggrang files --here          # this terminal even inside the session
jonggrang git                   # lazygit-style; a git tab in the session
jonggrang git --here
```

The viewer is read-only: tree (`.` shows hidden files), syntax highlighting,
markdown preview (`m` toggles source), search (`/`, `n` / `N`). Header tabs:
`1` Files, `2` Changes, `3` Git. `?` is help, `q` quits.

The git view is the one part that writes: stage files, hunks and lines, commit,
branches, stash, push, pull and fetch. Destructive actions ask first. Agents
do not use this view to commit; `task done` commits their leased paths.

The candi CLI itself is `jonggrang runtime <args>`, for example
`jonggrang runtime session list` or `jonggrang runtime server stop`.

### Remote teams (SSH)

A team can run on another machine (start it there with `jonggrang up`) and
be attached to from here over SSH:

```bash
jonggrang attach --remote me@buildbox                   # session: this project's directory name
jonggrang attach --remote me@buildbox --session my-proj

jonggrang machine add me@buildbox --label buildbox      # save it
jonggrang machine list
jonggrang machine rm <profile-id>                       # also: status, reconnect, rename, enable, disable
```

The remote side runs the same `jonggrang` binary, as `jonggrang runtime …`.
If the remote host has no compatible `jonggrang` on its PATH, `~/.local/bin`
or `~/.cargo/bin`, the first interactive attach offers to copy this binary to
`~/.local/bin/jonggrang`. Nothing is downloaded, and nothing named `candi` or
`herdr` is needed or installed. The remote must be the same OS and CPU
architecture as this machine; otherwise set `CANDI_REMOTE_BINARY` to a
matching `jonggrang` build. SSH uses your own keys, `~/.ssh/config` and
ssh-agent.

## How agents are guarded

Hooks are handed to every agent at launch (or come from `init`'s project
files) and call `jonggrang hook`. They are the real boundary, not the prompt.

**Leases.** Claiming a task leases its `paths`. An edit to a path another task
leases is blocked, and the block names the owner. A path nobody leases is
added to the agent's own lease (auto-extend), so unplanned files are still
tracked. Leases drop on done, review, blocked, retry or cancel. `jonggrang lease list`
shows who holds what. Symlinks are checked both as written and as the real
target. Two tasks may not hold overlapping globs. Overlap is decided segment
by segment, so `tests/codex*.rs` and `tests/policies.rs`, or `assets/codex*`
and `assets/opencode*`, can be leased by different tasks at once.

**Bash.** Edit and Write are checked before they run. So is an edit that
touches several files in one call (Codex `apply_patch`): every file it adds,
updates, deletes or moves is checked first. One file in another task's lease
denies the whole patch and names that file, and no lease is taken for the
others. A shell command is checked after, against `git status`. A write into another task's lease that
the command named is a violation: the agent must undo it by hand. Jonggrang
does not revert it (the holder may have uncommitted work there). Do not
`git checkout`, `git restore` or `git reset` a shared file to "fix" that.

**Gate.** `accept` is a shell command run from the project root when the task
is finished. Pass: the task is done and jonggrang commits **only the paths
that task touched** (plus every other change under its own leases that no
hook recorded: a modified, staged or deleted tracked file, or an untracked
file that is neither ignored nor build output; these are listed in a
`task.commit_extra` event), as `tN: <title>`, with `Jonggrang-Task` and
`Jonggrang-Agent` trailers — or, while the team has a live reviewer, the task
waits in `approval` until a reviewer approves it (see Review). Fail: the task
goes to `review` and its leases are released. Done is also refused while link
messages are unread. Context use is shown on the board but never blocks
anything: each agent's harness compacts on its own. Humans retry with
`jonggrang task retry tN`.

**task_wait.** If a worker needs another task's output first, it waits
(`jonggrang task wait --on tN` and/or `--path P`, plus `--reason`) and stops.
The task stays claimed, keeps its leases, and the board wakes the agent when
the dependency is done or the path is free (or if the dependency is blocked,
in review, or reclaimed). A wait that would cycle is refused.

**Lease requests.** A worker that needs a file another task leases asks the
holder with `lease_request {path, reason}` instead of just waiting: the holder
gets a link message saying how to answer, and the asker is told when the file
is free (meanwhile it keeps working or `task_wait {path}`). The holder gives
the glob up with `lease_release {glob}` (refused, releasing nothing, once its
town task touched a file under it) or replies why not; `lease_requests` lists
the open ones. The lead sees `⇄ lease request #7: …` in its board update and
steps in only if they cannot agree.

**Split and handoff.** A task that turns out too big can be split
(`task_split {keep_paths, parts}`): the task keeps `keep_paths` (every file
it already touched must match) and the parts are queued as new tasks, with
their own paths, gate and deps. One the assignee cannot finish goes back with
`task_handoff {note, to?}`: the next assignee (or `to`) sees the note in
`task_next`. Both are for the task's own assignee; the lead hears about them
(`⑂ t3 split …`, `⇄ t3 handed off …`).

**Review.** With a `reviewer` agent on the team (`role: reviewer` in
`jonggrang.yaml`, or `agent add --role reviewer`), a passed gate makes the
task `approval` instead of `done`: the commit is made, but it is not final.
The board prompts each idle reviewer; `review_next` claims a task and says
how to see the change (`jonggrang diff tN`), then `review_approve {task}`
makes it `done` (dependents may start) or `review_reject {task, reason}`
sends it back to the queue for its previous assignee, who gets the reason as
the task note and a link message. Without a live reviewer a passed gate is
`done` at once. The board shows `◇` for tasks awaiting review and who is
reviewing them.

**Review lanes.** Each reviewer has a `focus` (`code` by default; `focus:
security` in `jonggrang.yaml`, or `agent add --role reviewer --focus
security`; or `e2e`), shown on the board as `reviewer-2 [security]`, and claims only
tasks in its lane. The `review:` block says which lanes a task needs:

```yaml
review:
  required: [code, security]   # default [code]
  lanes:
    security:
      paths: [crates/jg-hook/**, candi/src/server/**]   # applies only to tasks touching these
```

A lane is required only while a live reviewer of that focus exists. The task
is `done` when every lane it needs is approved; a reject in any lane sends it
back to its assignee and clears the other lanes' approvals (the next commit
is a new revision). A task can override the lanes with `reviews: [..]`
(`task add --reviews code,security`; `[]` = no review). The board shows each
lane, e.g. `◇ code ✔ · security …`.

**Security lane.** A reviewer with `focus: security` runs the diff review
of the [security-audit skill](https://github.com/cloudflare/security-audit-skill)
(MIT, by Cloudflare). jonggrang runs the skill's own node scripts (Node.js
18+ and git needed) and does not reimplement them:

```bash
jonggrang security install            # the pinned commit, into ~/.config/jonggrang/skills/security-audit
jonggrang security install --ref <sha> --force   # another reviewed commit
jonggrang doctor                      # checks node, git and the installed copy (content hash)
```

The reviewer is prompted with the steps: `jonggrang security packet tN`
builds the review packet of the task's commits (`build-packet.cjs`, with the
repository's threat model and `.jonggrang/security/baseline.json` when there
is one) into `.jonggrang/reviews/tN/`; the reviewer follows the packet with
read-only tools and writes its JSON reply to `review-output.txt`; `jonggrang
security gate tN` runs `gate.cjs` and approves the lane (exit 0) or rejects
it with the findings (1). A change with nothing to review (packet exit 10) is
approved at once. An incomplete review (2: no or malformed reply; 4: the
packet did not hold the whole diff) is never approved: the lead is told.
Exit 3 asks for the skill's optional second check (one read-only
sub-agent with `review-check.md`, then `gate tN --verdicts …`, or `gate tN
--no-check` when the harness cannot start one). While it holds a security
review the hooks keep the reviewer read-only: no edits but its reply files,
no shell but `jonggrang security packet|gate …`, `jonggrang diff …` and
read-only commands (`cat`, `rg`, `grep`, `ls`, `git show/log/diff`, …). It
cannot reinstall the skill: `install` is refused to it, and `install --from`
is a development option that never takes a path inside the project.

```yaml
review:
  required: [code, security]
  lanes:
    security:
      fail_on: never          # critical | high | medium | low | never (default never; then high)
      min_confidence: medium  # high | medium | low (default medium)
```

Start with `fail_on: never` (the skill's advice): read the comments, write
the `Not wanted` entries of `THREAT-MODEL.md`, then switch to `high`.
`jonggrang security audit [--dry-run]` prints the skill's plan and cost
estimate for a full audit of the repository (`advise.cjs`); the full
multi-agent audit is documented in the skill's `UNIT-REVIEW.md`, not started
by jonggrang.

**E2e lane.** A reviewer with `focus: e2e` (`agent add --role reviewer
--focus e2e`) runs the [end-to-end scenarios](#end-to-end-tests) that cover a
task. The board prompts it with `jonggrang e2e review tN`, which:

1. lists the paths the task's commits touched and picks the scenarios whose
   `covers:` globs match one (`jonggrang e2e review tN --plan` prints them);
2. exports the task's last commit (`git archive`) to
   `target/e2e-lane/src-<reviewer>`, builds it there (`CARGO_TARGET_DIR`
   `target/e2e-lane/target`) and runs `jonggrang e2e run --json <scenarios>`
   with that binary and that commit's `e2e/` (`--here` uses the current
   binary and `./e2e` instead);
3. approves the lane when no scenario FAILed, with a note listing each one
   and its time (`e2e: passed worker-flow (41.2s), branch (9.8s)`), or
   rejects it with the failing scenarios' error and pane tails, sent to the
   task's assignee. Skips, `known_fail` scenarios (XFAIL) and a change no
   scenario covers do not block: the note says so.

The lane applies only to tasks that touch its `paths`; without a `paths`
entry the default is the code the scenarios drive: `candi/src/client/**`,
`candi/src/server/**`, `candi/src/remote/**`, `candi/src/session.rs`,
`crates/jg-cli/src/{agentcmd,relayout,board,team,compact,branch,clone,link,pane}.rs`
and `crates/jg-runtime/**`.

```yaml
review:
  required: [code, e2e]
  lanes:
    e2e:
      paths: [candi/src/**, crates/jg-runtime/**]   # optional: replaces the default
agents:
  - name: reviewer-2
    role: reviewer
    harness: claude
    focus: e2e
```

`--results FILE` decides from a saved `e2e run --json` output instead of
running (for a rerun of the verdict, and in tests).

**Other policies.** Managed agents cannot read `.env` or `.env.*`, including
through inline interpreter code (`python -c`, `node -e`, …) or git content
commands (`git show HEAD:.env`). Environment dumps are blocked for everyone:
`env`, `printenv`, `set`, `export -p`, `declare -x`/`-p`, `compgen -e`,
reads of `/proc/*/environ`, and inline interpreter dumps (`os.environ`,
`process.env`, `%ENV`, `ENV`, awk `ENVIRON`). The check normalises quoting,
paths and wrappers (`sudo`, `env`, `timeout`, `xargs`, …) first. Reading one
variable (`echo $X`, `os.environ["X"]`) is allowed. A script on disk that
prints the environment can't be detected. The lead role may not edit project
files (only `.jonggrang/`). Nobody edits `.jonggrang/memory/` directly.
Stopping is blocked while a claimed or running task is unfinished, or while
messages are unread. A waiting task may stop.

**Secrets in the environment.** Agent panes start without secret-looking
variables (`*TOKEN*`, `*SECRET*`, `*PASSWORD*`, `*CREDENTIAL*`, `*API_KEY*`,
`*_KEY`, `*_PAT`, `*_DSN`, `AWS_*`, `GH_*`, `DATABASE_URL`). candi removes
them when it creates the pane, and again in the pane's shell right before the
agent starts, so values exported by shell rc files are gone too. Each harness
keeps the keys it signs in with (claude: `ANTHROPIC_API_KEY`,
`ANTHROPIC_AUTH_TOKEN`, `CLAUDE_CODE_OAUTH_TOKEN`; codex: `OPENAI_API_KEY`,
`CODEX_API_KEY`; pi and opencode: the provider API keys). List others agents
still need under `env_passthrough:` in `jonggrang.yaml` (names or `*` globs),
for example `env_passthrough: [DATABASE_URL, AWS_*]`. A candi server started
by an older build only blanks them (`VAR=""`) until it restarts.

Agents talk with `jonggrang link send <name> <message>` (or their MCP /
`jg_` tools). `link inbox` reads and acknowledges the next batch. `link list`
shows agents, status and current task. Messages are durable until acked:
delivered to an idle pane, injected on the next tool call if the agent is
busy, or shown if it tries to stop.

## Project memory

Decisions, gotchas, conventions and facts live as one markdown file per node
under `.jonggrang/memory/nodes/`. Nodes are append-only: a change is a new
node that supersedes the old one, so two branches never conflict on memory.
`jonggrang memory doctor` reports forks, dangling links and parse errors.

```bash
jonggrang memory search store --path 'todo/**'
jonggrang memory show <id-prefix>
jonggrang memory list
jonggrang memory add --kind gotcha --title "…" --body "…" --about 'todo/**'
```

Kinds: `fact`, `decision`, `convention`, `gotcha`, `module`, `retracted`.
Agents normally pass learnings when they finish a task (`task done
--learnings JSON` or `@file`, at most five). Those nodes are committed in the
same commit as the code. Claiming a task surfaces the memory that overlaps
its paths.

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

## End-to-end tests

Unit and integration tests use fakes. `jonggrang e2e run` drives the real
thing: the binary under test, a real candi session, real panes, real MCP
servers, real gates and commits.

```bash
cargo build -p jg-cli
./target/debug/jonggrang e2e list                     # the scenarios in e2e/
./target/debug/jonggrang e2e run                      # all of them
./target/debug/jonggrang e2e run worker-flow branch   # by name, file stem or prefix
./target/debug/jonggrang e2e run --keep live-handoff  # keep the sandbox dir to look at
./target/debug/jonggrang e2e run --real claude worker-flow   # the real harness where `real_ok`
./target/debug/jonggrang --json e2e run               # machine-readable report
cargo test -p jg-cli --test e2e_smoke                 # worker-flow, headless, as a cargo test
```

Each scenario prints `PASS`, `FAIL`, `SKIP` (a `requires:` check failed,
with the reason) or `XFAIL` (it failed and is marked `known_fail`: a known
product bug), with its time. A failure also prints the step, the last lines
of every pane and a ledger excerpt (tasks, agents, leases, recent events).
The exit status is 1 when anything FAILs.

**Isolation.** Every scenario gets a fresh sandbox under `/tmp/jg-e2e-<id>`:
a git repository, its own candi session `jg-e2e-<id>` (never one of yours),
`XDG_CONFIG_HOME` and `XDG_STATE_HOME` inside the sandbox (so jonggrang's
and candi's config, sessions and harness launch files stay there; your
`~/.config` is never touched), every inherited `JG_*`, `CANDI_*` and
`HERDR_*` variable removed, and a `bin/` first on `PATH` with the binary
under test (`$JG_E2E_BIN`, else the running binary) and a fake for every
harness. `HOME` is kept, so `--real` harnesses keep their login. Teardown
always runs, also after a failure, a timeout or Ctrl-C: it stops the
session, kills every process that carries the sandbox's `E2E_SANDBOX`
marker and removes the directory (unless `--keep`).

**The fake harness.** `bin/claude`, `bin/pi`, … run `jonggrang e2e
fake-agent`, so `up` and `agent add` start it exactly like the real CLI.
It records its argv and environment in `$E2E_RECORDS/agent-<id>.json`
(`cmdline` is one line, for regex checks), then works through its own
`jonggrang mcp` server like an agent: a worker reads its inbox, claims a
task, appends a line to each plainly named leased file and calls
`task_done` (again, while it is refused for unread messages); a reviewer
approves code reviews and leaves the security lane to the scenario; a lead
idles. Every action is printed to its pane as `e2e-fake: …`.

**Scenario files** (`e2e/*.yaml`):

```yaml
name: worker-flow            # default: the file stem
description: one line
timeout: 180                 # seconds for the whole scenario (default 120)
real_ok: true                # may run with --real claude|pi (timeouts x10)
covers: [crates/jg-core/**]  # source globs it exercises: the e2e review lane runs it for them
known_fail: "why"            # a failure is XFAIL; a pass says to drop the mark
requires:                    # all must exit 0, else SKIP with the reason
  - {run: "command -v script", reason: "needs script(1)"}
env: {NAME: "value with ${E2E_ID}"}   # for every step
files: {src/a.txt: "a\n"}    # committed in the sandbox repo before step 1
steps:
  - run: jonggrang task add --id t1 --title T --paths src/a.txt --accept true
    as: lead                 # JG_AGENT/JG_ROLE of that agent
    exit: 0                  # a code, `any` or `nonzero` (default 0)
    expect: 'regex'          # on stdout+stderr; not_expect: too
    save: VAR                # expect's first group -> ${VAR} and $VAR
    stdin: '...'
    env: {K: v}
    timeout: 30              # seconds (default 30)
  - spawn: jonggrang runtime --session "$E2E_SESSION" server   # background, killed at teardown
  - wait: jonggrang e2e api session.list     # re-run until exit and expect hold
    expect: 'jg-e2e'
  - pane: {agent: worker-1}  # or {tab: team} or {id: w1:p3}; the screen, wrapped lines joined
    expect: 'e2e-fake: claimed t1'
  - task: {id: t1, status: done, assignee: worker-1}
  - agent: {name: worker-1, status: '^(idle|working)$', role: worker, kind: claude}   # present: false
  - lease: {glob: src/a.txt, task: t1}       # or held: false
  - layout:                  # the team workspace in candi
      tabs: [team, worker-1, reviewer]       # exactly, in order
      has_tabs: [team]
      no_tabs: [hidden]
      agents: {worker-1: worker-1}           # agent -> its pane's tab
      panes: {team: 2}                       # tab -> number of panes
teardown:                    # always run after the steps, best effort
  - run: ...
```

Steps run with `sh -c` in the sandbox repository. Checks poll every 100 ms
until they hold or time out: no fixed sleeps. Variables, as `$NAME` in
commands and `${NAME}` anywhere: `E2E_ROOT` (the repository), `E2E_SANDBOX`,
`E2E_RECORDS`, `E2E_SESSION`, `E2E_ID`, `E2E_BIN`, plus saved ones. Two
hidden helpers for scenarios: `jonggrang e2e api METHOD [JSON]` (one raw
call on the session's socket; `session.*` jobs are waited for) and
`jonggrang e2e screen [PANE]`.

**Remote.** `remote-attach` runs against the SSH host `$JG_E2E_REMOTE`
(default `l4`) and is skipped when key auth to it fails. On the host it
uses one private dir, `~/.cache/jg-e2e/<id>/`: the binary under test is
uploaded there (never to `~/.local/bin`), and the sandbox's `ssh` wrapper
puts `$E2E_REMOTE_PREFIX` in front of every remote command, so that dir's
`bin` comes first on `PATH` (attach finds the upload and installs nothing)
and the remote `XDG_CONFIG_HOME`, `XDG_STATE_HOME` and `XDG_RUNTIME_DIR`
(the session, its data, drop uploads) point into it. Teardown stops that
session, kills only processes started from that dir and removes it.

Product bugs a scenario finds are not fixed in the scenario: it is marked
`known_fail` with the reason until the fix lands.

## Useful commands

| Command | What |
|---|---|
| `jonggrang init` | create `.jonggrang/`; create or edit the team file with the team wizard; remove harness files older inits wrote into the project |
| `jonggrang setup` | create or edit the global team config (the same wizard) |
| `jonggrang team …` | `show [--global]`, or change the team config without questions with the wizard's flags |
| `jonggrang task …` | `import`, `add`, `list`, `get`, `next`, `current`, `done`, `block`, `wait`, `retry`, `cancel` |
| `jonggrang lease list` | who holds which glob |
| `jonggrang diff tN` | that task's changes, from its base to the file now |
| `jonggrang up` / `attach` | start the team / join the session (`attach --remote <ssh-target>`: on another machine) |
| `jonggrang branch …` | `[name]`, `list`, `close`: a second team on its own branch worktree (old name: `clone`) |
| `jonggrang machine …` | saved SSH machines: `add`, `list`, `rm`, `status`, … |
| `jonggrang agent …` | `add`, `stop`, `restart`, `forget`, `prune`, `hide`, `show`, `rename`, `list`, `register` |
| `jonggrang layout <tab> [preset]` | show or change a tab's layout |
| `jonggrang compact on\|off\|status` | small-screen mode: hide workers and reviewers, board on its own tab; `off` undoes it |
| `jonggrang board` / `watch` / `status` | orchestrator, interactive or plain |
| `jonggrang files` / `git` | viewer and git UI |
| `jonggrang link …` | `send`, `inbox`, `list` |
| `jonggrang memory …` | `list`, `show`, `search`, `doctor`, `add` |
| `jonggrang events` | event log |
| `jonggrang report` | session report: tasks, times, gate failures, commits (`--json`, `--html FILE`) |
| `jonggrang doctor` | candi, CLIs, hooks (project files or passed at launch), database |
| `jonggrang skill` | the playbook agents read first (`skill --list`) |
| `jonggrang e2e …` | `run [SCENARIO…] [--real claude\|pi] [--keep]`, `list`: end-to-end scenarios in throwaway sandboxes; `review tN [--plan] [--here]`: the e2e review lane |
| `jonggrang runtime …` | the embedded candi CLI |

`jonggrang <command> --help` is the contract. If this file and `--help`
disagree, trust `--help`.

## Contributors

- **[Eka Irawan (Ibnu)](https://github.com/anak10thn)** + **[Ahmad Anshorimuslim Syuhada (Ans)](https://github.com/ans-4175)**

→ [Full credits & backstory](AUTHORS.md)

## License

MIT © Porcupine Team, see [LICENSE](LICENSE). `candi/` is a fork of
[herdr](https://github.com/herdrdev/herdr) and stays under Apache-2.0 (see
`candi/LICENSE` and `candi/NOTICE`). Other vendored code keeps its own license.
