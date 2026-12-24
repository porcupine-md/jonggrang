---
id: 01MAHDK65B173WM8REXJZTDJZ6
kind: gotcha
title: 'A task''s `profile` must be checked in three places: core next_task, engine::candidate, autoscale::decide'
about:
- crates/jg-core/src/lib.rs
- crates/jg-cli/src/engine.rs
- crates/jg-cli/src/autoscale.rs
links: []
supersedes: []
by:
  agent: a11
  task: agent-model-effort
  branch: master
created: 2026-12-23T12:21:39Z
---

Claim routing (jg-core next_task), the board's nudge candidate (engine::candidate takes the agent's profile) and autoscale demand matching all filter by task.profile. An agent with a profile still takes profile-less tasks. Change one, change all three.
