---
id: 01MAPWDH8WJN5S7MX1Y5R6K9TN
kind: gotcha
title: '/tmp has a per-user quota: strip the debug jonggrang binary when copying it into a demo sandbox'
about:
- scripts/demo/**
- docs/**
links: []
supersedes: []
by:
  agent: a6
  task: anim-sessions-default
  branch: master
created: 2026-12-25T15:16:54Z
---

tmpfs /tmp is mounted with usrquota and other agents' sandboxes fill it; a 450 MB debug binary copy hit EDQUOT (Errno 122) mid-recording. `strip -o $base/bin/jonggrang target/debug/jonggrang` makes it ~70 MB.
