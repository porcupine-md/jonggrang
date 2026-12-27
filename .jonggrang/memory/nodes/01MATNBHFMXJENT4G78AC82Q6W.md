---
id: 01MATNBHFMXJENT4G78AC82Q6W
kind: module
title: 'candi "MCP servers…" dialog: local_mcp.rs runs the local `jonggrang machine mcp --json` in threads'
about:
- candi/src/client/shell/local_mcp.rs
- candi/src/client/shell/local_mcp/**
- crates/jg-cli/src/localmcp.rs
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-menu
  branch: master
created: 2026-12-27T02:30:27Z
---

LocalMcpOverlay (declared via #[path] in overlay_input.rs) queues CLI calls, polls them from tick_jonggrang (tick_local_mcp), and after every change re-reads `list`. Program = $CANDI_LOCAL_JONGGRANG or current_exe. Status = McpScope::allows(machine label from EndpointCatalog target match, remote session from REMOTE_PREFERENCES_ENV_VAR). Tests use a fake jonggrang sh script logging argv (local_mcp/tests.rs).
