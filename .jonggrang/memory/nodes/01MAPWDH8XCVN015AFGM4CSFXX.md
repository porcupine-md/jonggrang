---
id: 01MAPWDH8XCVN015AFGM4CSFXX
kind: gotcha
title: 'Fake-harness demos: plain `jonggrang up` waits ~90 s+ for agents that never report ready'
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

With `jonggrang e2e fake-agent` as claude, up blocks on readiness. A sandbox wrapper bin/jonggrang that turns `up` into `up --settle-secs 1` keeps the typed command clean. A fresh `up` does not attach: type `jonggrang attach` after it (the picker shows when 2+ sessions run).
