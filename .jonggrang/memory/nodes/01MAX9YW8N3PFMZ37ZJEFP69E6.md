---
id: 01MAX9YW8N3PFMZ37ZJEFP69E6
kind: gotcha
title: opencode names MCP tools <server>_<tool> and renames chars outside [A-Za-z0-9_-] to _
about:
- crates/jg-hook/src/localmcp.rs
- crates/jg-hook/src/decide.rs
links: []
supersedes: []
by:
  agent: a53
  task: local-mcp-opencode
  branch: master
created: 2026-12-28T03:09:01Z
---

localmcp::parse_tool accepts local-<name>_<tool> (single _ only without the mcp__ prefix; first separator leaving a valid [a-z0-9-] server name wins) and check() matches allowlist entries after that renaming. opencode hook payloads carry tool args under `input`, not tool_input/arguments.
