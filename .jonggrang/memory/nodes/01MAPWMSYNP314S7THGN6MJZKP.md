---
id: 01MAPWMSYNP314S7THGN6MJZKP
kind: gotcha
title: 'Mouse drag in a tmux-driven film: SGR press, then motion with button 32, then release'
about:
- scripts/demo/**
- docs/**
links: []
supersedes: []
by:
  agent: a13
  task: anim-files-diff
  branch: master
created: 2026-12-25T15:20:52Z
---

send-keys -l ESC[<0;C;RM, then ESC[<32;C;R2M for each row, then ESC[<0;C;R2m. A drag over jg-view diff line numbers selects whole lines. Find the target with the plain capture ('17  +'). /tmp is shared and has a per-user quota: a quota error kills the capture loop mid-film, so check the last frame time before you publish.
