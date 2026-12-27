---
id: 01MATPMNMK2E127WZ8AFX75NAA
kind: convention
title: No secret on any ssh/curl argv for local MCP
about:
- crates/jg-cli/src/remote/**
- crates/jg-cli/src/localmcp/bridge.rs
links: []
supersedes: []
by:
  agent: a42
  task: t15-2
  branch: master
created: 2026-12-27T02:52:54Z
---

Token goes on stdin to mcp-forward register; http url+headers go in a 0600 curl -K config (curl_config rejects CR/LF/NUL). Test ssh_argv_carries_no_secret guards the ssh side; keep it passing when adding options.
