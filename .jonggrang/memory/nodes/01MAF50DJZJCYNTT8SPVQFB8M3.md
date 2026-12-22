---
id: 01MAF50DJZJCYNTT8SPVQFB8M3
kind: decision
title: 'Reviewer flow: passed gate -> TaskStatus::Approval while a live reviewer exists; approve -> done, reject -> queued'
about:
- crates/jg-core/src/review.rs
- crates/jg-core/src/lib.rs
- crates/jg-proto/src/lib.rs
- crates/jg-cli/src/reviewflow.rs
links: []
supersedes: []
by:
  agent: a2
  task: review-flow
  branch: master
created: 2026-12-22T15:13:06Z
---

jg_core::review::passed_status decides at finish() time: any agent with role reviewer and status != gone (jg_proto::is_live_reviewer) => approval, else done (unchanged behaviour). Approval is not active (no leases, no current task) and not done (deps and task_wait keep waiting). Claims live in the review_claims table and are ignored once the task leaves approval. Events: task.approval, review.claimed, task.done (with approved_by), task.rejected, review.prompted.
