---
id: 01MAJVW79PB5224DCBN1VA070R
kind: convention
title: 'Centered context menus: ClientContextMenuOverlay::centered() picks targets that render centered and ignore x/y'
about:
- candi/src/client/shell/context_menu.rs
- candi/src/client/shell/overlays.rs
- candi/src/client/shell/sessions.rs
links: []
supersedes: []
by:
  agent: a11
  task: sessions-menu-centered
  branch: master
created: 2026-12-24T01:50:29Z
---

render_context_menu recenters those menus (Sessions, SessionActions) every frame with overlays.rs centered(), which popup() shares. To make another menu a centered dialog, add its target to centered(); don't store a computed position.
