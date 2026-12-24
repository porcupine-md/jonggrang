# Files and git

Two views for the project: a read-only file viewer and a git view. Inside
the jonggrang session each opens in its own tab (`files`, `git`). Outside
it, or with `--here`, it runs in the current terminal.

## Files

![In the jonggrang workspace, a click on the files tab opens the viewer; clicks expand todo/ and open store.py with syntax highlighting; a search for "save" highlights its matches; the 2 key shows the Changes tab with the diff](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/files-and-git/files.gif)

The `files` tab in the workspace: a file opened from the tree with mouse
clicks, a search, then the Changes tab.

```bash
jonggrang files                 # tree + viewer at the project root
jonggrang files src/lib.rs:40   # open a file, scrolled to line 40
jonggrang files --diffs         # open on the uncommitted changes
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
| `1` / `2` / `3` | header tabs: Files, Changes, Git |
| `?` / `q` | help / quit |

Code gets syntax highlighting. Markdown opens as a preview.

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
