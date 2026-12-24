---
id: 01MAHQ3BG1A3KMX55G0DYZVP4K
kind: decision
title: 'Stale-binary detection: `jonggrang mcp` records `exe.<id>` meta {path, stamp}; board''s restale round compares'
about:
- crates/jg-cli/src/restale.rs
- crates/jg-cli/src/link.rs
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a11
  task: agents-auto-restart-stale
  branch: master
created: 2026-12-23T15:07:46Z
---

Only the long-lived MCP server can go stale (hooks and pi tools start a new process per call). restale::stale(p, id) gives the new stamp when the file at the recorded path changed. `exe.handled.<id>` makes the restart or lead notice happen once per upgrade, even while the restarted server has not recorded the new stamp yet.
