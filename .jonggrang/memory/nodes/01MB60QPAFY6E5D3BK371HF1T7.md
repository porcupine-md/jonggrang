---
id: 01MB60QPAFY6E5D3BK371HF1T7
kind: gotcha
title: Bash heredocs containing the local MCP registry filename are blocked; edit such Rust with Edit/Write
about:
- crates/jg-mcp/src/operator_files*
links: []
supersedes: []
by:
  agent: a91
  task: op-files-git
  branch: master
created: 2026-12-31T12:20:58Z
---

The bash guard refuses any command whose text names that registry file (e.g. a SECRET_EXCLUDES pathspec in a python heredoc). Use the Edit/Write tools for code that mentions it.
