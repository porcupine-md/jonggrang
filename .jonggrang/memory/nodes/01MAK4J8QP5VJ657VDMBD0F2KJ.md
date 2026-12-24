---
id: 01MAK4J8QP5VJ657VDMBD0F2KJ
kind: gotcha
title: 'ClientConfirmCloseOverlay gained `jonggrang_confirm: Option<Box<…>>`: every struct literal needs it'
about:
- candi/src/client/shell/state.rs
links: []
supersedes: []
by:
  agent: a12
  task: layout-reset
  branch: master
created: 2026-12-24T04:22:20Z
---

Boxed, because clippy flags the ClientShellOverlay variant size otherwise. Construction sites: sessions.rs, context_menu.rs, jonggrang.rs, overlay_input.rs, tests/close_tab.rs, tests/graphics.rs.
