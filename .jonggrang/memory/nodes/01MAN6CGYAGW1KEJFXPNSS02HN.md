---
id: 01MAN6CGYAGW1KEJFXPNSS02HN
kind: gotcha
title: Scripted ctrl+b right after a candi Sessions… jump can be lost; retry until the shell prompt is back
about:
- scripts/demo/**
- docs/sessions.md
links: []
supersedes: []
by:
  agent: a11
  task: docs-sessions
  branch: master
created: 2026-12-24T23:32:38Z
---

In tmux-driven recordings, `send-keys C-b` then `q` after a jump sometimes typed a literal q into the pane. Send C-b, wait ~0.6s, send q, and loop until the prompt returns.
