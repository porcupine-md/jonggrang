# Getting started

From a git checkout (after `jonggrang onboard` once per machine, see
[Onboarding](onboarding.md)):

```bash
cd your-project
jonggrang up                    # first run: the wizard below, then the team starts
jonggrang up --no-start         # or only set the project up: .jonggrang/, .gitignore
jonggrang doctor                # checks, with the command that fixes each problem
```

`up` sets a fresh project up by itself, and so do `task add` and
`task import`. State lives in `.jonggrang/state.db` (git-ignored). Project memory
under `.jonggrang/memory/` is the exception: it is committed with the code.

Agents get jonggrang's hooks and tools when they launch: `up`, `agent add`
and `agent restart` pass each harness its config with launch flags or env
(see [Harnesses](teams.md#harnesses)). Files that only embed the jonggrang binary
path (hook settings, the Pi extension, the opencode plugin) live in
jonggrang's config dir, `$XDG_CONFIG_HOME/jonggrang/harness/<harness>/`
(default `~/.config/jonggrang/…`), one copy per binary shared by every
project and rewritten (atomically) only when it changes. Anything
project-specific goes under `.jonggrang/launch/<harness>/`. Nothing is
written into the project tree or into a harness's own home config
(`~/.claude`, `~/.codex`, …), and setting a project up writes no harness
files.

So a harness you start by hand in the project, outside jonggrang (a bare
`pi` or `claude`), does not load jonggrang's hooks or tools: that is
intended. Run agents through `up` / `agent add`.

Older versions of jonggrang wrote project files (`.claude/settings.json`
hooks, `.mcp.json`, `.pi/extensions/jonggrang.ts`, `.codex/`, `.opencode/`).
`up` (also with `--no-start`) now removes them, printing each path: whole files only when they
carry jonggrang's header, and from shared files only jonggrang's entries
(the file is deleted when nothing else is left). Until then they win over
the launch config, so hooks never run twice. `jonggrang doctor` shows where
each harness's integration lives.

## Add work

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

`task add` and the MCP `task_add` warn when a task looks too big for one
agent context. The task is still added. The warning names each reason and
suggests splitting the task, or letting its assignee `task_split` it. The
reasons are:

- a lease glob covers a whole crate or package (a folder with a
  `Cargo.toml`, `package.json`, `pyproject.toml` or `go.mod`) or the whole
  project;
- a lease glob matches more than 40 files (counted over git's tracked and
  untracked, not ignored files);
- more than 8 distinct lease globs;
- a goal over 2500 characters that lists 5 or more parts (`- …`, `1. …` or
  inline `(1) … (2) …`). Tasks that lease only docs (`docs/**`, `*.md`) are
  exempt, since a long checklist over a few files is one concern.

`task add` prints the warning on stderr, and `--json` output carries the
reasons in `size_warnings`. `task_add` appends the warning to its reply.

A task is ready when it is queued, every dependency is done, and no other
task holds a lease that overlaps its paths. That is the task `task next`
would hand out. A queued task that waits only on another task's lease shows
`waits lease: <task>` in `task list`, `task get` and the board. Their
`--json` output has `"ready": false` and `"waits_lease": "<task>"`.
`task list --status queued` filters the board. Statuses: `queued`, `claimed`, `running`,
`waiting`, `approval` (gate passed, awaiting a reviewer), `review` (gate
failed), `blocked`, `done`, `cancelled` (dropped by the lead with `task cancel
tN --reason "…"`; its queued dependents become blocked).

### Undo a task

A done task's work is in its commits. To take it back out:

```bash
jonggrang task revert tN --dry-run   # what would be reverted
jonggrang task revert tN             # revert it into one commit
```

The task then shows as cancelled with the note `reverted`. It refuses when
the task's files have uncommitted changes. It warns when later done tasks
build on it. On the board, select the task and press `R`. Details:
[Undo a done task](commands.md#undo-a-done-task).

## Start the team

```bash
jonggrang up
# another terminal:
jonggrang attach
```

Already inside candi? `ctrl+b N` (a new workspace) opens the **Open
project** picker: pick a recent project, browse to a folder or create a new
one, and candi runs `up` for it in the session you are in, showing a
loading screen until the team's space is ready (see [Open a project from
candi](sessions.md#open-a-project-from-candi)).

`up` opens the team as a space in a candi session, and starts that
session's server when none is listening. The session is, in this order:

1. `-s/--session NAME`: joined when it exists (a stopped one is
   started), created when it does not;
2. `$CANDI_SESSION`;
3. the session recorded in `.jonggrang/runtime.json`, while it runs or is
   stopped with its state saved (a project keeps the session it has);
4. on a terminal, your choice: the project has no session yet (or its
   recorded one was deleted), so `up` asks where to run. In a new project
   this is the wizard's Session step. Otherwise it is the
   [Session picker](#the-session-picker);
5. off a terminal, the shared session `default`, where every team is a
   space of its own. With `[session] per_project = true` in candi's
   `config.toml` (see [onboarding](onboarding.md#preferences)) it is the
   per-project session instead.

`up` asks only in case 4. A session that is already known is never asked
about: `up` opens it directly. `--default`, `--no-interactive`,
`--dry-run` and `--no-start` never ask either.

Then `up` opens the tabs and agents of the team file (see [Teams](teams.md)). With no team file the lead (claude) starts
alone with `jonggrang board` beside it, plus `files`, `changes`, `git` and
`issues` tabs.
The lead waits for your goal: type it in the lead's pane. It plans tasks from
that goal, or works from tasks already queued, then adds workers sized to the
work. It never invents work of its own. `--lead SPEC|none` and
`--workers SPEC,SPEC,…` (worker-1, worker-2, …) replace the file's agents;
a SPEC is `KIND[:MODEL][@EFFORT]`, e.g. `--lead claude:opus@max --workers
pi:openai/gpt-5.5@high,codex`.

**`up` never starts a second team.** When this project's team already runs
(the session recorded in `.jonggrang/runtime.json` answers and still has
the team's workspace), `up` starts no agents and shows no wizard. It prints
`team already running in session <name>, attaching` and attaches to that
session with the team workspace focused. When the recorded session exists
but is stopped, `up` starts it. A restarted session brings back its tabs
but not the processes: the agent, board and viewer panes are plain shells.
`up` sees that (every team pane runs only a shell), says `team session
<name> came back without its agents: starting the team again`, closes that
workspace and starts the team, with the same agent names, ids and held
tasks. The same happens when `attach` or `attach --remote` restarted the
session first. A team with any live agent or board is never restarted.
Only when no session for the project exists does `up` start a
team. Without a terminal `up` only says the team is running and points at
`jonggrang attach`. Inside a candi pane it focuses the team workspace.
`--json` reports `"already_running": true`. `--session NAME` naming
another session while the team runs asks on a terminal: attach to the
running team, or start a second team in `NAME`. Off a terminal that is an
error, with a hint to attach or to stop the running session first.

`--no-kickoff` does not send the opening prompts. `--no-files` skips the files,
changes and issues tabs. `--ask` leaves Claude permission prompts on; the default is full
automation, with jonggrang's hooks still the guardrail. `--ask` is kept for every
restart, `agent add` and `up` of that team until `jonggrang down`; `--yolo` drops
it ([Security](security.md#--ask-is-kept-across-restarts)). `up --dry-run` prints
the team it would start.

### The first-run wizard

In a project without its own `jonggrang.yaml`, `up` on a terminal opens a
wizard before it writes or starts anything:

1. **Team**: pick one of these:
   - **Default**: your global team (from `jonggrang onboard`) when you have
     one, else the lead alone. The lead adds workers itself, up to
     `max_agents` 6. No `jonggrang.yaml` is written.
   - **Customize**: set the lead, workers and reviewer as
     `KIND[:MODEL][@EFFORT]`, the review lanes, autoscale and placement.
     These are written to the project's `jonggrang.yaml`. When the agents
     chosen outnumber `max_agents`, it is raised to fit them (at most 10;
     a larger value is kept), and the Summary says so.
   - **Quit**.
2. **Session**: pick where the team runs:
   - **Default session: default**, first and preselected: all teams
     together, one space per project. When it runs, its spaces and teams
     are shown. When it is stopped or missing, it is started or created;
   - **New session**, in a name field pre-filled with the per-project name
     (the directory name, with a short hash when taken);
   - any other existing session, running ones first, shown with their
     spaces, panes and teams. The team opens as a workspace in the session
     you pick. A stopped session is started first.

   `s` skips to the default session. With `[session] per_project = true`
   the New session row is preselected instead, and `s` keeps it. This step
   is hidden when `--session`, `$CANDI_SESSION` or a
   branch sets the session, or when the project already has a session
   (the one in `.jonggrang/runtime.json`, running or stopped with its
   state saved).
3. **Summary**: shows what would be written (`.jonggrang/`, the `.gitignore`
   diff, harness wiring, the `jonggrang.yaml` diff for Customize) and where
   the team starts. Press `w` (or the **Apply + start** button) to write
   and start.

Keys and buttons are the same as in [onboarding](onboarding.md#keys):
- **‹ Back** / **Next ›** buttons under every step (no Back on Team):
  `tab` focuses them, `↵` or a mouse click presses one;
- `↑↓` moves;
- `space`/`↵` chooses (`↵` on a lead, workers or reviewer row opens the
  harness list, as in [onboard](onboarding.md#the-steps); on the worker
  count it edits the number);
- `s` skips a step and keeps what is there;
- `b` goes back;
- `q` quits and writes nothing.

Choosing Default is remembered, so later runs of `up` start straight away.
A project that has a `jonggrang.yaml` starts with no wizard. It may still
get the Session picker.

### The Session picker

When `up` shows no wizard (the project has its own `jonggrang.yaml`, or you
chose Default before), it still asks where to run when the project has no
session yet, or its recorded session was deleted. It shows the wizard's
Session step alone, with the same list: **Default session: default** first
and preselected, then **New session: [name]**, then the other sessions,
running ones first. With `[session] per_project = true` the New session
row is preselected.

- `↵` on a row starts the team in that session. On New session, `↵` opens
  the name field, and `↵` again starts the team there;
- `space` chooses a row without starting;
- **Apply + start** (`tab`, then `↵`) or `w` starts the team in the chosen
  session;
- `q` or `esc` quits. Nothing is written and nothing starts.

The picker does not show when `-s/--session`, `$CANDI_SESSION` (`up` typed
inside a candi pane) or a branch sets the session, with `--default`,
`--no-interactive`, `--dry-run` or `--no-start`, or off a terminal. After
the first start the session is recorded, so later runs of `up` (also after
`jonggrang down`) go to it without asking.

| Flag | What |
|---|---|
| `--setup` | open the wizard even when `jonggrang.yaml` exists, pre-filled from it (edited in place, comments kept) |
| `--default` | no wizard: take the defaults (your global team when you have one, else the lead alone) |
| `--no-interactive` | no screens at all; without a terminal this is automatic, so CI and scripts never block |
| `--no-start` | set the project up (`.jonggrang/`, `.gitignore`, harness wiring, `jonggrang.yaml` when the flags or the wizard ask for it) and exit without starting the team; `--lead`/`--workers` are then written to `jonggrang.yaml` |
| `--agents KINDS` | harnesses to wire into the project (only those that take no launch flags get project files) |
| `--reviewer SPEC\|none`, `--max-agents N`, `--placement tab\|role\|pane` | written to `jonggrang.yaml` (they pre-fill Customize in the wizard) |

`--lead` and `--workers` without `--no-start` still apply to this run
only, and pre-fill Customize.

`attach` joins a candi session. With more than one session on a terminal
it opens a session picker first: a centered table, running sessions (●)
first, then stopped ones (○), with their spaces, panes and the jonggrang
teams in them (this project's team with its live agents and done/total
tasks). The session `up` recorded for this project is preselected and
marked `◂ project`. `↑↓` (or `j`/`k`) moves, `↵` attaches (a stopped
session is started), `q` or `esc` quits. With exactly one session `attach`
joins it directly. `--session NAME` skips the picker, and so does a
non-terminal run: both join `--session`, else the recorded session, else
the session `up` would use (`default`, or the per-project one with
`per_project = true`). When that session holds this project's space, the
space is focused first.

`jonggrang down` stops this project's team: it closes the team's space,
marks its agents gone and leaves every other space alone. See
[Sessions](sessions.md#stop-one-team-down).

`attach --remote <ssh-target>` joins a team on another machine, with the
same picker over that machine's sessions (see [Remote teams](remote.md)).

## Run on a server: autostart

```bash
jonggrang autostart enable                 # install the user service
jonggrang autostart status                 # installed? which projects it would start
jonggrang autostart disable --project ~/src/app   # leave one project out (enable --project takes it back)
jonggrang autostart disable                # remove the service
```

`autostart enable` installs a user service: a systemd user unit
`jonggrang-autostart.service` on Linux (in `$XDG_CONFIG_HOME/systemd/user/`),
a launchd agent `dev.jonggrang.autostart` on macOS. At login (or boot) it
runs `jonggrang up --no-interactive` in every recorded project
(`jonggrang projects`) whose team was running and is not live now: its
`.jonggrang/runtime.json` still names a space (`jonggrang down` forgets
it). `up` starts the candi server and the team, each agent resumed with
its own conversation ([Automatic resume](teams.md#automatic-resume)).
Projects left out are kept in `$XDG_CONFIG_HOME/jonggrang/autostart.json`.

On Linux the service runs while you are logged in. When lingering is off,
`enable` prints the hint to start it at boot instead: `loginctl
enable-linger $USER`. Autostart never runs as root.

## Watching the team

![The team tab in candi with the lead and the board. Three tasks are queued. The lead adds two workers. They claim store and fmt, run their gates and commit. One of them claims ui, the lead stops the idle workers, and the board says all done](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/guide/task-flow.gif)

A real claude team. Each task goes queued, claimed (the board lists its
leased paths), gate, commit, done. The board lists tasks newest first.

Each agent is told its role and the work loop:

1. Claim a task. Its paths become the agent's lease.
2. Edit only leased paths.
3. Run the gate (`accept`).
4. Finish. A passed gate commits the task and marks it done.

You can watch without the TUI:

```bash
jonggrang watch          # board, reclaim, nudges, message delivery; exits when all is done
jonggrang status         # one snapshot; --watch redraws every second
jonggrang events -f      # NDJSON log; --since N skips older events
```

`watch` and `board` run the same orchestrator round, every 2 seconds by
default (`--interval`). Each round:

- puts the claimed work of dead panes, and of agents silent for 10 minutes,
  back on the queue. A waiting agent is never reclaimed for silence.
- nudges idle workers toward a ready task.
- prompts idle reviewers toward tasks awaiting approval.
- adds and stops workers when the team file has an `autoscale:` block (see
  [Teams](teams.md)).
- lists tasks grouped by status, newest first in each group (see
  [Keybindings](keybindings.md)).
- writes a session summary when every task is done (see
  [Session summary](commands.md#session-summary)).

## Point the lead at any text

You can send any text on screen to the lead: an agent's output, the
reviewer's findings, the board, a shell. The lead learns where it came from.

![A shell pane under the lead runs code that fails with KeyError. The traceback is selected with the mouse, right-click opens the menu, Send to lead… opens a comment box, the comment is typed and sent. The lead pane shows the quote from team pane w1:p7 with the comment, and the lead queues a fix task and adds a worker](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/guide/quote-to-lead.gif)

1. Select the text with the mouse. candi copies it when you let go.
2. Right-click the same pane and pick **Send to lead…**, or press
   `ctrl+b y`. The key sends the text you copied last, from any pane.
3. Type a question or an instruction in the comment box, or leave it empty.
   Enter sends; Esc cancels.

**Agent panes take the mouse.** Claude Code and pi turn on mouse
reporting, so a plain drag in their pane goes to the agent. Three ways
still work there:

| Way | What happens |
|---|---|
| plain drag | The agent copies the text (OSC 52). When that copy comes within 5 seconds of the drag, candi keeps it as the pane's copy. Right-click **Send to lead…** or `ctrl+b y` then sends it. |
| `shift`+drag | candi selects the text itself, as in any other pane. Some terminals keep shift+drag for their own selection and never pass it on. |
| copy mode | Keys only. Works in every pane. |

Copy mode:

| Key | What |
|---|---|
| `ctrl+b [` | copy mode in the focused pane |
| arrows or `h` `j` `k` `l` | move to the start of the text |
| `v` (or `V` for whole lines) | start the selection, then move to its end |
| `y` or Enter | copy it and leave copy mode |
| `ctrl+b y` | send what you copied to the lead |

The toast says `sent to lead`. The lead gets one message:

````text
[quote] from worker-2 (worker, task t4: Add the API)
claude · tab team · pane p_3 · 2026-12-25 10:04:00Z
```
error[E0425]: cannot find value `store` in this scope
```

why does this fail?
````

A pane that is not an agent shows as `[quote] from <tab> pane <id>`. The
lead answers or acts about exactly that text and names the source. Comments
from a diff ([Review a diff](files-and-git.md#review-a-diff)) arrive in the
same shape.

From a script, the same command: `jonggrang link quote --pane <id>
[--lines A-B] [--comment TEXT]`, with the text on stdin or in `--text`.
`--to NAME` sends it to another agent instead of the lead. A human may quote
any pane. An agent may quote only its own pane.

## Regenerating the README demo

The README Quickstart GIF and its three stills are recorded by a script,
not by hand. Images are not stored in this repo. They live in the public
repo [porcupine-md/blobs](https://github.com/porcupine-md/blobs) under
`jonggrang/<page>/`, and pages link to their
`https://raw.githubusercontent.com/porcupine-md/blobs/main/...` URLs.

```bash
scripts/demo/record.sh            # the real claude harness: lead + 1 worker, one tiny task
scripts/demo/record.sh --fake     # the e2e fake harness: no API key, no cost (CI, offline)
scripts/demo/record.sh --keep     # keep the sandbox under /tmp/jgdemo-<id> to look at
scripts/demo/record.sh --out DIR  # write the files to DIR
```

| Setting | What it does |
|---|---|
| `--out DIR` or `JG_DEMO_OUT` | Output directory. Default: a new `/tmp/jgdemo-out.XXXXXX`. A path inside this checkout is refused. |
| `JG_DEMO_BIN` | Binary to record. Default: `target/release/jonggrang`, built when missing. |

It writes `quickstart.gif` and `quickstart-{onboard,up,workspace}.png`, then
prints one publish command per file. Look at every frame first: no e-mail,
token or home path may show. Then publish:

```bash
scripts/demo/publish-blobs.sh /tmp/jgdemo-out.ab12cd/quickstart.gif jonggrang/quickstart/quickstart.gif
```

`publish-blobs.sh <local-file> <dest-path>` keeps a clone of the blobs repo
in `~/.cache/jonggrang-blobs` (`BLOBS_CACHE`). It copies the file to
`<dest-path>`, commits, pushes to `main` and prints the raw URL. Running it
again with the same file changes nothing. A push that loses a race is
rebased and pushed again, never forced. Files over 3 MB are refused. Keep
GIFs under about 1.5 MB.

The recorder needs `tmux`, `python3`, [agg](https://github.com/asciinema/agg)
(`cargo install --locked --git https://github.com/asciinema/agg`) and
[uv](https://docs.astral.sh/uv/) for the PNG stills. Nothing is added to
the build. Publishing needs push access to porcupine-md/blobs over SSH.

What it films, in a private tmux server of 144×38 (candi turns compact
mode on below 140×35):

1. `curl … | sh`: this checkout's `install.sh`, fed a local release
   tarball of the binary (`JONGGRANG_DOWNLOAD_BASE`, `file://`), installed
   into the sandbox (`JONGGRANG_INSTALL_DIR`);
2. `jonggrang onboard`, which the installer offers: Next through the steps,
   then Apply;
3. `jonggrang up` in a small project: the wizard's Default, Session, Apply;
4. `jonggrang attach`: the board, the lead and the worker; the worker
   claims the queued task, passes its gate and the board says all done.
   This stretch is fast-forwarded.

Isolation: every command runs with an emptied environment and everything
lives under `/tmp/jgdemo-<id>`: the install dir, `XDG_CONFIG_HOME` and
`XDG_STATE_HOME` (jonggrang's global team file, candi's sessions), the
project and its candi session. Every pane runs a plain shell with none of
your rc files. With the real harness `HOME` is kept so `claude` stays
logged in; with `--fake` it is a sandbox dir too. Your
`~/.config/jonggrang`, your candi sessions and herdr are never touched, and
teardown stops the sandbox's session and every process that carries its
`JGDEMO` marker.

Before it writes anything it shows your home directory on screen as `~`,
and it refuses to write the media if your home path or login name is
still in a frame. Look at the stills before you commit them anyway: no
account e-mail, token or other session may be on screen.
