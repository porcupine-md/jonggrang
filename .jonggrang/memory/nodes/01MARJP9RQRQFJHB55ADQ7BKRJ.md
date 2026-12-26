---
id: 01MARJP9RQRQFJHB55ADQ7BKRJ
kind: convention
title: engine::candidate must match next_task's claim rules, including reservations for gone agents
about:
- crates/jg-cli/src/engine.rs
- crates/jg-core/src/lib.rs
- crates/jg-core/src/review.rs
links: []
supersedes: []
by:
  agent: a29
  task: nudge-ready-no-lead
  branch: master
created: 2026-12-26T07:05:25Z
---

A queued task with assignee = another agent is reserved only while that agent is registered and not 'gone' (jg_core review::reserved_for_other). candidate() takes the full team (kickoff-pending agents included, not the 'settled' list) to check that. Any new claim rule in next_task needs the same change in candidate(), or tasks sit ready with nobody nudged.
