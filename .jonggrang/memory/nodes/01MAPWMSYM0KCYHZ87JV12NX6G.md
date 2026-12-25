---
id: 01MAPWMSYM0KCYHZ87JV12NX6G
kind: gotcha
title: 'Split diff view in the Changes tab needs a ~160-col pane: film it at 166 cols with the candi sidebar collapsed'
about:
- docs/files-and-git.md
- scripts/demo/**
- crates/jg-view/src/draw.rs
links: []
supersedes: []
by:
  agent: a13
  task: anim-files-diff
  branch: master
created: 2026-12-25T15:20:52Z
---

SPLIT_MIN=100 applies to the diff area. The Changes list takes 2/5 of the width (30..60) and the Uncommitted list 1/4 (24..40). At 140 cols with the sidebar, the diff area is ~70 and 's' only flashes 'split view needs 100 columns'. Fix for a film: tmux resize-window -x 166 and click the '«' at the bottom of the candi sidebar.
