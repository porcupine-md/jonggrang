---
id: 01MB0RMADPRQZFWWBQNJETGZ0R
kind: gotcha
title: architecture.svg hard-codes the operator tool count (53); update it when operator.tools changes
about:
- docs/img/architecture.svg
- docs/api/**
- crates/jg-cli/src/mcpspec.rs
links: []
supersedes: []
by:
  agent: a63
  task: arch-svg-embedded
  branch: master
created: 2026-12-29T11:23:07Z
---

docs/img/architecture.svg operator box says 'JSON-RPC, 53 tools', taken from len(operator.tools) in docs/api/jonggrang-api.json. Nothing regenerates it; bump by hand and rebuild jonggrang.dev.
