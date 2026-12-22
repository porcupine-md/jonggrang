---
id: 01MAF50DK0CB8YMNMMEHY55SDS
kind: convention
title: A queued task with an assignee is reserved for that agent (rejected review)
about:
- crates/jg-core/src/lib.rs
- crates/jg-core/src/review.rs
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a2
  task: review-flow
  branch: master
created: 2026-12-22T15:13:06Z
---

review_reject keeps assignee on the queued task. next_task skips it for other agents (review::reserved_for_other) unless the owner is unregistered or gone. engine::candidate (nudges) does not check this yet. Anything that requeues a task and wants it free must clear assignee (set_status Queued does).
