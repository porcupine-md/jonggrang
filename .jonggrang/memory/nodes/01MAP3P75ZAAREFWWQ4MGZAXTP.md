---
id: 01MAP3P75ZAAREFWWQ4MGZAXTP
kind: gotcha
title: Integration tests can fake an agent ancestor with `sh -c '…; true'`
about:
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: a6
  task: cli-lead-only
  branch: master
created: 2026-12-25T08:04:44Z
---

ancestor_context only matches an ancestor whose JG_ROOT equals the project root, so tests in a temp project are not affected by the real agent running cargo test. To test the ancestor rule, run the binary under `sh -c "JG_AGENT=x BIN …; true"` with the outer JG_AGENT and JG_ROOT set on sh. The trailing `; true` stops sh from exec'ing into the binary, so sh stays the parent. See crates/jg-cli/tests/cli_lead_only.rs.
