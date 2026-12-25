# Files and git

Two views for the project: a read-only file viewer and a git view. Inside
the jonggrang session each opens in its own tab (`files`, `changes`, `git`).
Outside it, or with `--here`, it runs in the current terminal.

## Files

![In the jonggrang workspace, a click on the files tab opens the viewer; clicks expand todo/ and open store.py with syntax highlighting; a search for "save" highlights its matches; the 2 key shows the uncommitted changes with the diff](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/files-and-git/files.gif)

The `files` tab in the workspace: a file opened from the tree with mouse
clicks, a search, then the uncommitted changes (`2`).

```bash
jonggrang files                 # tree + viewer at the project root
jonggrang files src/lib.rs:40   # open a file, scrolled to line 40
jonggrang files --diffs         # open on the uncommitted changes
jonggrang files --changes       # open on recent task commits (the changes tab)
jonggrang files --task t3       # the same, with t3's commit selected
jonggrang files --here          # this terminal, even inside the session
```

The viewer only reads. It never changes a file.

| Key | Does |
|---|---|
| `j` / `k`, `⏎` / `l`, `h` | move in the tree, open, close |
| `Tab` | switch between the tree and the viewer |
| `.` | show hidden files |
| `/`, `n` / `N` | search in the file, next / previous match |
| `m` | markdown: preview or source |
| `1` / `2` / `3` / `4`, click | header tabs: Files, Uncommitted, Git, Changes |
| `?` / `q` | help / quit |

The header shows each tab with its key (` 1 Files  2 Uncommitted  3 Git  4
Changes `); the active one is highlighted. Click a tab to switch to it.

The bottom row is a one-line key hint bar for the current screen: the tree,
a file, a diff, the Changes list and each Git panel. It lists the most
useful keys first and always ends with `? help`. On a narrow terminal it
drops the less useful keys instead of wrapping. `?` opens the full key list,
grouped by screen, in two columns when the terminal is wide enough.
The bar and the help are built from the same key tables the viewer uses, so
they always match the keys that work.

Code gets syntax highlighting. Markdown opens as a preview.

## Changes

The `changes` tab shows what the agents changed. Every task whose gate
passes is committed at once, so the uncommitted diff is usually empty. This
view lists the recent task commits instead.

- On the left: the task commits reachable from `HEAD`, newest first. Each
  row shows the task id, the title, the agent, `+added −removed` and the age
  (`5m`, `3h`, `2d`). A task commit is one with a `Jonggrang-Task:` trailer
  (or a `tN: title` subject). Other commits are left out.
- While the tree has uncommitted changes, **Uncommitted** is pinned on top.
  It shows the whole working tree against `HEAD`, new files included.
- On the right: the diff of the selected entry, in the diff viewer below.

The list follows new commits while it is open: when `HEAD` moves or the tree
gets dirty or clean, it is read again and the selection stays on the same
entry.

| Key | Does |
|---|---|
| `j` / `k`, `g` / `G` | select an entry (its diff shows) |
| `⏎` / `l`, click | open the entry and move to its diff |
| `Tab` | switch between the list and the diff |
| `1`-`4` | header tabs |

On the board, `d` on a task opens the `changes` tab (it is created if the
team has none) with that task's newest commit selected. A task with no
commit yet says so; its work is under Uncommitted, and the view selects
the commit when it lands. Outside the session the board shows the task's
diff itself, as before.

The Uncommitted tab (`2`) shows only uncommitted changes, one file at a
time. When the tree is clean it says so and points to the changes tab.

The default team has a `changes` tab between `files` and `git`. A project
with its own `jonggrang.yaml` adds one with `kind: changes` (see
[Teams](teams.md)).

## Diffs

Every diff in jonggrang uses the same viewer:

- the Uncommitted tab of the file viewer (`jonggrang files --diffs`, `2`,
  or `D` on the board), and `d` on an open file;
- the Changes view (the `changes` tab, `4`): a task commit or the
  uncommitted diff;
- the preview of the Git view;
- a task's diff: `d` on the board, or `jonggrang diff <task>`.

It looks like GitHub's diff view:

- Each file starts with a header bar: the path, `+added −removed`, and a
  badge for new, deleted, renamed or binary files.
- Each hunk starts with a dim band: `@@ -a,b +c,d @@` and the enclosing
  function, when git knows it.
- Two line-number columns: the old line and the new line.
- Added lines are green, removed lines red. Inside a changed line the
  changed words are a darker shade.
- The code keeps its syntax highlighting.
- The view is unified. `s` switches to a split (side-by-side) view. The
  split view needs at least 100 columns. In a narrower pane the view stays
  unified and the status line says so.

When you scroll inside a file, its header bar stays at the top.

| Key | Does |
|---|---|
| `j` / `k`, `PgDn` / `PgUp`, `g` / `G` | scroll, page, top / end |
| `]` / `[` | next / previous file |
| `n` / `N` | next / previous hunk |
| `⏎` | fold or unfold the file at the top |
| `s` | split / unified view |
| `f` | file list: pick a file, `⏎` jumps to it |
| `←` / `→` | scroll long lines sideways |

Differences between the surfaces:

- In the Uncommitted tab one file shows at a time. `]` / `[` select the next or
  previous changed file, and `f` moves to the list on the left.
- In the Git view the file preview keeps its staging keys: `j` / `k` and
  `n` / `N` select a hunk, `⏎` enters line mode, `Space` stages. `]` / `[`
  move to the next or previous file of the Files panel, `f` goes to that
  panel, and `Esc` / `h` / `←` go back. A commit, stash or folder preview
  (several files) has all the keys above.
- On the board, `Esc` goes back to the task list and `q` quits.
- `jonggrang diff <task>` opens the viewer only when stdin and stdout are a
  terminal. Piped (`jonggrang diff t1 | less`) or with `--json` it prints
  the plain diff as before. `q` or `Esc` closes the viewer.

## Review a diff

You can select lines in a diff and send them to the team's lead as a
revision request. This works in the Uncommitted and Changes tabs and `d` of
the file viewer,
in a task's diff on the board (`d`) and in `jonggrang diff <task>`. The Git
view's preview does not have it.

Select lines:

- Drag with the mouse over the lines. A drag inside one line selects that
  text only. A click on a line number selects that line.
- Or press `v` to start a selection at the top line, then `j` / `k` to
  extend it. In the split view, `h` takes only the old side and `l` only the
  new side; press it again for both sides. `Esc` cancels.

A selection stays inside one file. It can span hunks. The selected lines
are highlighted and the status line counts them.

Act on the selection:

- `c`, or right-click and pick **Send to lead…**, opens a comment box. Type
  the comment; `⏎` starts a new line. `Ctrl+S` sends it now. `Ctrl+A` adds
  it to the review and sends nothing yet. `Esc` closes the box.
- `y`, or **Copy** in the right-click menu, copies the selected lines (or
  the selected text) to the clipboard with OSC 52.

Comments added with `Ctrl+A` wait in a queue, like a GitHub review. The
status line shows how many. `S` (or **Send N comments to lead** in the
right-click menu) sends them all in one message. `Ctrl+S` in the comment box
sends the queue together with the new comment. In the Uncommitted and
Changes tabs the queue
is kept when you switch files. If sending fails, the comments stay queued.

After sending, the status line says `sent to lead`. The message goes to the
lead's inbox on the link bus, the same way as `jonggrang link send lead`.
It is sent from you (`human`), or from the agent in `$JG_AGENT` when the
viewer runs as an agent. It looks like this:

````text
[quote] from the diff of task t3: src/count.rs:2-3
Review of task t3: 1 comment. Fix exactly what is quoted.

## 1. src/count.rs:2-3 (old 2, new 2-3)
```diff
-fn count(items: &[u32]) -> usize {
+fn count(items: &[u64]) -> usize {
+    // counted
```
Keep u32 here.
````

The first line names the task (when the diff belongs to one), the file and
the lines (new line numbers, or `old N` when only removed lines are
quoted). A text selection inside a line adds a `Selected text:` line. The
lead's playbook says to make a follow-up task, or retry the task, that
fixes exactly what is quoted.

`jonggrang link send lead …` reaches the team's lead even when the lead has
another name.

## Git

![In the jonggrang workspace, a click on the git tab shows the status and the diff; a stages all changes, c opens the commit box, the message is typed and committed with Ctrl+S, and P pushes to origin](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/files-and-git/git.gif)

The `git` tab in the workspace: `a` stages everything, `c` commits, `P`
pushes.

```bash
jonggrang git                   # lazygit-style; a git tab in the session
jonggrang git --here            # this terminal, even inside the session
```

This is the one view that writes. It stages files, hunks and lines, and it
commits, switches branches, stashes, pushes, pulls and fetches. Destructive
actions ask first. The footer lists the keys of the focused panel. In the
commit box, `Ctrl+S` commits.

Agents do not commit here. `task done` commits their leased paths.

## The candi CLI

`jonggrang runtime <args>` runs the candi CLI, for example
`jonggrang runtime session list` or `jonggrang runtime server stop`.
