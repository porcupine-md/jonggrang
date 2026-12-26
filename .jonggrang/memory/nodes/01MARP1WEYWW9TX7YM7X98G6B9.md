---
id: 01MARP1WEYWW9TX7YM7X98G6B9
kind: gotcha
title: Binding tables are identified by content (keys::table_name); two identical tables would break rebinding
about:
- crates/jg-view/src/keys.rs
- crates/jg-view/src/gitdraw.rs
- crates/jg-view/src/draw.rs
links: []
supersedes: []
by:
  agent: a30
  task: board-viewer-keys
  branch: master
created: 2026-12-26T08:04:10Z
---

bar()/help() find a table's name by comparing its Bind slice with keys::tables(). A new table must differ from every other and be added to keys::tables() (gitdraw::TABLES is no longer cfg(test)).
