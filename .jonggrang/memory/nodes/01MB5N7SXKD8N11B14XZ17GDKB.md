---
id: 01MB5N7SXKD8N11B14XZ17GDKB
kind: decision
title: Peer proxy tasks (`id@peer`) live in peer_tasks, never in the tasks table
about:
- crates/jg-core/src/peertask*
- crates/jg-mcp/src/tools_peer.rs
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a81
  task: peer-tasks-2
  branch: master
created: 2026-12-31T09:00:03Z
---

PeerTask::as_task() makes a Task view for task_get/task_wait/wake; ledger.get_task("x@peer") errors by design. Use peer_task_get / peer_proxy_tasks. Offers received are dir='in' rows until `peer accept` adds a real local task (id, or id-<peer> when taken).
