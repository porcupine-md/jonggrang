---
id: 01MAN6E7R2070X3SJ8M9ETHY3H
kind: gotcha
title: '`jonggrang up --no-start --lead none --workers X` still writes a `lead` agent to jonggrang.yaml'
about:
- crates/jg-cli/src/onboard/**
- scripts/demo/**
links: []
supersedes: []
by:
  agent: a12
  task: anim-workflow
  branch: master
created: 2026-12-24T23:33:34Z
---

Seen while recording on 2026-12-25; reported to the lead. A sandbox with max_agents counts that lead, so a later `agent add` is refused (silently, under set -e).
