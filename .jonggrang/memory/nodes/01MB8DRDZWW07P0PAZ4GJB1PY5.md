---
id: 01MB8DRDZWW07P0PAZ4GJB1PY5
kind: fact
title: A gate run is a task.done/approval/review event whose data has gate_run
about:
- crates/jg-core/src/task/meta.rs
- crates/jg-core/src/lib.rs
links: []
supersedes: []
by:
  agent: a108
  task: op-leases-task-detail
  branch: master
created: 2027-01-01T10:47:02Z
---

Only task_done writes gate_run (with commit on pass). Reviewer approvals/rejects emit task.done/task.review without it, so jg_core::task::meta ignores them. team_status files = COUNT(bases) per task (touched list survives done).
