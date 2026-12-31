---
id: 01MB5RMZV14Q6P17HDX016S7EW
kind: fact
title: 'Full e2e run after peers e2e: 48 passed, 0 failed, 1 known failure; total well over 10 min'
about:
- e2e/**
- docs/e2e.md
links: []
supersedes: []
by:
  agent: a85
  task: peer-e2e-docs-3
  branch: master
created: 2026-12-31T09:59:41Z
---

Measured 2026-12-31. Slowest: project-picker ~316 s, local-mcp ~121 s, operator-mcp ~111 s, bot ~96 s. The full run exceeds a 600 s shell timeout: run it in the background. peers-iroh+lite+tasks together ~27 s.
