---
id: 01MAPPV72NHZJS92H3GNQWRY8Y
kind: gotcha
title: 'candi selections disappear before menus and keys: use ClientShellState.last_copy'
about:
- candi/src/client/shell/**
- candi/src/selection.rs
links: []
supersedes: []
by:
  agent: a6
  task: quote-to-lead
  branch: master
created: 2026-12-25T13:39:31Z
---

copy_on_select (default on) copies and clears the selection on release, and any key press clears it before bindings run. The SelectionCopy answer now stores (pane_id, text) in last_copy; 'Send to lead…' and prefix+y use it, and a live selection (copy_on_select off) is read first with PendingEndpointKind::SelectionToLead.
