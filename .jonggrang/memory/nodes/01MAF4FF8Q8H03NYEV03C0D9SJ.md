---
id: 01MAF4FF8Q8H03NYEV03C0D9SJ
kind: convention
title: Per-round orchestrator features hook in via autoscale::tick / reviewflow::tick
about:
- crates/jg-cli/src/autoscale.rs
- crates/jg-cli/src/reviewflow.rs
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a1
  task: scaffold
  branch: master
created: 2026-12-22T15:03:51Z
---

Engine::tick calls reviewflow::tick and then autoscale::tick(p, h, &agents, self), only when candi is reachable and after the deliveries, nudges and titles. They receive every registered agent, kickoff-pending ones included. Keep cross-round state in the module's `State` (eng.autoscale / eng.reviewflow), log with eng.note(..), and remove the #[allow(dead_code)] on that Engine field once it is read.
