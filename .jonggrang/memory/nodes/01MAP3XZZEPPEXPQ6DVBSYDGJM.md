---
id: 01MAP3XZZEPPEXPQ6DVBSYDGJM
kind: gotcha
title: 'Engine nudge tests: candi_with answers agent.get with pane w1:p1 for every target'
about:
- crates/jg-cli/src/engine.rs
- crates/jg-cli/src/fakecandi.rs
links: []
supersedes: []
by:
  agent: a13
  task: nudge-lease-aware
  branch: master
created: 2026-12-25T08:08:59Z
---

For two live agents, start a FakeCandi whose agent.get answers from params.target (see one_ready_task_is_nudged_to_one_idle_worker). Otherwise the second agent never looks idle and the test passes for the wrong reason. Make the nudged pane 'working' to model the real race.
