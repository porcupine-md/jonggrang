# Sessions…

The session list shows every candi session on the server's machine and lets
you jump to one, stop it, or remove it.

Open it with:

- **`prefix+shift+s`** (default keybinding `keys.sessions`; rebind or unbind it in
  `config.toml`),
- **Sessions…** at the bottom of any space's right-click menu,
- **sessions…** in the sidebar's launcher menu.

However it is opened, the list is a dialog centered in the terminal, and so
are a row's actions and the stop / remove confirmations.

The list is a table:

```
┌─ Sessions ─────────────────────────────────────────┐
│   session      spaces  panes  team                 │
│ ● team ◂ here       2      5  3 ag 4/9             │
│ ● spare             2      5  —                    │
│ ○ 2 stopped…  (tab: show)                          │
├────────────────────────────────────────────────────┤
│ ~/work/proj · 3 agents · 4/9 tasks                 │
│ ↵ jump · s stop · d remove · r refresh · esc close │
└────────────────────────────────────────────────────┘
```

- `●` running or `○` stopped, and the session name (long names end in `…`);
  `◂ here` marks the session this client is attached to,
- the number of spaces and panes of a running session,
- the team: live agents and done/total tasks of its jonggrang projects
  (projects whose `.jonggrang/runtime.json` names the session), or `—`.

Running sessions come first, the current one on top. Stopped sessions fold
into one `○ N stopped…` row: `tab` (or `↵` / a click on that row) shows them
below the running ones, and the client remembers that choice until it exits.

The line under the separator describes the highlighted session: its project
path(s), with the home directory as `~` and long paths cut in the middle, and
its team, or `stopped`. The dialog is at most 80% of the terminal wide; when
there are more sessions than fit, the rows scroll (an arrow on the right shows
there are more) and the header, detail line and key hint stay put.

| Key | Action |
| --- | --- |
| `↵` | Jump: detach, then attach this terminal to that session (a stopped session is started) |
| `s` | Stop the session, after a confirmation. Stopping the session you are in asks twice, then detaches |
| `d` | Remove a stopped session's saved state, after a confirmation. Running and `default` sessions are refused |
| `r` | Refresh the list |
| `tab` | Show or hide the stopped sessions |
| `↑` `↓` / `j` `k` | Move |
| `esc` | Close (on a confirmation: back to the list) |

With the mouse, clicking a row opens its actions: **Jump to**, **Stop…** or
**Remove…**, and **Back**.

## Remote attach

All listing, stopping and removing runs on the server, through the API methods
`session.list`, `session.stop`, `session.delete` and `session.job.result`. Under
`jonggrang attach --remote <host>` the list is the remote machine's, and a jump
reconnects the SSH bridge to the chosen session on the same host.

A client viewing a saved SSH machine as a secondary endpoint can list and
manage that machine's sessions, but it only jumps from the server it was started
for.
