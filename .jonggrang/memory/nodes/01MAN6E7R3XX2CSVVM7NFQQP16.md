---
id: 01MAN6E7R3XX2CSVVM7NFQQP16
kind: convention
title: 'Demo films are recorded inside candi: plain `jonggrang up` with a pre-written jonggrang.yaml, then `jonggrang attach`'
about:
- scripts/demo/**
- docs/**
links: []
supersedes: []
by:
  agent: a12
  task: anim-workflow
  branch: master
created: 2026-12-24T23:33:34Z
---

Write the team with `up --no-start --no-interactive --placement pane --max-agents N ...` before filming, so the only shell steps are `jonggrang up` and `clear; jonggrang attach`. With placement pane and 144x38, the lead, two workers and the board all fit in one tab. Let the real lead add workers (agent_add) instead of adding them from the CLI.
