---
id: 01MARP8D82NK3NHREDXH2J5SX1
kind: gotcha
title: 'Board-driven restarts must not broadcast: unread ''left''/''is back'' mail refuses every other agent''s task_done'
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/watchdog/**
- crates/jg-cli/src/restale.rs
links: []
supersedes: []
by:
  agent: a34
  task: fresh-after-task
  branch: master
created: 2026-12-26T08:07:44Z
---

agentcmd::stop_agent and restart_one call announce(). An automatic restart (like fresh-after-task) that went through `agent stop` + `agent restart` broke tests/barrier.rs. Use agentcmd::restart_quiet(p, id), which closes the pane, relaunches and re-hides without announcing.
