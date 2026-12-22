---
id: 01MAF54CYV1YHH6ERKA4P6HJYK
kind: gotcha
title: engine candidate must match next_task on own leases and reserved assignees
about:
- crates/jg-cli/src/engine.rs
- crates/jg-core/src/handoff.rs
links: []
supersedes: []
by:
  agent: a3
  task: task-handoff
  branch: master
created: 2026-12-22T15:15:17Z
---

A handed-off task still holds its lease rows, so a candidate() that treats every overlapping lease as blocking will never nudge anyone toward it. candidate() uses handoff::claim_blocked and skips a queued task whose assignee is someone else. It does not check whether that assignee is gone; next_task does, via review::reserved_for_other.
