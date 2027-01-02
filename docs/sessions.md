# Sessions: switching between teams

A candi session is one running candi server with its own spaces, tabs and
panes. A team runs in a space of a session. You attach a terminal to one
session at a time.

| Fact | Detail |
|---|---|
| One shared session by default | every team runs in the session `default`, one space per project (`jonggrang:<project>`). Switching projects is switching spaces |
| A separate one | `up -s/--session NAME` runs the team in session NAME: joined when it exists (a stopped one is started), created when it does not. The wizard's New session row does the same, pre-filled with the directory name (a short hash is added when another project already uses it). `[session] per_project = true` in candi's `config.toml` makes that per-project session the default for every project |
| Recorded | `up` writes the session and the team's space to `.jonggrang/runtime.json`. A project that recorded its own session keeps it |
| Kept when stopped | a stopped session keeps its saved state. Starting it again restores its spaces |
| Branch teams | a [branch](branches.md) team is a second space in the parent's session, not a session of its own |

## Start a team: the Session step

![jonggrang up in demo-app opens the wizard. Step 2, Session, lists Default session: default first and preselected, with docs-site's team in it, then New session and the session scratch. n goes to the Summary, w applies. jonggrang attach then shows demo-app's space in the sidebar below jonggrang:docs-site](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/up-default-session.gif)

`jonggrang up` in demo-app, while docs-site's team already runs in `default`.

The wizard's Session step offers three kinds of row:

| Row | Where the team opens |
|---|---|
| Default session | a new space in `default`. First and preselected |
| New session | a session of its own, named after the directory. Edit the name in the row |
| Other sessions | a new space in that session. A stopped one is started |

`n` goes to the Summary, `w` applies and starts the team. `jonggrang attach`
then shows the new space next to the other teams in `default`.

`up` on a terminal asks where to run whenever the project has no session
yet, or its recorded session was deleted. A project that has its own
`jonggrang.yaml` gets no wizard. Instead it gets the
[Session picker](guide.md#the-session-picker): the same rows alone, where
`↵` starts the team in the session on the row and `q` quits. A project that
already has a session (recorded in `.jonggrang/runtime.json`, running or
stopped with its state saved) is never asked: `up` opens it, also after
`jonggrang down`. Nothing asks when `-s/--session`, `$CANDI_SESSION` (inside
a candi pane) or a branch sets the session, or with `--default`,
`--no-interactive`, `--dry-run`, `--no-start` or no terminal.

## The agents sidebar with several teams

When the agents sidebar lists agents from more than one space, it groups
them by space. Each group has a header line with the team name (the space
label without `jonggrang:`), for example `─ docs-site ─`. So two teams that
both have a `lead` and a `worker-1` are easy to tell apart. The space with
the most urgent agent (a blocked one first) comes first. Keys that move
between agents follow the same order. With one space there are no headers,
and the sidebar looks as before.

## Inside candi: Sessions…

![In candi, ctrl+b S opens the Sessions dialog over demo-app's space: default marked here with 2 spaces, scratch below; Down and Enter jump to the session scratch, whose lead and board fill the screen](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/sessions-jump.gif)

`default` holds two spaces, docs-site and demo-app. `ctrl+b S` lists the
sessions. `↓` and `↵` jump to the session `scratch`. To move between
docs-site and demo-app, pick their space in the sidebar instead: they are
in the same session.

Open the list in one of three ways:

- `ctrl+b S` (`shift+s`)
- **Sessions…** at the bottom of a space's right-click menu
- **sessions…** in the sidebar's launcher menu

Each row shows `●` running or `○` stopped, the session name, its spaces and
panes, and its teams: the team names, then live agents and done/total tasks
over all of them, e.g. `docs-site, demo-app 4 ag 0/0`. A long list of names
ends in `…`. The names come from the spaces labelled `jonggrang:<name>`,
the same as in the `jonggrang attach` picker. `◂ here` marks the
session you are in. Running sessions come first. Stopped ones fold into one
`○ N stopped…` row. The line under the table shows the highlighted
session's project path and team.

| Key | Action |
|---|---|
| `↵` | Jump: this terminal detaches and attaches to that session. A stopped session is started |
| `s` | Stop the session, after a confirmation. Stopping the one you are in asks twice, then detaches |
| `d` | Remove a stopped session's saved state, after a confirmation. Running sessions and `default` are refused |
| `r` | Refresh the list |
| `tab` | Show or hide the stopped sessions |
| `↑` `↓` or `j` `k` | Move |
| `esc` | Close. On a confirmation: back to the list |

A mouse click on a row opens its actions: **Jump to**, **Stop…** or
**Remove…**, and **Back**. More detail:
[candi's Sessions… page](../candi/docs/next/sessions.md).

## From a shell: the attach picker

![jonggrang attach in demo-app shows the session picker: default marked project and preselected, with the teams docs-site and demo-app; scratch below. Enter attaches to default with demo-app's space focused](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/attach-picker.gif)

`jonggrang attach` in demo-app, after `ctrl+b q` detached. The picker
preselects `default`, the session `up` recorded. `↵` attaches and focuses
demo-app's space.

`jonggrang attach` joins a session. With more than one session on a
terminal it shows a picker first:

- running sessions `●` first, then stopped ones `○`, with their spaces,
  panes and teams
- the session `up` recorded for this project is preselected and marked
  `◂ project`
- `↑` `↓` or `j` `k` move, `↵` attaches, `q` or `esc` quits. A stopped
  session is started first

With one session, `attach` joins it directly.

## By name

```bash
jonggrang attach --session docs-site   # no picker
jonggrang up --session docs-site       # join that session, or create it
jonggrang up -s docs-site              # the same
```

`-s` is short for `--session` in `up`, `attach` and `branch`.

| Command | Session it uses |
|---|---|
| `attach` | `--session`, else the session `up` recorded for this project, else `default` (or the per-project session with `per_project = true`) |
| `up` | `--session`, else `$CANDI_SESSION`, else the session recorded for this project (running, or stopped with its state saved), else on a terminal the session you pick, else `default` (or the per-project session with `per_project = true`) |

`attach` without a terminal behaves like `--session`: no picker. When the
session it joins holds this project's space, that space is focused first.

`up` never moves a running team. A project that recorded its own session
before the shared session existed keeps using it.

## A second view: `--follow-size`

Every tab has one size, and the client that sets it is the one that last
typed, focused, resized or moved there. With two clients of different
sizes on the same tab (a terminal at 160x50 and a second view at
120x35), each keypress in the other client resizes the panes. Every agent
in the tab then gets a resize signal and repaints its whole screen, so
the view jumps up and back down.

```bash
jonggrang attach --session docs-site --follow-size
```

A client attached with `--follow-size` never takes a tab's size while
another client without the flag views that tab. Its keys, focus and
window size leave the panes alone, and it shows them at the other
client's size, cropped or padded. When it is the only client on a tab, it
sets the size as usual. The tunnel's term stream (the desktop app's
terminal) always attaches this way ([Client protocol](protocol.md#term-stream)).
It works with `--remote` too.

## Stop one team: down

![In a new shell tab of demo-app's space, jonggrang down closes that space: jonggrang:demo-app leaves the sidebar and docs-site's lead, worker and board stay on screen](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/down.gif)

`jonggrang down` in a shell tab of demo-app's space. demo-app's space
closes. docs-site's team keeps running in `default`.

```bash
jonggrang down          # asks first when a task is in progress or an agent works
jonggrang down --yes    # no question
```

`down` closes this project's space in its recorded session. The agents, the
board and the viewers in it stop, and the agents are marked gone. Other
teams' spaces in the same session keep running. The `default` session
itself keeps running. A session of the project's own is stopped when
nothing else is left in it. `down` keeps the session name in
`.jonggrang/runtime.json`, so the next `up` starts the team in the same
session. Off a terminal, a busy team needs `--yes`.

## Move a team to another session

```bash
jonggrang session move scratch            # shows the plan, asks
jonggrang session move scratch --yes      # no question (needed off a terminal)
jonggrang session move scratch --dry-run  # the plan only (--json: {changes, lines, …})
```

Live terminals cannot migrate between candi servers, so a move closes the
team's space in its current session and runs `jonggrang up --session
<target> --no-interactive` there. The ledger stays: every agent comes back
with the same name, task and leases. An agent that held a task gets a
`▶ resume` prompt; a busy one loses its live context, as with `team apply
--now`. The target is created when missing and started when stopped.
If closing the old space fails, the move stops there and changes nothing:
the team keeps running where it was, so you can retry.
`.jonggrang/runtime.json` and the [recent projects](#recent-projects) entry
then name the target. Only this team's space is closed: other spaces and
the old session keep running (stop an empty one with `jonggrang runtime
session stop <name>`). Run from a pane inside the team's space, the move
carries on in the background (its output in `.jonggrang/move.log`), since
that pane closes with the space.

| Space menu of a team space | Move to session… |
|---|---|
| ![Right-clicking jonggrang:demo-app in the sidebar opens its space menu: Rename, Close, New branch…, Hide board, Reset layout…, Apply team config…, Restart agents…, Move to session…, Sessions…](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/project-picker-space-menu.png) | ![Move to session… lists the session scratch (● running), default (○ stopped), New session… and Cancel](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/project-picker-move-to-session.png) |

In candi: **Move to session…** in a team space's right-click menu lists the
other sessions (`●` running, `○` stopped) and **New session…** (a name
prompt). Picking one shows the plan in the centered confirmation; `↵` moves
the team and switches this client to the target session. The Open project
picker's "already running in session X" confirmation offers `m` **move it
here**: the same move, from X into this session.

## When the team already runs

`up` never starts a second team. When this project's team runs, `up`
attaches to its session with the team's space focused. When the recorded
session is stopped, `up` starts it and attaches. A restarted session has
its tabs back but plain shells where the agents and the board ran, so `up`
starts the team again in it, with the same agent names and tasks, each
agent resumed with its own last conversation where its harness can
([Automatic resume](teams.md#automatic-resume); `up --fresh` starts them
fresh).
Naming another session with `--session` while the team runs asks whether
to attach to the running team or start a second team there.
Details: [Start the team](guide.md#start-the-team).

## After a reboot

A reboot (or a crashed candi server) leaves each project's
`.jonggrang/runtime.json` naming the space its team ran in; `jonggrang
down` is what forgets it. Run `jonggrang up` in the project and the team
comes back in its session, with the same agents, tasks and leases, each
agent resumed with its own conversation where it can be. `jonggrang
autostart enable` does that for you at login/boot for every recorded
project whose team was running ([Run on a server: autostart](guide.md#run-on-a-server-autostart)).

## On another machine

`jonggrang attach --remote <ssh-target>` shows the same picker over that
machine's sessions. Inside, **Sessions…** lists the remote machine's
sessions, and a jump reconnects to the chosen session on the same host.
A team on another machine is started there with `jonggrang up`, so the
same rules apply: it opens in that machine's own `default` session unless
told otherwise. `attach --remote` itself is unchanged: when it skips the
picker (one session, or no terminal) and no `--session` is given, it still
joins the session named after the project's directory. Pass
`--session default` to reach the shared one. See [Remote teams](remote.md).

## Recent projects

Every `jonggrang up` that starts or joins a team, and every `jonggrang
branch` that starts one, records its project in a global list:
`$XDG_CONFIG_HOME/jonggrang/projects.json`, else
`~/.config/jonggrang/projects.json`. An entry already in the list moves to
the front. The list keeps the 50 newest. `up --dry-run` records nothing.

Each listing also finds the projects that exist already and adds them to
the list, so Recent is full even for projects started before 0.39.0. A
project is a directory with an initialised `.jonggrang/` (its
`state.db`). The listing looks in three places:

- **candi sessions**: every space of every session, `default` included.
  A running session is asked for its panes' folders. A stopped one is read
  from its saved `session.json`: each space's folder and its panes'
  folders. A folder inside a project counts for that project. No server is
  started. Sessions are asked in parallel, and one that has not answered
  within 0.8 s is skipped, so a hung session never stalls the picker.
- **branch clones**: the `<repo>.clones/*` folders of every known project
  ([branches.md](branches.md)).
- **the current directory**: its project, when it has one.

A project found this way gets the time its ledger was last written as
`last_used`, and the session it was seen in as `last_session`. A project
already in the list moves up when that time is later. A project you
`forget` is not added back until `up` or `projects add` records it again.

```bash
jonggrang projects                 # newest first: name, running <session> | stopped, path
jonggrang projects list            # the same
jonggrang projects --json          # the shape below
jonggrang projects add <path>      # record a project (a folder with .jonggrang/) by hand
jonggrang projects forget <path>   # drop one (its files are not touched)
jonggrang projects ls <dir> [--prefix P]   # sub-folders of dir (the picker's Browse)
jonggrang projects new [<parent>] <name>   # create a project folder + git init (New project)
jonggrang projects dir                     # the projects folder (~/workspaces unless set)
jonggrang projects clone <url> [--dir D] [--dry-run]   # git clone into ~/workspaces/<repo> (git import)
```

`projects ls` lists the folders in `<dir>` (`~` is `$HOME`) whose names
start with `--prefix`, sorted, at most 200; hidden ones only when the prefix
starts with `.`. With `--json`: `{"home", "dir" (canonical), "entries":
[{"name", "project" (holds .jonggrang/), "git" (holds .git)}], "truncated"}`.
`projects new` checks the name (one folder name, no leading `-`), creates
the folder (an empty existing one is reused, a non-empty one refused), runs
`git init` and prints the path (`--json`: `{"path", "git"}`). Without
`<parent>` it creates the project in the projects folder.

The **projects folder** is where both `projects new` (without a parent) and
`projects clone` put projects: `projects.dir` in the global team file
(`~/.config/jonggrang/jonggrang.yaml`, see
[teams.md](teams.md#global-team-config)), else the older key
`projects.clone_dir` (still read), else `~/workspaces`. It is created (mode
0755) when a project goes into it and it is missing. `projects dir` prints
it (`--json`: `{"dir", "home", "host", "exists"}`).

candi's picker runs `ls`, `new` and `dir` on the server through
`jonggrang.exec`.

`projects` works anywhere: it needs no project and ignores `--root`. With
no list file yet it prints `{"projects": []}` and exits 0.

A project whose directory no longer exists is skipped when listing. A
project is `running` when the session and space `up` recorded in its
`.jonggrang/runtime.json` are live: the server answers and still has that
space. Otherwise it is `stopped`. A server that has not answered within
0.8 s also counts as `stopped`. candi's project picker reads the JSON
form. Treat its shape as a contract:

```json
{
  "projects": [
    {
      "path": "/home/me/src/app",
      "name": "app",
      "last_used": 1767000000,
      "last_session": "default",
      "status": "running",
      "running": true,
      "session": "default",
      "workspace": "w3"
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `path` | the project root, canonical |
| `name` | its directory name |
| `last_used` | when `up` last ran there, or the project's last known use when it was discovered, in Unix seconds |
| `last_session` | the candi session `up` last used, or the one the project was discovered in (`default` is the shared one), or `null` |
| `status` | `running` or `stopped` |
| `running` | `true` when `status` is `running` |
| `session`, `workspace` | the live candi session and space while running, else `null` |

### Clone a repository

`jonggrang projects clone <url>` clones a git repository on this machine
(the server, when candi's picker runs it for a client of `attach --remote`)
and prints the folder it made:

```bash
jonggrang projects clone owner/repo                 # = https://github.com/owner/repo
jonggrang projects clone git@github.com:me/app.git --dir ~/code
jonggrang --json projects clone https://gitlab.com/me/app
# {"path": "/home/me/workspaces/app", "name": "app", "existing": false, "url": "https://gitlab.com/me/app"}
```

- **Where**: `<folder>/<repo name>`. The folder is `--dir`, else the
  projects folder (`projects.dir`, else `projects.clone_dir`, in the global
  team file; else `~/workspaces`, see [Recent projects](#recent-projects));
  it is created (mode 0755) when missing. The repo
  name is the URL's last path segment without `.git`, other characters
  than `A-Z a-z 0-9 . _ -` turned into `-`.
- **Already there**: when that folder is a clone of the same remote
  (`origin`, ignoring a trailing `/` or `.git`), nothing is cloned and it is
  reported with `"existing": true`, so the caller just opens it. When the
  folder exists otherwise, the clone goes to `<name>-2`, `<name>-3` ….
- **Accepted**: `https://…`, `http://…`, `ssh://…`, `git@host:owner/repo`,
  `file:///…`, an absolute path to a repository, and `owner/repo` for
  GitHub. Refused: git transports (`ext::`, `fd::`), anything starting with
  `-`, control characters, spaces in the scheme or host, over 2048
  characters.
- **Never prompts**: git runs with terminal prompts and askpass off and ssh
  in batch mode (`GIT_SSH_COMMAND='ssh -o BatchMode=yes'` unless you set
  your own `GIT_SSH_COMMAND`), and is stopped after 15 minutes. Its
  progress lines go to stderr. A private repository whose credentials this
  machine lacks fails at once with a hint: log in on this machine first
  (`gh auth login`, or an SSH key for the host). A failed clone leaves no
  folder behind.
- A successful clone is added to the recent projects. With `--json` the
  last line on stdout is `{"path", "name", "existing", "url"}` (`url` as
  given to git, the shorthand expanded).
- `--dry-run` clones and creates nothing: it prints the folder a clone
  would get (or the existing clone, with `"existing": true`). With `--json`
  it adds `"clone_dir"` (the folder it clones into, `~` expanded), `"host"` (this
  machine's host name) and `"dry_run": true`. candi's picker asks it while
  you type a URL.

## Open a project from candi

A new workspace in candi (`ctrl+b N`, the sidebar's **+**, the phone
layout's **+ new workspace**) opens the **Open project** picker:

![ctrl+b N in the session work opens Open project: a filter, then Recent with ~/src/other running in session scratch, ~/src/demo-app (stopped) and ~/src/repo running in session work, then Browse folder…, New project… and Empty shell](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/project-picker-picker.png)

- **Recent** lists `jonggrang projects`, newest first; a project whose team
  runs says `running` or `running in session X`. Type to filter, `↵` opens.
  A long path is shortened in the middle (`~/src/…/deep/project`) so the
  status stays whole; on a narrow terminal the status itself shortens to
  `running: X` or `running`. With no recent project yet it says
  `No recent projects yet: Browse folder… or New project…`.
- **Browse folder…** starts at the server's home folder (`~/`): `tab`
  completes, `↑` `↓` pick, `↵` opens.
- **New project…** asks a name and a folder: the server's projects folder
  (`~/workspaces` unless `projects.dir` says otherwise, from `jonggrang
  --json projects dir`), which you can edit. A dim line says where it goes,
  `creates ~/workspaces/<name> on this machine` (on a client of `attach
  --remote`: the server's host name). `↵` creates the folder on the server
  (the projects folder too, when missing) and runs `git init`. An existing
  empty folder is used; a non-empty one is refused.

  ![New project: name fresh, in ~/workspaces, and the dim line creates ~/workspaces/fresh on this machine; tab next field, ↵ create, esc back](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/project-picker-new-project.png)
- **Clone from git…** asks for a repository (`https://…`, `git@host:owner/repo`,
  `owner/repo` …, the forms of [Clone a repository](#clone-a-repository)).
  A dim line under it says where it goes, `clones into
  ~/workspaces/<name> on this machine` (on a client of `attach --remote`:
  the server's host name), updated as you type from `jonggrang --json
  projects clone <url> --dry-run`. `↵` clones on the server and opens the
  clone like a stopped project (see [Clone from git](#clone-from-git)); a
  repository already cloned there is opened at once.
- **Empty shell** is the old new workspace.

`esc` cancels and creates nothing. Without jonggrang there is no Recent,
and no Browse folder…, New project… or Clone from git… either: only Empty shell.
`[ui] new_workspace_picker = false` in the candi config restores the old
behaviour. Keys and details: [New workspace: Open
project](keybindings.md#new-workspace-open-project).

### What opening a project does

Opening a project starts its team in the session you are in. Which way
depends on where the team already runs:

- **Running in this session** (a Recent row saying `running in session X`
  where X is your session): no `up`, its space is focused.
- **Running in another session**: a centered confirmation, "<name> is
  already running in session X. Open it?". `↵` runs `jonggrang up --session
  X` on the server, which only focuses the team's space there, then switches
  this client to session X (the same switch as **Sessions…** → Jump). `esc`
  goes back to the list. `m` moves the team here instead (see [Move a team
  to another session](#move-a-team-to-another-session)). A second team is
  never started.
- **Stopped** (and every folder from **Browse folder…** or **New
  project…**): a new space for the project opens right away, focused, with a
  loading screen: "Initializing <name>… (jonggrang up)", a spinner and the
  last lines of `up`'s output. Meanwhile the candi server runs `jonggrang up
  --root <dir> --session <this session> --no-interactive`: no wizard, the
  project's `jonggrang.yaml` or else the default team. When `up` finishes,
  the space it built (lead, board, workers) is focused and the loading space
  is closed, so no extra empty space is left behind.

| Running in another session | Stopped: loading |
|---|---|
| ![other is already running in session scratch. Open it? ↵ switch to that session, m move it here, esc cancel](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/project-picker-confirm.png) | ![A new space demo-app, focused, shows Initializing demo-app… (jonggrang up) and ~/src/demo-app while up builds the space jonggrang:demo-app below it](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/project-picker-loading.png) |

The e2e scenario `project-picker` ([e2e/34-project-picker.yaml](../e2e/34-project-picker.yaml))
drives all of this in a real client and saves these screens (`jonggrang e2e
run --keep project-picker`, then `shots/*.ans` in the sandbox; render with
`scripts/demo/frames2cast.py --still`).

The loading space is closed rather than reused because `up` builds the
team's space itself from `jonggrang.yaml` (tabs, layout, board); taking over
an existing space would need a new `up` flag for no visible gain.

When `up` fails, the loading screen shows the error and the output with
three keys:

| Key | Does |
|---|---|
| `r` | retry: run `up` again |
| `s` | shell: drop the loading screen; the space's shell is already in the project folder |
| `esc` | close the space |

While `up` runs, keys typed into that space are ignored (candi's prefix keys
still work, so you can switch to another space meanwhile).

### Clone from git

`↵` on a URL in **Clone from git…** opens the loading space right away,
titled after the repository: "Cloning <name>…" with a spinner and git's
live progress lines (`Receiving objects: 42% …`), while the server runs
`jonggrang --json projects clone <url>`. When the clone is done the same
space goes on with "Initializing <name>… (jonggrang up)" and the team
starts exactly as for a stopped project (default team, this session). When
the repository was already cloned in the projects folder (`existing`), nothing
is cloned: a one-line notice says so and the clone is opened.

| Clone from git… | Cloning |
|---|---|
| ![Clone from git: Repository URL or owner/repo, with file:///srv/git/hello.git typed and the dim line clones into ~/workspaces/hello on this machine; ↵ clone and open, esc back](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/project-picker-clone.png) | ![A new space hello, focused, shows Cloning hello… with a spinner, the URL, and git's progress: Cloning into ~/workspaces/hello, Enumerating, Counting and Compressing objects](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/project-picker-cloning.png) |

The e2e scenario `project-picker` clones a `file://` repository this way
into the sandbox's projects folder (`projects.dir`), opens the same URL again (the
existing clone, no second folder) and checks that a refused URL
(`ext::foo`) only shows the error.

When the clone fails (a refused URL, an authentication failure on a private
repository, the network), the loading space shows git's last lines and the
hint (for a private repository: log in on the server, e.g. `gh auth
login`), with three keys:

| Key | Does |
|---|---|
| `r` | retry the clone |
| `e` | edit the URL: close the space and reopen the picker on Clone from git… with the URL |
| `esc` | close the space |

### Remote servers

Everything the picker does runs on the candi server, where the team runs:
Recent, the space's folder, `up`, and also **Browse folder…** and **New
project…**, which ask the server's jonggrang (`jonggrang --json projects
ls <dir>` while you type, `jonggrang --json projects dir` for the default
folder, `jonggrang --json projects new [<parent>] <name>` to create), and **Clone from git…** (`jonggrang --json projects clone <url>
[--dry-run]`, see [Clone a repository](#clone-a-repository)), which clones
into the host's projects folder. So a client of `jonggrang attach --remote` (say a Mac attached to a
Linux host) browses and creates folders on the remote host, and paths are
typed as the host sees them (`~` is the host's home). With another machine
picked in the sidebar the picker shows no Recent, Browse, New project or Clone from git…
(this client's session means nothing there): only **Empty shell**.

## Plain CLI

`jonggrang runtime session` lists, creates, renames, attaches, stops and
deletes sessions without a UI (each takes `--json`):

```bash
jonggrang runtime session list
jonggrang runtime session create <name>            # a new named session, stopped
jonggrang runtime session rename <name> <new-name> # a stopped named session
jonggrang runtime session stop <name>
jonggrang runtime session delete <name>            # a stopped named session
```

`runtime session stop` stops every team in that session. To stop only one
team, use `jonggrang down` in its project.

`create` makes the session's directory; its server starts when a team opens
in it (`jonggrang up --session <name>`) or someone attaches. `rename` refuses
a running session (stop it first) and a new name that exists. Neither works
on `default`, which always exists. Projects that last ran in a renamed
session keep the old name as their last session in the projects list.

An operator client (a phone or desktop app over the tunnel) does the same
with the `session_create`, `session_rename` and `session_kill` tools
([operator MCP](operator-mcp.md)): `session_kill` always asks you to confirm
in candi, and for the default session or the operator's own one it asks
every time, also in full mode. An operator scoped to some projects (`--project`)
cannot kill or rename a session that holds a project outside that scope
(running there, or with it as its last session).
