---
id: 01MAGJPJ832EQVNN92VBJBNSDZ
kind: decision
title: MCP server detects a reinstalled jonggrang binary (stale.rs) and refuses task_done
about:
- crates/jg-mcp/**
links: []
supersedes: []
by:
  agent: a6
  task: stale-binary
  branch: master
created: 2026-12-23T04:31:38Z
---

Server.watch (ExeWatch) is created in serve_live; tests use serve_watched with ExeWatch::at(path, Duration::ZERO) to inject a fake exe path. Stale servers prefix STALE_WARNING to every result, refuse task_done unless allow_stale: true, and tell the lead once. Use stale::live_exe for any current_exe() use: after a reinstall Linux returns '<path> (deleted)'.
