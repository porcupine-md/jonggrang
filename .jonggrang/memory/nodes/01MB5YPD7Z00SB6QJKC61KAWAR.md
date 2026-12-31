---
id: 01MB5YPD7Z00SB6QJKC61KAWAR
kind: module
title: 'candi pane.subscribe: snapshot + raw-output tap, wire for the tunnel pane stream (t23)'
about:
- candi/src/pane/**
- candi/src/api/**
- crates/jg-tunnel/src/**
- crates/jonggrang-sdk/**
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a90
  task: op-pane-stream
  branch: master
created: 2026-12-31T11:45:19Z
---

Reply result.subscribe {pane_id, workspace_id, tab_id, cols, rows, alternate_screen, cursor?{x,y,visible,shape}, scrollback, screen, title?} then JSON lines {event:data,b64}|{event:resize,cols,rows}|{event:lagged}|{event:exit}. Taps: candi/src/pane/tap.rs, fed in pane/terminal.rs write_pty_bytes_with_ordered_responses + GhosttyPaneTerminal::resize (only on real size change). Socket loop: api/server.rs stream_pane. Documented in docs/agent-control.md.
