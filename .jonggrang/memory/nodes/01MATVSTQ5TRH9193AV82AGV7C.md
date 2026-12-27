---
id: 01MATVSTQ5TRH9193AV82AGV7C
kind: gotcha
title: mcp-proxy names the caller from the ledger only when it finds the project (JG_ROOT or a .jonggrang marker above cwd)
about:
- crates/jg-cli/src/localmcp/**
- e2e/35-local-mcp.yaml
links: []
supersedes: []
by:
  agent: a42
  task: confirm-agent-name
  branch: master
created: 2026-12-27T04:23:06Z
---

reported_caller() in localmcp/proxy.rs: without JG_ROOT and outside a project the confirm prompt shows the raw id (a2). Agents launched by the board have JG_ROOT set. caller_in() checks .jonggrang/ exists before SqliteLedger::open, because open() creates the directory.
