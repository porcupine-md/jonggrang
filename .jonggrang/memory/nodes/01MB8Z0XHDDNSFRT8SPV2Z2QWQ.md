---
id: 01MB8Z0XHDDNSFRT8SPV2Z2QWQ
kind: convention
title: 'Which tasks an agent may claim: one predicate, jg_core::taskpick::claimable_for'
about:
- crates/jg-core/src/lib.rs
- crates/jg-core/src/taskpick.rs
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a115
  task: nudge-lease-waiting
  branch: master
created: 2027-01-01T15:48:46Z
---

task_next (next_task) claims the first entry of tx_claimable_for; the board's ready-task nudge offers from SqliteLedger::claimable_for. Add any new claim rule (routing, reservation, lease check) there only, never in engine.rs, or nudges point at tasks task_next refuses.
