---
id: 01MAJWJWVVAQEEMW8XJXAXPRZE
kind: convention
title: Sessions dialog chrome (header/detail/hint) is drawn by render_sessions_menu, not as menu items
about:
- candi/src/client/shell/overlays.rs
- candi/src/client/shell/sessions.rs
links: []
supersedes: []
by:
  agent: a11
  task: sessions-menu-table
  branch: master
created: 2026-12-24T02:02:52Z
---

Only session, fold, loading and error rows are ClientContextMenuItems and hit rows. The header, separator, detail line (session_detail) and HINT are drawn around them in overlays.rs, which keeps j/k, hover and clicks off them without special cases.
