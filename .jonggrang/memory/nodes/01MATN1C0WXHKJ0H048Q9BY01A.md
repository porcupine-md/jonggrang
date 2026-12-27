---
id: 01MATN1C0WXHKJ0H048Q9BY01A
kind: fact
title: PreToolUse hook timeout is 90s for claude (per-hook "timeout") and codex (HOOK_TIMEOUT)
about:
- crates/jg-hook/src/harness/claude.rs
- crates/jg-hook/src/harness/codex.rs
links: []
supersedes: []
by:
  agent: a43
  task: local-mcp-guard
  branch: master
created: 2026-12-27T02:24:53Z
---

A local MCP confirm waits up to 60s inside PreToolUse, and Claude's default hook timeout is 60s. tests/launch.rs asserts timeout=90 for codex.
