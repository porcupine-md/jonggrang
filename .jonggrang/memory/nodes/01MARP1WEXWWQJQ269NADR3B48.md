---
id: 01MARP1WEXWWQJQ269NADR3B48
kind: convention
title: 'New viewer/board key: add it to jg_view::keys VIEWER_ACTIONS/BOARD_ACTIONS and docs/keybindings.md, or tests fail'
about:
- crates/jg-view/src/**
- crates/jg-cli/src/tui.rs
- docs/keybindings.md
links: []
supersedes: []
by:
  agent: a30
  task: board-viewer-keys
  branch: master
created: 2026-12-26T08:04:10Z
---

keystests checks that every key of every non-modal binding table belongs to an action listing that table name (keys::tables() names), that defaults never conflict, and that docs/keybindings.md names every action in backticks. Handlers keep matching default keys; keys::remap_app (App::on_key) and keys::board().remap("board") translate rebinds in front of them.
