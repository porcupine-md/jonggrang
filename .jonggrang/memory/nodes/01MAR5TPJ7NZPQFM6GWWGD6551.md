---
id: 01MAR5TPJ7NZPQFM6GWWGD6551
kind: gotcha
title: jg-cli test board_reexec (tui_board_reexecs_after_a_rename_install) times out under heavy load
about:
- crates/jg-cli/tests/board_reexec.rs
links: []
supersedes: []
by:
  agent: a1
  task: theme-palette
  branch: feat/theme-palette
created: 2026-12-26T03:20:37Z
---

It waits 90s for the first watch round and failed once while a full workspace build/test was running, then passed alone in 12s. Rerun it before suspecting your change.
