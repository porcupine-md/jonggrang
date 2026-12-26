---
id: 01MAR7EFVYJZT72R3YF9P4X0RZ
kind: fact
title: 'Screenshots without a live session: dump the TestBackend buffer as SGR text, draw it with Pillow'
about:
- .jonggrang/shots/**
- crates/jg-view/src/theme.rs
links: []
supersedes: []
by:
  agent: a3
  task: theme-shots
  branch: feat/theme-palette
created: 2026-12-26T03:48:54Z
---

Add a #[test] that draws the board (tui.rs data() fixture) or viewer (jg-view fixture/task_fixture) into TestBackend, writes cells as SGR per cell, then render cell-by-cell with Pillow + DejaVu Sans Mono (draw box-drawing chars as lines; fall back to DejaVuSerif for ⤷). Set JONGGRANG_THEME per run; jg-view's theme::t() forces terminal under cfg(test), so that override must be switched off for themed shots.
