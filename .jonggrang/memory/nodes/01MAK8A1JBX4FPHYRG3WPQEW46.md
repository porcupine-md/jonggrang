---
id: 01MAK8A1JBX4FPHYRG3WPQEW46
kind: gotcha
title: 'e2e: in a pane, type ${E2E_BIN}, not `jonggrang`: the pane''s login shell may find another installed copy first'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: e2e-v031
  branch: master
created: 2026-12-24T05:27:45Z
---

The sandbox's bin/ is on the runner's PATH, but a candi pane starts a login shell whose PATH can put ~/.local/bin/jonggrang (an older release) first. Pane commands sent with pane.send_input must call "${E2E_BIN}".
