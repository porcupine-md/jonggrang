---
id: 01MAESNFT0Q98S2NRJ1HGN6RFT
kind: fact
title: task list --status omits waiting
about:
- README.md
- crates/jg-cli/src/task.rs
links: []
supersedes: []
by:
  agent: worker-2
  task: readme
  branch: master
created: 2026-12-22T11:54:54Z
---

`jonggrang task list --help` accepts queued|claimed|running|review|blocked|done only. waiting is a real task status (task wait) but is not a --status filter value.
