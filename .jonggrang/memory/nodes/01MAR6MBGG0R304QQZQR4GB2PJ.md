---
id: 01MAR6MBGG0R304QQZQR4GB2PJ
kind: decision
title: 'Terminal palette: accent2 = magenta, selection = indexed 236 (the old board colours)'
about:
- crates/jg-proto/src/palette.rs
- crates/jg-view/src/theme.rs
links: []
supersedes: []
by:
  agent: a2
  task: theme-board
  branch: feat/theme-palette
created: 2026-12-26T03:34:38Z
---

Palette::terminal() was changed in theme-board so agent names stay magenta and the selected row keeps the old 236 gray. The viewer's terminal branch (jg_view::theme) hardcodes its own pre-theme colours and does not read these two roles.
