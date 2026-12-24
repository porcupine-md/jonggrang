---
id: 01MAET46ZG3R989B0X1VDY51JS
kind: gotcha
title: 'lease_extend doesn''t mark a file touched: a task commit leaves it out unless edited via Edit/Write'
about:
- Cargo.lock
- crates/jg-core/**
links: []
supersedes: []
by:
  agent: worker-1
  task: view-syntax
  branch: master
created: 2026-12-22T12:02:56Z
---

mcp-liveness extended its lease to Cargo.lock after cargo had changed it, and the commit left out the jg-mcp → jg-runtime lock line (view-syntax committed it later). Edit a file through the hooked tools, or make sure its diff shows in `jonggrang diff <task>`, before task_done.
