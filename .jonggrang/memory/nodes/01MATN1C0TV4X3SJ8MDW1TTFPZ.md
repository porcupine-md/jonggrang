---
id: 01MATN1C0TV4X3SJ8MDW1TTFPZ
kind: gotcha
title: Hook session for local MCP = .jonggrang/runtime.json session, else "default"
about:
- crates/jg-hook/src/localmcp.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a43
  task: local-mcp-guard
  branch: master
created: 2026-12-27T02:24:53Z
---

jg-hook localmcp::session_of mirrors orchestrate's recorded_session().flatten().unwrap_or("default"). If agent launch ever picks the session differently, update both or the hook will deny every local call as unregistered.
