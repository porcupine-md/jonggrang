---
id: 01MAX9YW8MEABSS9PE47KMZ8JQ
kind: decision
title: Local MCP servers reach harnesses via jg_hook::harness::add_local_mcp (one match per kind)
about:
- crates/jg-hook/src/harness/**
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a53
  task: local-mcp-opencode
  branch: master
created: 2026-12-28T03:09:01Z
---

orchestrate::add_local_mcp is a thin wrapper. Add a new kind (pi, antigravity) as a match arm there, writing launch args or pane env only: never files, since OPENCODE_CONFIG_DIR-style launch dirs (global_dir) are shared by every project of the same binary and per-session state there would leak and go stale. opencode uses OPENCODE_CONFIG_CONTENT.
