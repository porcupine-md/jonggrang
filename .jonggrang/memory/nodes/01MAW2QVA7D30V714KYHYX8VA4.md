---
id: 01MAW2QVA7D30V714KYHYX8VA4
kind: gotcha
title: 'e2e: `down` of a session''s last team stops the session; an `up` right after races its shutdown'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a47
  task: operator-e2e
  branch: master
created: 2026-12-27T15:43:36Z
---

workspace.create fails with 'server is shutting down'. Start every team first, then down them all, then wait until `runtime session list --json` shows the session not running (e2e/36).
