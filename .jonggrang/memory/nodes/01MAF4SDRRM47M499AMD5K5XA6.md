---
id: 01MAF4SDRRM47M499AMD5K5XA6
kind: decision
title: 'Agent ids are never reused: forget_agent raises meta agent_id_hwm, tx_new_agent_id takes max with it'
about:
- crates/jg-core/src/agents.rs
- crates/jg-core/src/lib.rs
links: []
supersedes: []
by:
  agent: a1
  task: agent-lifecycle
  branch: master
created: 2026-12-22T15:09:17Z
---

Deleting an agents row would otherwise let `max(id)+1` hand a forgotten id to a new agent, and old tasks, events and messages naming it would then point at the newcomer. Any other code that deletes agent rows must raise agents::ID_HWM_META the same way.
