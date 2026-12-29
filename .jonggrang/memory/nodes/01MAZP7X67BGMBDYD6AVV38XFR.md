---
id: 01MAZP7X67BGMBDYD6AVV38XFR
kind: convention
title: 'mcp-proxy pending: record only while up, under the pending lock; reader drains under it'
about:
- crates/jg-cli/src/localmcp/proxy.rs
links: []
supersedes: []
by:
  agent: a56
  task: localmcp-macos-flake
  branch: master
created: 2026-12-29T01:22:08Z
---

Lock order is pending then up, in both handle() and the reader thread. On a failed write, remove from pending: None means the reader already answered, so don't answer offline again (no double answers).
