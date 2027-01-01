---
id: 01MB9RHQSCHAWFK6H4KA9HDD82
kind: decision
title: Operator pane `name` = candi pane label set via pane.rename right after tab.create/pane.split
about:
- crates/jg-mcp/src/operator_candi.rs
- crates/jg-mcp/src/operator_tty.rs
links: []
supersedes: []
by:
  agent: a118
  task: op-names-pending-codes
  branch: master
created: 2027-01-01T23:14:52Z
---

tab_create, pane_split and pane_open_shell take `name`: operator_candi::name_new_pane calls pane.rename with {pane_id, label}. pane_list's `name` is candi's `label` (null without one), and `title` prefers it (pane_title: label > title > terminal_title_stripped). There is no candi create-time title param; an older candi gives unsupported: after the pane is open.
