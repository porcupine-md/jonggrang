---
id: 01MAPNTPE4JPTPWK1JCE7CM5TJ
kind: decision
title: Viewer hint bars are always one row (hints::hint_bar); the board keeps the wrapping hints()
about:
- crates/jg-view/src/hints.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a6
  task: viewer-tabs-hints
  branch: master
created: 2026-12-25T13:21:45Z
---

hint_bar keeps trailing ?, Esc… and q hints and drops the ones just before them until the bar fits. Layouts reserve exactly one row for it (draw::layout, diffview::page_areas). jg-cli tui.rs still uses hints() for the board.
