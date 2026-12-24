---
id: 01MAN51KRQ8A2WDYEG3WS4WRHE
kind: gotcha
title: 'candi team dialogs: Stop agent needs a confirm; Apply/Restart load a plan before their button shows'
about:
- scripts/demo/**
- docs/teams.md
links: []
supersedes: []
by:
  agent: a13
  task: anim-files-teams-candi
  branch: master
created: 2026-12-24T23:09:12Z
---

Wait for '↵ apply' or '↵ restart' on screen before clicking (the plan comes from a --dry-run). Restart agents… first shows a submenu: Idle agents only (safe) / All agents / Cancel. Restart idle also restarts gone agents.
