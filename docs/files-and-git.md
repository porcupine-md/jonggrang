# Files and git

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
