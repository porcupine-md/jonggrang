---
id: 01MB6D2MXEVNGV06ZJ1R81ZWDG
kind: fact
title: 'Full e2e suite at op-desktop-e2e-3: 50 scenarios, ~10 min; native-client-api ~12 s'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a97
  task: op-desktop-e2e-3
  branch: master
created: 2026-12-31T15:56:40Z
---

2026-12-31 full `jonggrang e2e run`: 48 pass + up-default-session (fixed, green on re-run) + redteam-open XFAIL (known). project-picker (~316 s), local-mcp and operator-mcp (~120 s each) and bot (~95 s) dominate the run time.
