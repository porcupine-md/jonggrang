---
id: 01MB4S52M441K8TMCKZCVV4ERK
kind: gotcha
title: Adding a global menu item can push 'detach' off the mobile switcher in tests/mobile.rs
about:
- candi/src/client/shell/global_menu.rs
- candi/src/client/shell/tests/mobile.rs
links: []
supersedes: []
by:
  agent: a72
  task: t20-2
  branch: master
created: 2026-12-31T00:49:13Z
---

mobile.rs lists every global_menu_items entry; mobile_header_and_switcher_render_released_sections_and_stable_targets composes a fixed-height screen and asserts 'detach' is visible. Grow its compose height when the menu grows.
