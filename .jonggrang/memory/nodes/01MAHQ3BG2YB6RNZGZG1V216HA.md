---
id: 01MAHQ3BG2YB6RNZGZG1V216HA
kind: convention
title: Board auto-restarts only agents holding no task with a ready pane; the lead is never restarted, only told
about:
- crates/jg-cli/src/restale.rs
- crates/jg-cli/src/team.rs
links: []
supersedes: []
by:
  agent: a11
  task: agents-auto-restart-stale
  branch: master
created: 2026-12-23T15:07:46Z
---

agent stop requeues a held task, so a busy stale agent is deferred until current_task is None (task done/approval/review). Team key auto_restart_stale: false turns it off. Test via restale::tick_with with a fake Restarter.
