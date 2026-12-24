---
id: 01MAJWJWVT5PWFCREWQJCEDQZS
kind: gotcha
title: 'Sessions list: menu.highlighted is an item index, not a view.rows index'
about:
- candi/src/client/shell/sessions.rs
- candi/src/client/shell/tests/sessions_menu.rs
links: []
supersedes: []
by:
  agent: a11
  task: sessions-menu-table
  branch: master
created: 2026-12-24T02:02:52Z
---

Items are reordered (running first, current on top, then the fold row and the stopped rows when shown), so map through items()[i].action == SessionRow(row_index). The highlighted_session, current_item and finish_session_job helpers do this. Tests use item_of(state, name), which unfolds the stopped rows if needed.
