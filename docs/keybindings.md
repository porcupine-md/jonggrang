# Keybindings

**Terminal (candi).** Press the prefix `ctrl+b`, then the key. `ctrl+b ?`
lists every key; rebind them under `[keys]` in the candi config.

| Key | Action |
|---|---|
| `a` | show the board: focus it, or split one off the focused pane (a hidden board comes back) |
| `A` (`shift+a`) | hide the board / show it again (`toggle_board`; it keeps running, see [Hide the board](teams.md#hide-the-board)) |
| `m` (also `shift+F10` / Menu, no prefix) | pane menu: everything right-click offers, from the keyboard |
| `i` | hide the focused agent pane (it keeps running; `agent hide`) |
| `I` | pick a hidden agent to show again (`agent show`) |
| `y` | send the text you copied last to the lead, with a comment ([Point the lead at any text](guide.md#point-the-lead-at-any-text)) |
| `B` | next blocked agent |
| `v` / `-` | split right / down |
| `x` / `z` | close / zoom the pane |
| `h` `j` `k` `l` | focus a pane (`H` `J` `K` `L` swap) |
| `c` / `n` / `p` / `1`…`9` | new / next / previous / numbered tab (also `alt+→` / `alt+←`, no prefix) |
| `w` / `g` | workspaces / find an agent, pane or workspace |
| `N` (`shift+n`) | new workspace: opens the **Open project** picker ([New workspace: Open project](#new-workspace-open-project)) |
| `S` (`shift+s`) | Sessions…: list sessions with status; jump / stop / remove ([Sessions](sessions.md)) |
| `t` | Activity: every pane, in any tab or space, whose program reports it is blocked (and why), working (with progress) or finished/failed and not yet seen; ↵ focuses it ([Activity](#activity)) |
| `r` / `[` | resize mode / copy mode ([Scrolling and copy mode](#scrolling-and-copy-mode)) |
| `P` | rename the pane |
| `b` | toggle the sidebar |
| `q` | detach (the team keeps running) |

**Switching tabs without the prefix.** `alt+←` / `alt+→` (`option+←` /
`option+→` on macOS) go to the previous / next tab. candi keeps those two
keys, so the program in the pane never gets them. `ctrl+←` / `ctrl+→` are
not bound: shells and agent prompts still get them for jumping a word.

On macOS, how option+arrow arrives depends on the terminal:

- **Sends the modified arrow** (iTerm2, WezTerm, Ghostty and kitty, with
  option set to act as alt): it switches tabs.
- **Sends word jump** (Terminal.app, or iTerm2 with option as "Esc+"): it
  arrives as `alt+b` / `alt+f`, which candi passes on to the pane, so word
  jump keeps working there.

To give alt+arrows back to the pane, or move tab switching to other keys,
set the actions in the candi config (`[keys]`), then **Reload config**
(`ctrl+b R`):

```toml
[keys]
previous_tab = "prefix+p"                       # prefix only
next_tab = "prefix+n"
# or other keys, e.g.:
# previous_tab = ["prefix+p", "ctrl+shift+left"]
# next_tab = ["prefix+n", "ctrl+shift+right"]
```

The pane menu (right-click or `ctrl+b m`) has the jonggrang items inside a
project: Send to lead… (first, when you selected or copied text in that
pane; in an agent pane a plain drag copies through the agent, `shift`+drag
selects in candi, see [Point the lead at any text](guide.md#point-the-lead-at-any-text)), Show board, Hide board
(while the board is shown; while it is hidden, Show board puts it back), Restart pane, Restart pane (resume chat),
Rename agent…, Stop agent, Hide agent pane, Hidden
agents ▸, Add worker (claude / pi).

**Restart pane** puts a pane jonggrang started back to what it started
there, in the same pane and tab, whatever it shows now: in an agent pane
it is Restart agent (`jonggrang agent restart --pane PANE`: the agent comes
back with its id, name, harness, model and kickoff, the lead too), in the
board pane it relaunches the board, and in a files, git, changes or issues
viewer pane it runs the viewer's command again. When the program already
quit to a shell it runs at once; when it still runs, a confirm says it
loses its current state (an agent keeps its task and leases). **Restart
pane (resume chat)**, on claude agent panes, restarts the agent with its own
last conversation (`--resume`). Neither item shows on a plain shell pane. Right-clicking an agent in the sidebar's
agent list opens that agent's pane menu, so you can reach these items without
finding the pane first.

The space menu (right-click a space in the sidebar) of a space running a
jonggrang team has **Hide board** or **Show board** (`jonggrang board hide`
/ `board show`, like `ctrl+b A`), and **Reset layout…**. It asks the server for the plan
of `jonggrang layout reset --dry-run` and shows it, one line per change, in a
centered confirmation: `↵` resets, `esc` cancels. When nothing would
change, a notice says so. See [teams](teams.md) for what a reset does.

**Apply team config…** (same menu) runs `jonggrang team apply --dry-run`
and shows its plan (restart, add, stop, later) in the same centered
confirmation: `↵` applies it. Busy agents change once they are idle. When
the plan has busy agents waiting, a third button, `n` **apply now**, runs
`team apply --now`: busy agents lose their current context, but their task
and leases stay held and they get a `▶ resume` prompt. When the running team
already matches the team file, a notice says so. See [teams](teams.md).

**Restart agents…** (same menu) gives agents a fresh context. It first
counts the working agents (`jonggrang agent restart --all --dry-run`), then
opens a centered choice: **Idle agents only (safe)**, **All agents — N are
working and lose their current context**, or **Cancel**. The chosen mode's
plan (who restarts, who is kept) is then confirmed like a reset: `↵`
restarts, `esc` cancels. The lead is never restarted from the menu.

**Move to session…** (same menu) moves the team to another candi session:
a centered list of the other sessions (`●` running, `○` stopped) and **New
session…** (type a name). The plan of `jonggrang session move <name>
--dry-run` is confirmed like a reset; `↵` moves the team and switches this
client to that session, `esc` cancels. See [Move a team to another
session](sessions.md#move-a-team-to-another-session).

**New tab** (`ctrl+b c`, the tab bar's `+`, the tab menu's **New tab**,
the mobile view) inside a jonggrang project first opens a small centered
choice of what the tab runs: **Shell** (highlighted: `↵` gives the plain
shell, and the tab name prompt when `prompt_new_tab_name` is on),
**Files**, **Git**, **Board**, and **Changes** / **Issues** when the
project's team file has those tabs. `esc` cancels. Each runs what `jonggrang
up` runs for that pane, through `jonggrang tab new KIND` (see
[commands](commands.md)), and **Restart pane** works on it. **Board** never
starts a second board: when the team's board runs it is shown (if hidden)
and focused instead; only when no board runs does a new board tab open (it
runs the orchestrator, like any board) and becomes the team's board: it is
recorded in `.jonggrang/runtime.json`, so the next **Board** reuses it and
`board hide`/`show`, compact mode and **Restart pane** act on it. Outside a project, or on a server
without jonggrang, a new tab is a plain shell at once, as before.

**MCP servers…** (same menu, only for a team you reached with `jonggrang
attach --remote`) opens the [local MCP servers](#local-mcp-servers) dialog.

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
done" banner). `?` opens help. Every key below can be rebound, see
[Rebind board and viewer keys](#rebind-board-and-viewer-keys).

Tasks are grouped by status, newest first in each group. The groups go:
running, claimed, waiting, approval and review, blocked, queued, done,
cancelled. `jonggrang status` uses the same order. `jonggrang task list`
keeps the order tasks were added, oldest first, so scripts get a stable list.

| Key | Action |
|---|---|
| `j` / `k` | select a task (`g` / `G` first / last) |
| mouse wheel | same as `j` / `k`. In a diff, links, peers or memory it scrolls. |
| right-click | agent menu for the agent row under the pointer |
| Enter | jump to that worker's pane |
| `d` | the selected task's commit in the [`changes` tab](files-and-git.md#changes); outside the session its diff (`jonggrang diff t1`) in the [diff viewer](files-and-git.md#diffs): `]` / `[` file, `n` / `N` hunk, `⏎` fold, `s` split, `f` file list, `v` select lines and `c` comment for the lead, `Esc` back |
| `f` | open the task's file in the viewer |
| `D` | uncommitted changes |
| `I` | import GitHub issues (`is:open label:jonggrang`), see [GitHub issues](github.md) |
| `r` | retry a review or blocked task (`task retry`) |
| `R` | on a done task: revert it after a confirm (`task revert`). `y` reverts, `R` again restarts the board, `n` or `Esc` cancels. On any other task: restart the board on the installed jonggrang |
| `b` | block the task and tell its worker |
| `l` | link messages |
| `m` | project memory (Enter shows a node) |
| `p` | [peers view](#peers-view), only when this server has a peer (the hint bar shows `p` then) |
| `[` / `]` | select an agent (▸) |
| `a` | add an agent: role, harness, name, tab (`agent add --save`) |
| `x` | stop the selected agent, after a confirm (`agent stop`) |
| `n` | rename the selected agent (`agent rename --save`) |
| `y` | cycle the selected agent's tab layout (`layout --save`) |
| `h` | hide or show the selected agent's pane (`agent hide` / `agent show`) |
| `o` | agent menu for the selected agent |
| `s` | dismiss the session summary banner |
| `?` | help |
| `q` | quit (`Esc` does not quit the board: it only closes an overlay) |

`f` and `D` only work inside the candi session; the board will not take over
its own terminal.

### Peers view

`p` opens the board's **peers** view when this server has at least one
[peer](peers.md); with none, the key only says how to pair one. It is
read-only: pair, change the mode or scope and revoke with `jonggrang peer`.
It scrolls like the links view (`j` / `k`, space / `b`, `g` / `G`, `Esc`
back) and shows:

- one row per peer, as `jonggrang peer list` has it: name, mode granted /
  received (here / there), transport, online (`yes/iroh`, `no`, `daemon?`
  when the tunnel daemon is not running), this project's queued and
  expired envelopes for it (as `link_list` counts them), state (`active`,
  `removing (revoke pending)`, `revoked by peer`, `expired`), the scope
  (`api +agents / there: web`), and its agents when it shares them
  (`peer scope --agents on` there; read live while the view is open,
  `unavailable: …` when offline);
- **PROXY TASKS**: tasks delegated to a peer (`to`, `id@peer`) or from a
  peer (`from`, with the local task id once accepted), newest first, with
  their status and reason;
- **PEER LOG**: the last 12 lines of `jonggrang peer log`.

The board reads this every 5 seconds on its own thread, so a slow peer
never stalls the task list.

## Activity

`ctrl+b t` (also **activity…** in the global menu; rebind with `activity`
under `[keys]`) opens a centered list of the panes that need a look. It is
built from the OSC 7501 program status that programs in the panes report
(the same records the socket method `pane.program_status` returns):

- `!` **blocked**, with its kind (`permission`, `question`, `auth`)
- `✗` **error** and `✓` **done**, until you have seen the pane
- `●` **working**, with its progress when the program reports one

Each row shows the status, the agent or pane name, `space › tab` and the
program's title or message. The most urgent come first. `↵` (or a click)
focuses the pane, wherever it is. `j`/`k` or the arrows move, `r` refreshes,
`esc` closes. While it is open, the list refreshes every two seconds.

## New workspace: Open project

`ctrl+b N`, the sidebar's **+** and the phone layout's **+ new workspace** all
open a centered **Open project** picker:

- Type to filter the **Recent** projects (`jonggrang projects`, newest
  first; a project whose team runs says `running` or `running in session X`).
  `↑` `↓` move, `↵` opens, `esc` cancels and creates nothing.
- **Browse folder…**: type a path on the server (it starts at the server's
  home folder, `~/`).
  `tab` completes folder names, `↑` `↓` pick among the matching folders, `↵`
  opens the folder, `esc` goes back.
- **New project…**: a name and the folder to create it in (default: the
  folder of your most recent project, else `~`); `tab` switches fields, `↵`
  creates the folder on the server and runs `git init` in it.
- **Clone from git…**: a repository URL or `owner/repo`; a dim line shows
  where it goes on the server (`clones into ~/workspaces/<name> on this
  machine`). `↵` clones it and opens it like a stopped project; the
  loading space shows git's progress and, if the clone fails, `r` retry,
  `e` edit the URL, `esc` close. `esc` in the input goes back.
- **Empty shell**: the plain new workspace, as before (it still asks for a
  name when `prompt_new_workspace_name = true`).

Opening a project starts its team in your session with `jonggrang up`: a
space with a loading screen opens at once and becomes the team's space when
`up` is done (`r` retry, `s` shell, `esc` close if it fails). A project
already running here is only focused; one running in another session asks
before switching to it. Details: [Open a project from
candi](sessions.md#open-a-project-from-candi). Without jonggrang (plain
candi, or an older jonggrang) the picker shows only Empty shell. Browse
folder…, New project… and Clone from git… run on the server (`jonggrang
projects ls|new|clone`), so a client of `jonggrang attach --remote` browses,
creates and clones folders on the remote host. To
get the old behaviour back, set this in the candi config (`[ui]`, next to
`prompt_new_workspace_name`):

```toml
[ui]
new_workspace_picker = false   # a new workspace is an empty shell right away
```

## Local MCP servers

**MCP servers…** in the global menu (the launcher), and in the space menu of a
team reached with `jonggrang attach --remote`, opens a centered dialog of the
MCP servers kept on **this** machine ([Local MCP servers](local-mcp.md)). It
runs your local `jonggrang machine mcp`, also when attached remotely: the
server never sees commands, env values or headers. Each row shows the
transport, the scope, the tool allowlist and the server's status for this
connection: `forwarded` (enabled and in scope here), `not in scope`,
`disabled`, `error` (its last test failed), or `enabled` on a client that is
not attached to a remote team.

| Key | Action |
|---|---|
| `↑` `↓` (`k` `j`, `tab`) | move |
| `↵` | on a server: its actions (Enable/Disable, Scope…, Tools…, Test, Remove…); on **Add…** / **Import from Claude Code…**: open it |
| `space` / `e` | enable or disable the server |
| `s` | Scope…: all machines and sessions, only this machine (its saved label), or only this session |
| `t` | Tools…: starts the server here (`machine mcp test`), lists its tools with checkboxes (`space` toggles, `a` all/none, `↵` saves the allowlist) |
| `r` | Test: start it, list its tools, stop it; a failure marks it `error` |
| `d` / `x` / `Delete` | Remove… (asks first: `↵` or `y` removes) |
| `a` | Add…: a name, then a command line (stdio; quotes work) or an `http(s)://` URL, then `KEY=VALUE` rows (env for a command, headers for a URL; values are masked as you type). `tab` moves between fields, `↵` adds |
| `i` | Import from Claude Code…: your user-scope Claude Code servers with checkboxes (`space`), `↵` imports the checked ones, disabled |
| `esc` | back, or close the dialog |

Changes are written at once; while you are attached, your attach picks them
up and re-registers with the server. These keys are fixed (the dialog is
reached from the menus, it has no keybinding of its own).

### Confirm a local MCP tool call

For a local MCP server with confirm on ([Confirm](local-mcp.md#confirm)),
each tool call an agent makes opens a centered prompt in the candi client of
`jonggrang attach --remote`, over whatever else is open (even a popup
terminal): the tool as agents see it (`local-chrome.navigate`), who asked
(`requested by worker-2 (task foo, reported by server)`: the server's claim,
never trusted for the decision), a short argument summary and a countdown.

| Key | Action |
|---|---|
| `↵` | allow this call once |
| `t` | allow this tool for 10 minutes |
| `a` | allow this tool until you detach |
| `esc` | deny |

The prompt can open while you are typing in a pane, so the allow keys (`↵`,
`t`, `a`) arm only 0.7 s after a request is shown, and again each time the
next queued request moves up. Until then their hints are dimmed and
pressing them does nothing; the key is swallowed, not passed to the pane.
`esc` (deny) works at once.

Other keys, typed or pasted text and mouse clicks do nothing. Several
requests queue (the prompt shows `N more`); one decided or withdrawn
elsewhere disappears. No answer before the countdown ends means deny. The
dialog you had open comes back once the queue is empty. These keys are fixed.

## Rebind board and viewer keys

Every key lives in one file, the candi config (`~/.config/candi/config.toml`,
or `CANDI_CONFIG_PATH`): candi's prefix keys under `[keys]`, the board's under
`[board.keys]` and the file viewer's (and every diff's) under `[viewer.keys]`.
Each entry maps an action name to one key or a list of keys:

```toml
[board.keys]
revert = "X"
retry = ["r", "t"]

[viewer.keys]
search = "F"
git_discard = "x"
```

A key is one character (`R`, `?`, case matters), `ctrl+x`, or a name:
`enter`, `esc`, `tab`, `space`, `up`, `down`, `left`, `right`, `pgup`,
`pgdn`, `home`, `end`, `backspace`, `delete`, `f1`…`f12`. Rebinding an action
replaces its default keys: the old key stops working on that screen (unless
you list it too). Hint bars and `?` help show the keys that work. Missing file
or tables: the defaults below. Restart the board or viewer to pick up a change.

Unknown action names, keys that do not parse, and conflicts (two actions of
one screen on the same key) are ignored, the default kept, and reported by
`jonggrang doctor` (the `keys` line). Text input (search, filters, the commit
message, the comment box), confirmations and the board's own forms and
overlays (memory, links, prompts) keep fixed keys. The viewer header still
writes the tabs as `1`…`5`.

**`[board.keys]`** (the task list):

| Action | Default | Action | Default |
|---|---|---|---|
| `down` / `up` | `j` `↓` / `k` `↑` | `first` / `last` | `g` `Home` / `G` `End` |
| `jump` | `enter` | `diff` | `d` |
| `files` | `f` | `diffs` | `D` |
| `import_issues` | `I` | `retry` | `r` |
| `revert` | `R` | `block` | `b` |
| `links` | `l` | `memory` | `m` |
| `peers` | `p` | | |
| `prev_agent` / `next_agent` | `[` / `]` | `add_agent` | `a` |
| `stop_agent` | `x` | `rename_agent` | `n` |
| `layout` | `y` | `hide_pane` | `h` |
| `agent_menu` | `o` | `dismiss_summary` | `s` |
| `help` | `?` | `quit` | `q` |

**`[viewer.keys]`**, everywhere and moving:

| Action | Default | Where |
|---|---|---|
| `tab_files` `tab_uncommitted` `tab_git` `tab_changes` `tab_issues` | `1` … `5` | every view |
| `help` / `quit` | `?` / `q` | every screen that lists them |
| `refresh` | `r` | files, lists, issues |
| `switch_focus` | `tab` | list ↔ viewer (files, changes, issues) |
| `find_file` | `ctrl+p` | files |
| `toggle_uncommitted` | `D` | files ↔ uncommitted |
| `hidden_files` | `.` | files |
| `down` / `up` | `j` `↓` / `k` `↑` | lists, files, diffs, issues, git |
| `page_up` / `page_down` | `pgup` / `pgdn` | files, diffs, issues, git text |
| `top` / `bottom` | `g` / `G` | files, diffs, issues, git text |
| `open` | `enter` `l` | tree, changes list, issues list |
| `close_dir` | `h` `←` | tree |
| `search` | `/` | tree, files, issues |

Files and diffs:

| Action | Default | Action | Default |
|---|---|---|---|
| `next_match` / `prev_match` | `n` / `N` | `wrap` | `w` |
| `scroll_left` / `scroll_right` | `←` / `→` | `toggle_diff` | `d` |
| `markdown` | `m` | `fold` | `enter` |
| `next_hunk` / `prev_hunk` | `n` / `N` | `next_file` / `prev_file` | `]` / `[` |
| `split` | `s` | `file_list` | `f` |
| `select_lines` | `v` | `send_review` | `S` |
| `copy_all` | `Y` | `save_as` | `S` |
| `open_external` | `o` | `reveal` | `O` |

`select_lines` also starts a line selection in the Files view, where `y`
copies it. `copy_all`, `save_as`, `open_external` and `reveal` work in the
Files view (`save_as`, `open_external` and `reveal` also in the tree, on the
selected file).

Issues: `pickup` `p`, `open_pr` `o`, `back_to_list` `h` `←`.

Git view:

| Action | Default | Action | Default |
|---|---|---|---|
| `git_next_panel` | `tab` `l` | `git_prev_panel` | `h` |
| `git_open` (preview, hunks, lines) | `enter` | `git_back` | `esc` `h` |
| `git_commit` | `c` | `git_amend` | `A` |
| `git_push` / `git_pull` / `git_fetch` | `P` / `p` / `f` | `git_stage` (also resolve) | `space` |
| `git_stage_all` | `a` | `git_discard` | `d` |
| `git_tree` | `t` | `git_ignore` | `i` |
| `git_stash` | `s` | `git_pop` | `g` |
| `git_ours` / `git_theirs` / `git_both` | `o` / `t` / `b` | `git_checkout` | `space` `enter` |
| `git_new_branch` | `n` | `git_delete` (branch, stash) | `D` |
| `git_merge` | `M` | `git_rename` | `R` |
| `git_range` | `v` | | |

## Scrolling and copy mode

How to scroll with the keyboard depends on the pane:

| Pane | Keys |
|---|---|
| shell at a prompt | `PgUp` / `PgDn` scroll candi's scrollback by a page; any other key jumps back to the bottom. The mouse wheel scrolls too (`mouse_scroll_lines` under `[ui]`, default 3) |
| full-screen program or agent (alternate screen, or the program reads the mouse: `less`, `vim`, agent TUIs) | `PgUp` / `PgDn` and the wheel go to the program, which scrolls its own view. To scroll candi's scrollback anyway, use copy mode |
| any pane | `ctrl+b [` enters copy mode (action `copy_mode`; rebind it under `[keys]`) |
| board, file viewer, diff viewer | their own keys (`j` / `k`, `PgUp` / `PgDn`, `g` / `G`, the wheel): see **Board** above, [File viewer](#file-viewer) and [Diff viewer](#diff-viewer) |

In copy mode the keys are fixed (vi-like) and the pane stops following new
output until you leave:

| Key | Action |
|---|---|
| `h` `j` `k` `l` / arrows | move the cursor |
| `PgUp` / `PgDn`, `ctrl+b` / `ctrl+f` | page up / down (pane height − 2 lines) |
| `ctrl+u` / `ctrl+d` | half page up / down |
| `g` / `G` | top of the scrollback / bottom |
| `0` or `Home`, `^`, `$` or `End` | line start, first non-blank, line end |
| `w` `b` `e` / `W` `B` `E` | next word start, previous word start, word end (`W` `B` `E`: whitespace-separated words) |
| `{` / `}` | previous / next paragraph |
| `/` / `?` | search forward / backward (type, `↵`); `n` / `N` next / previous match |
| `v` or `space` / `V` | start a character / line selection |
| `y` or `↵` | copy the selection (or the current search match) and leave |
| `Esc` | clear the selection or search; with nothing to clear, leave |
| `q` | leave without copying |

## Send text to the lead

Any text on screen can go to the lead, with its source: the agent, its role
and task, the tab and the time. The lead gets it as a link message.

| Where | How |
|---|---|
| any candi pane | select text, right-click, **Send to lead…**, write a comment, `↵` |
| any candi pane | copy text, then `ctrl+b y` |
| a diff | `v` or a mouse drag selects lines, `c` opens the comment box. See [Diff viewer](#diff-viewer) |

From a script: `jonggrang link quote --pane ID --text TEXT --comment TEXT`.
Details: [Point the lead at any text](guide.md#point-the-lead-at-any-text).

## File viewer

`jonggrang files` (the `files`, `changes`, `git` and `issues` tabs). The header shows
the views with their keys. Press the key or click the tab.

| Key | View |
|---|---|
| `1` | Files: the tree, code and markdown preview |
| `2` | Uncommitted: changed files and their diffs against HEAD |
| `3` | Git: stage, commit, branches, stash, push and pull |
| `4` | Changes: recent task commits and the uncommitted diff |
| `5` | Issues: the repository's open issues |

The bottom row is the hint bar. It shows the main keys of the current
screen and ends with `? help`. `?` lists them all. Details:
[Files and git](files-and-git.md#files).

In the Files view, `v` (or a mouse drag, or a click on a line number)
selects lines, `y` copies them, `Y` copies the whole file, `S` saves a copy
(Save as…), `o` opens the file with the default app and `O` reveals it.
Right-click for the same actions plus Copy path and Copy path:line. See
[Select, copy and save](files-and-git.md#select-copy-and-save).

## Changes view

The `changes` tab (`jonggrang files --changes`, header tab `4` in the file
viewer): recent task commits on the left, the selected one's diff on the
right. Details: [Files and git](files-and-git.md#changes).

| Key | Action |
|---|---|
| `j` / `k`, `g` / `G` | select a task commit (or Uncommitted); its diff shows |
| `⏎` / `l`, click | open it and move to the diff |
| `Tab` | switch between the list and the diff |
| `1` / `2` / `3` / `4` / `5`, click | header tabs: Files, Uncommitted, Git, Changes, Issues |

In the diff the keys below apply.

## Issues view

The `issues` tab (`jonggrang files --issues`, header tab `5` in the file
viewer): open issues on the left, the selected one with its comments on the
right. Details: [Issues](issues.md).

| Key | Action |
|---|---|
| `j` / `k`, `g` / `G`, `PgUp` / `PgDn` | move in the list; in the issue, scroll |
| `⏎` / `l`, `Tab` | read the issue; `h` or `Tab` back to the list |
| `p` | pick the issue up: a branch team whose lead plans it (`y` confirms) |
| `o` | open the pull request of a picked-up issue whose tasks are done (`y` confirms) |
| `/` | filter the list; `⏎` keeps the filter, `Esc` clears it |
| `r` | refresh now (the list also refreshes every 60 seconds) |
| `1`-`5`, click | header tabs |

## Diff viewer

The same keys in every diff: the Uncommitted and Changes tabs of
`jonggrang files`, the Git
view's preview, the board's `d` and `jonggrang diff <task>`. Details and
the differences between them: [Files and git](files-and-git.md#diffs).

| Key | Action |
|---|---|
| `j` / `k`, `PgDn` / `PgUp`, `g` / `G` | scroll, page, top / end |
| `]` / `[` | next / previous file |
| `n` / `N` | next / previous hunk |
| `⏎` | fold or unfold the file at the top (Git view: line mode) |
| `s` | split (side-by-side) or unified view; split needs 100 columns |
| `f` | file list (`⏎` jumps, `Esc` closes) |
| `←` / `→` | scroll long lines sideways |
| `v` | select lines (not in the Git view); see [Review a diff](files-and-git.md#review-a-diff) |
| `S` | send the queued review comments to the lead |
| mouse drag | select lines, or text inside one line |
| right click | menu: Send to lead…, Copy, Send N comments to lead |

With a selection:

| Key | Action |
|---|---|
| `j` / `k` | extend the selection |
| `h` / `l` | split view: old side only / new side only (again: both) |
| `c` | comment box for the lead |
| `y` | copy the selected lines (OSC 52) |
| `Esc` / `v` | cancel the selection |

In the comment box:

| Key | Action |
|---|---|
| `Ctrl+S` | send to the lead now (with any queued comments) |
| `Ctrl+A` | add to the review queue; send later with `S` |
| `⏎` | new line |
| `Esc` | close the box |
