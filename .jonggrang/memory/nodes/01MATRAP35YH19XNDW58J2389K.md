---
id: 01MATRAP35YH19XNDW58J2389K
kind: module
title: 'Local MCP confirm prompt: local_mcp_confirm.rs (declared via #[path] in overlay_input.rs)'
about:
- candi/src/client/shell/local_mcp_confirm.rs
- candi/src/client/shell/state.rs
- candi/src/client/shell/overlay_input.rs
links: []
supersedes: []
by:
  agent: a42
  task: t16
  branch: master
created: 2026-12-27T03:22:24Z
---

ClientShellState.local_mcp_confirm (LocalMcpConfirm) holds the broker link + authoritative queue; tick_local_mcp_confirm (from tick_jonggrang) syncs the overlay ClientShellOverlay::LocalMcpConfirm, which keeps a copy of the queue plus the overlay it covered (restored when empty). Tests use ConfirmLink::fake(writer) + LocalMcpConfirm::with_link.
