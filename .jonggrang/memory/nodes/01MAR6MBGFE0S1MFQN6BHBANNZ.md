---
id: 01MAR6MBGFE0S1MFQN6BHBANNZ
kind: convention
title: 'Board colours: tui::theme roles (ratatui) and style.rs role painters (ANSI); plain hue helpers only for unthemed output'
about:
- crates/jg-cli/src/style.rs
- crates/jg-cli/src/board.rs
- crates/jg-cli/src/tui.rs
- crates/jg-cli/src/tui/**
links: []
supersedes: []
by:
  agent: a2
  task: theme-board
  branch: feat/theme-palette
created: 2026-12-26T03:34:38Z
---

style::{ok, info, warn, error, review, accent, accent2, muted} paint from palette::active() via style::sgr (Indexed <8 -> 30+n, <16 -> 90+n-8, else 38;5;n; Rgb 38;2). muted is plain SGR 2 on the terminal theme. status_color, agent_status, meter and badge are themed for every command. Mapping: done ok, running/claimed info, waiting warn, review/blocked error, approval review, names accent2, ready accent.
