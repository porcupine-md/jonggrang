---
id: 01MAGM315TQ4BFADPCANFA127W
kind: convention
title: Board progress label comes only from board::progress_text; progress_bar draws cells only
about:
- crates/jg-cli/src/board.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a6
  task: status-header-dup
  branch: master
created: 2026-12-23T04:55:55Z
---

Both `jonggrang status` (board::progress_line) and the TUI header take the 'N/M (K cancelled)' label from progress_text. Don't add a count inside a bar helper, or the label prints twice (the status-header-dup bug).
