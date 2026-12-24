# Sessions: switching between teams

A candi session is one running candi server with its own spaces, tabs and
panes. A team runs in a space of a session. You attach a terminal to one
session at a time.

| Fact | Detail |
|---|---|
| One per project | `up` names the session after the project's directory. It adds a short hash when another project already uses that name |
| Recorded | `up` writes the session and the team's space to `.jonggrang/runtime.json` |
| Kept when stopped | a stopped session keeps its saved state. Starting it again restores its spaces |
| Branch teams | a [branch](branches.md) team is a second space in the parent's session, not a session of its own |

## Inside candi: Sessions…

![In candi, ctrl+b S opens the Sessions dialog over the demo-app team: demo-app marked here, docs-site below; Down and Enter jump to docs-site, whose lead and board fill the screen](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/sessions-jump.gif)

`ctrl+b S` lists the sessions. `↓` and `↵` jump from demo-app to docs-site.

Open the list in one of three ways:

- `ctrl+b S` (`shift+s`)
- **Sessions…** at the bottom of a space's right-click menu
- **sessions…** in the sidebar's launcher menu

Each row shows `●` running or `○` stopped, the session name, its spaces and
panes, and its team: live agents and done/total tasks. `◂ here` marks the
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

![After ctrl+b q detaches, jonggrang attach in demo-app shows the session picker: demo-app marked project and preselected, docs-site below; Enter attaches to demo-app](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/sessions/attach-picker.gif)

`ctrl+b q` detaches. `jonggrang attach` then shows the picker, with this project's session preselected.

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
jonggrang up --session docs-site       # start or join the team in that session
```

| Command | Session it uses |
|---|---|
| `attach` | `--session`, else the session `up` recorded for this project, else the project's default |
| `up` | `--session`, else `$CANDI_SESSION`, else the session this project's team still runs in, else one per project |

`attach` without a terminal behaves like `--session`: no picker.

## When the team already runs

`up` never starts a second team. When this project's team runs, `up`
attaches to its session with the team's space focused. When the recorded
session is stopped, `up` starts it and attaches. A restarted session has
its tabs back but plain shells where the agents and the board ran, so `up`
starts the team again in it, with the same agent names and tasks.
Naming another session with `--session` while the team runs asks whether
to attach to the running team or start a second team there.
Details: [Start the team](guide.md#start-the-team).

## On another machine

`jonggrang attach --remote <ssh-target>` shows the same picker over that
machine's sessions. Inside, **Sessions…** lists the remote machine's
sessions, and a jump reconnects to the chosen session on the same host.
See [Remote teams](remote.md).

## Plain CLI

`jonggrang runtime session` lists, attaches, stops and deletes sessions
without a UI:

```bash
jonggrang runtime session list
jonggrang runtime session stop <name>
```
