---
id: 01MATM4WNGFBV1DA69RS5ZKNP7
kind: convention
title: Local MCP ToolFilter passes only single JSON objects; batches and non-JSON are refused/dropped
about:
- crates/jg-cli/src/localmcp/**
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-bridge
  branch: master
created: 2026-12-27T02:09:20Z
---

wire::ToolFilter::request returns Err(error line, id null) for arrays (-32600), non-JSON (-32700) and other non-objects; response() returns None for anything that is not one JSON object. Any pipe using it (proxy, the local bridge) must emit the Err and never forward, and drop the line on None. Reason: a JSON-RPC batch has no top-level method and would slip tools/call past the allowlist.
