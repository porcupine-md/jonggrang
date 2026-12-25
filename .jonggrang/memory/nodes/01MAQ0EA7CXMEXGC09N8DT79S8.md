---
id: 01MAQ0EA7CXMEXGC09N8DT79S8
kind: gotcha
title: 'lease_release is refused once your task touched the file: apply others'' small edits yourself'
about:
- crates/jg-cli/src/task.rs
- crates/jg-cli/src/tui.rs
- crates/jg-cli/src/main.rs
- docs/commands.md
links: []
supersedes: []
by:
  agent: a6
  task: task-revert
  branch: master
created: 2026-12-25T16:27:14Z
---

Hot files (task.rs, tui.rs, main.rs, docs/commands.md) get many requests. After the first edit you cannot release; ask requesters for exact snippets with anchors and apply them, or finish task_done fast.
