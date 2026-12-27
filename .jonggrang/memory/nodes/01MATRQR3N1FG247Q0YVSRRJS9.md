---
id: 01MATRQR3N1FG247Q0YVSRRJS9
kind: decision
title: 'Local MCP confirm: allow keys arm 700 ms after a request reaches the front; Esc is instant'
about:
- candi/src/client/shell/local_mcp_confirm.rs
- candi/src/client/shell/overlays.rs
links: []
supersedes: []
by:
  agent: a42
  task: t16
  branch: master
created: 2026-12-27T03:29:32Z
---

LocalMcpConfirm.front holds (id, armed_at); refresh_front(now) runs on every tick and after each answer, so the delay restarts when the next queued request moves up. Allow keys pressed before armed are swallowed (never passed to the pane). Tests use route_local_mcp_confirm_key_at(key, now, ..) to control time; the test helper press() backdates armed_at.
