---
id: 01MAF50DK23EE61ZFKZ83BKBTA
kind: fact
title: Adding a TaskStatus variant needs arms in tui.rs task_glyph, board.rs rank, style.rs status_color/status_icon
about:
- crates/jg-proto/src/lib.rs
- crates/jg-cli/src/tui.rs
- crates/jg-cli/src/board.rs
- crates/jg-cli/src/style.rs
- crates/jg-mcp/src/lib.rs
links: []
supersedes: []
by:
  agent: a2
  task: review-flow
  branch: master
created: 2026-12-22T15:13:06Z
---

Those four matches are exhaustive; jg-mcp task_list's status enum schema (lib.rs) still lists only the old statuses, although TaskStatus::parse accepts approval.
