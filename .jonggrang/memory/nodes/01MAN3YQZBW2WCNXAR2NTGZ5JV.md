---
id: 01MAN3YQZBW2WCNXAR2NTGZ5JV
kind: fact
title: 'To film a shell next to the candi workspace: two tmux panes, stitched per frame, with candi auto_compact = false'
about:
- scripts/demo/**
links: []
supersedes: []
by:
  agent: a13
  task: anim-files-teams
  branch: master
created: 2026-12-24T22:50:09Z
---

tmux capture-pane captures one pane only. Capture pane 0 (shell) and pane 1 (jonggrang attach) and join them with a rule line into one frame for frames2cast.py. Set [ui] auto_compact = false (and sidebar_start_collapsed = true) in $XDG_CONFIG_HOME/candi-dev/config.toml so a 132x32 workspace pane is not compacted.
