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
| `S` (`shift+s`) | Sessions…: list sessions with status; jump / stop / remove ([Sessions](sessions.md)) |
| `r` / `[` | resize mode / copy mode |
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
(while the board is shown; while it is hidden, Show board puts it back), Rename agent…, Stop agent, Hide agent pane, Hidden
agents ▸, Add worker (claude / pi). Right-clicking an agent in the sidebar's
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

Tasks are grouped by status, newest first in each group. The groups go:
running, claimed, waiting, approval and review, blocked, queued, done,
cancelled. `jonggrang status` uses the same order. `jonggrang task list`
keeps the order tasks were added, oldest first, so scripts get a stable list.

| Key | Action |
|---|---|
| `j` / `k` | select a task (`g` / `G` first / last) |
| mouse wheel | same as `j` / `k`. In a diff, links or memory it scrolls. |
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
