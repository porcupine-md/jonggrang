---
id: 01MAHFBGNC8PQ8Q131CMJQPQ3T
kind: fact
title: 'For the lead: kimi.rs comments about MCP env stripping are outdated after mcp-ancestor-identity'
about:
- crates/jg-hook/src/harness/kimi.rs
links: []
supersedes: []
by:
  agent: a13
  task: mcp-ancestor-identity
  branch: master
created: 2026-12-23T12:52:24Z
---

crates/jg-hook/src/harness/kimi.rs (leased by another task at the time) still describes fastmcp's stripped env as breaking the jonggrang tools; `jonggrang mcp` now resolves the agent from the ancestor kimi process. Update the note when kimi.rs is free.
