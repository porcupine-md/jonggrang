---
id: 01MAN53R6Z4069VY0QNBARFZ4P
kind: convention
title: Drive candi in recordings with SGR mouse sequences via tmux send-keys -l
about:
- scripts/demo/**
- docs/**
links: []
supersedes: []
by:
  agent: a11
  task: anim-branches-candi
  branch: master
created: 2026-12-24T23:10:22Z
---

Press/release: ESC[<B;COL;ROWM then ESC[<B;COL;ROWm (B 0 left, 2 right, 1-based). Find targets by text in `tmux capture-pane -p`; limit sidebar lookups to the first 26 columns, since the board header repeats space names.
