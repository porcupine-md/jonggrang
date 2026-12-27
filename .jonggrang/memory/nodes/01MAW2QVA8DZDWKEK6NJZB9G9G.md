---
id: 01MAW2QVA8DZDWKEK6NJZB9G9G
kind: convention
title: e2e helper scripts live next to the scenarios and run as python3 $E2E_DIR/<script>
about:
- e2e/**
- crates/jg-cli/src/e2e.rs
links: []
supersedes: []
by:
  agent: a47
  task: operator-e2e
  branch: master
created: 2026-12-27T15:43:36Z
---

The runner exports E2E_DIR, the scenario file's absolute dir. e2e/operator_mcp_client.py is a stdlib stdio MCP client: lines `tool JSON [~ regex]`, @cursor@ substitution, --out DIR for per-call files.
