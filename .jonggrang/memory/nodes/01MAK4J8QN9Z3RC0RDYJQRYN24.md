---
id: 01MAK4J8QN9Z3RC0RDYJQRYN24
kind: convention
title: 'Space-menu team actions: JonggrangConfirm + JonggrangPurpose::Preview (dry-run → centered confirm → run)'
about:
- candi/src/client/shell/jonggrang.rs
- candi/src/client/shell/context_menu.rs
- candi/src/client/shell/overlays.rs
- candi/src/api/schema/jonggrang.rs
links: []
supersedes: []
by:
  agent: a12
  task: layout-reset
  branch: master
created: 2026-12-24T04:22:20Z
---

JonggrangConfirm{root,args,title,button}; preview_jonggrang runs `--json <args> --dry-run` and expects {changes, lines}. changes=true opens ConfirmClose with jonggrang_confirm (detail = lines joined by \n, rendered wrapped, popup grows); false shows a notice. Confirm runs args via run_jonggrang_job. Add an allowlist entry for both argv forms in api/schema/jonggrang.rs. Workspace target carries `jonggrang: Option<root>` from workspace_project().
