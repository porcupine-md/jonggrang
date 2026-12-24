---
id: 01MAESDGQF4SRAA79BHZ18HMMD
kind: decision
title: 'Project memory: append-only files per branch'
about:
- crates/jg-core/src/memory.rs
- crates/jg-cli/src/memory.rs
- crates/jg-cli/src/setup.rs
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:32Z
---

Memory nodes are .jonggrang/memory/nodes/<ULID>.md (YAML frontmatter + body), committed with the code so each branch carries its own memory; heads/forks are computed and `memory doctor` reports forks. The FTS5 index lives in state.db. .gitignore keeps /.jonggrang/* out except !/.jonggrang/memory/. Agents add memory only via mem_add or task_done learnings.
