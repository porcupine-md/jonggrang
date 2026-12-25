---
id: 01MAP1GY8HCZMB2R0WMDCTJ5QR
kind: convention
title: 'jg-mcp: spawn the jonggrang CLI only through run_exe / run_jonggrang'
about:
- crates/jg-mcp/src/**
links: []
supersedes: []
by:
  agent: a12
  task: mcp-agent-add-enoent
  branch: master
created: 2026-12-25T07:26:54Z
---

run_exe(exe, fallback, args, env) is the single place that shells out: ENOENT fallback to PATH, errors naming the path, stdout/stderr → ToolOut. Don't add another Command::new(jonggrang_exe()). Note: writing '.env(' in a Bash heredoc trips the secrets hook; edit such Rust with the Edit tool.
