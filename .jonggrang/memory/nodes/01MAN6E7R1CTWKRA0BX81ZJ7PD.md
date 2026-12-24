---
id: 01MAN6E7R1CTWKRA0BX81ZJ7PD
kind: gotcha
title: A real claude worker never triggers LEASE GUARD on its own; it runs `jonggrang lease list` first and waits or asks
about:
- scripts/demo/**
- docs/guards.md
links: []
supersedes: []
by:
  agent: a12
  task: anim-workflow
  branch: master
created: 2026-12-24T23:33:34Z
---

To film the lease hook blocking an edit, the user must ask the worker directly: click its candi pane (SGR mouse `\e[<0;X;YM` then `m` via tmux send-keys -l) and type the edit request. Keep the holder's task alive with a slow gate (e.g. `sleep 45; ...`) so the lease is still held.
