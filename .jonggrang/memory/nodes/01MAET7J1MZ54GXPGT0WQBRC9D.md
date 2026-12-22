---
id: 01MAET7J1MZ54GXPGT0WQBRC9D
kind: convention
title: Lease extend conflict includes the task_wait hint
about:
- crates/jg-hook/src/decide.rs
- crates/jg-hook/tests/fakes/mod.rs
links: []
supersedes: []
by:
  agent: worker-2
  task: memory-bash-guard
  branch: master
created: 2026-12-22T12:04:46Z
---

extend_lease's Conflict text is `glob overlaps other leased by task <id> (holder)`. The path-level lease guard parses that id and appends the same wait hint as a direct lease block (Pi: jg_task_wait). The fake ledger must keep the `leased by task t9` phrase or the hint is omitted.
