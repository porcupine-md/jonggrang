---
id: 01MAN51KRP2RT4G1GB2JANNZG2
kind: fact
title: Drive candi in a tmux-filmed demo with SGR mouse escapes sent by tmux send-keys -l
about:
- scripts/demo/**
- docs/**
links: []
supersedes: []
by:
  agent: a13
  task: anim-files-teams-candi
  branch: master
created: 2026-12-24T23:09:12Z
---

`tmux send-keys -t demo -l $'\e[<2;COL;ROWM'` then the same ending in `m` is a right-click (button 0 = left), 1-based cells. candi gets it through `jonggrang attach`. To find targets, grep the plain capture for the label (menu items, the '↵ apply' / '↵ restart' / '↵ confirm' buttons, tab names) and click its column/row. The files/git header tabs (1 Files, 2 Changes) do not take clicks: use the keys.
