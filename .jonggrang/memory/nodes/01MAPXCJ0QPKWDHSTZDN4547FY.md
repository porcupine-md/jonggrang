---
id: 01MAPXCJ0QPKWDHSTZDN4547FY
kind: decision
title: 'Pane copies from apps that grab the mouse: OSC 52 within 5 s after a forwarded left drag becomes that pane''s last_copy'
about:
- candi/src/client/shell/mouse.rs
- candi/src/client/mod.rs
- candi/src/client/shell/state.rs
links: []
supersedes: []
by:
  agent: a12
  task: quote-mouse-agent-panes
  branch: master
created: 2026-12-25T15:33:51Z
---

ServerMessage::Clipboard carries no pane id and the bincode ServerMessage enum is frozen (endpoint generation 1), so the client pairs it: the gesture Up in mouse.rs sets pane_app_drag_end, and client/mod.rs calls shell.note_pane_clipboard_write before the clipboard policy. Shift+left drag forces candi's selection in reporting panes. Alt stays forwarded (pane_mouse_input_keeps_stable_target_and_endpoint_encoding).
