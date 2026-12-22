---
id: 01MAF54CYSMFQJYJRZTQDHJ25J
kind: decision
title: Handoff keeps lease rows and the note; next_task must not wipe either
about:
- crates/jg-core/src/handoff.rs
- crates/jg-core/src/lib.rs
links: []
supersedes: []
by:
  agent: a3
  task: task-handoff
  branch: master
created: 2026-12-22T15:15:17Z
---

task_handoff sets the task queued without deleting leases or bases, and stores the note on tasks.note. A named recipient is the queued assignee (same reservation as a rejected review: review::reserved_for_other). next_task preserves t.note, ignores lease rows whose task_id is the task being claimed (handoff::claim_blocked), rebinds holder via handoff::tx_rebind_leases, and sorts assignee==me first. Do not revert those four lines.
