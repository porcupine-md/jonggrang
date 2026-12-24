---
id: 01MAETQAAVFN1CZ98R4MA0MJBZ
kind: convention
title: 'Task id columns: style::id_width / id_cell (cap ID_MAX=20, ellipsis)'
about:
- crates/jg-cli/src/style.rs
- crates/jg-cli/src/task.rs
- crates/jg-cli/src/board.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: task-list-columns
  branch: master
created: 2026-12-22T12:13:22Z
---

CLI tables (task list, lease list, status board) size the id column with style::id_width(ids) (longest id, 2..=ID_MAX) and render cells with id_cell(id, w) (trunc + pad). The board TUI clamps to (pane_w/4).clamp(8, ID_MAX) so a 60-col pane still leaves title room (ids cut at 15 there). Reuse these for any new table showing task ids instead of hard-coded pad(id, 4).
