---
id: 01MAF4ZYXQR9N63705W10EFA7Y
kind: decision
title: Post-tool MEMORY GUARD clears new nodes that jonggrang announced in a memory.added event
about:
- crates/jg-hook/src/decide.rs
- crates/jg-hook/src/bashwatch.rs
- crates/jg-core/src/lib.rs
links: []
supersedes: []
by:
  agent: a4
  task: t6
  branch: master
created: 2026-12-22T15:12:51Z
---

decide.rs memory_blame: memory changes seen after a Bash command are blamed unless the command has no write-shaped memory token (bashwatch::memory_write) AND the change is a newly added .jonggrang/memory/nodes/<id>.md whose id appears in a memory.added event (data.ids). Directories still on disk that contain such nodes are cleared too. Modified or removed nodes are always blamed, because jonggrang never rewrites or deletes nodes. If mem_add ever stops emitting memory.added with ids, concurrent task_done writes get blamed again.
