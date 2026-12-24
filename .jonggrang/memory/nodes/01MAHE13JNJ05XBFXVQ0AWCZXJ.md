---
id: 01MAHE13JNJ05XBFXVQ0AWCZXJ
kind: gotcha
title: Space menu items now always end with "Sessions…"; tests that pin exact workspace menu items must include it
about:
- candi/src/client/shell/context_menu.rs
- candi/src/client/shell/global_menu.rs
- candi/src/client/shell/hint_bar.rs
- candi/src/client/shell/tests/**
links: []
supersedes: []
by:
  agent: a6
  task: session-manager-menu
  branch: master
created: 2026-12-23T12:29:15Z
---

ClientContextMenuOverlay::items() appends Sessions… (Action::OpenSessions) to every Workspace target after target_items(). The sidebar launcher (global_menu_items) gained "sessions…" before "detach", so the detach index there is now 4. Hint bar: `S sessions` has priority 16 so it drops before `x detach` on narrow bars.
