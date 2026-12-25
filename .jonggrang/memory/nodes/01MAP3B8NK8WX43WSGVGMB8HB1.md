---
id: 01MAP3B8NK8WX43WSGVGMB8HB1
kind: gotcha
title: 'The board captures the mouse, so candi sends it wheel events as mouse reports, not Up/Down keys: handle them in tui.rs'
about:
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a12
  task: board-newest-scroll
  branch: master
created: 2026-12-25T07:58:45Z
---

candi pane.rs: wheel routing is MouseReport when the app turned on mouse mode, else AlternateScroll (arrow keys). EnableMouseCapture (for right-click, since 64fadbb0) switched the board to mouse reports. tui::wheel maps ScrollUp/Down to handle_key Up/Down. A new scrollable view needs only Up/Down handling.
