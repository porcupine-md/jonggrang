---
id: 01MAFB7RC3CVJ5AX6CBDJZ83JY
kind: fact
title: A gate failure's output lives only in the task note, not in events
about:
- crates/jg-cli/src/report.rs
- crates/jg-core/src/lib.rs
- crates/jg-core/src/review.rs
links: []
supersedes: []
by:
  agent: a7
  task: session-report
  branch: master
created: 2026-12-22T17:01:58Z
---

finish_with emits task.review {gate: failed} without the output and stores the output as the task's note; the next status change overwrites it. Reports or tools that want failure output must read it while the task is still in review. A task.done with data.approved_by is a reviewer approval, not a gate run (the gate ran at task.approval).
