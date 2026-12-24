---
id: 01MAF37M7X5VMPEG1M0X110N9N
kind: gotcha
title: 'Don''t check a live agent''s inbox in e2e tests: the board consumes it'
about:
- .jonggrang/smoke.sh
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: worker-1
  task: t5
  branch: master
created: 2026-12-22T14:42:05Z
---

In a running team the board and hooks deliver and mark read a live agent's messages within seconds, so `link inbox --agent lead` in smoke.sh raced and came back empty. Check the messages table read-only (sqlite ?mode=ro) or events instead.
