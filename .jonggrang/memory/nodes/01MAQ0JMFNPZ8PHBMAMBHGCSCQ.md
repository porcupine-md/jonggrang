---
id: 01MAQ0JMFNPZ8PHBMAMBHGCSCQ
kind: gotcha
title: '`jonggrang agent restart <name>` refuses an agent whose pane is alive'
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/watchdog.rs
- docs/**
links: []
supersedes: []
by:
  agent: a12
  task: agent-watchdog
  branch: master
created: 2026-12-25T16:29:36Z
---

restart_one calls ensure_gone. For a live agent use `agent stop` then `agent restart` (stop requeues its task), or `agent restart --all` (keeps tasks, restarts everyone). Do not tell the lead to run a bare `agent restart <name>` for a running agent.
