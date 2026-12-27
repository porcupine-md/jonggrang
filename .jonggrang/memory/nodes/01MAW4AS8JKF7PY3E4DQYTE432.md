---
id: 01MAW4AS8JKF7PY3E4DQYTE432
kind: convention
title: Operator planning tools live in operator_plan.rs and run the CLI with --json; arg-dependent confirm/read-only goes there
about:
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a48
  task: operator-lead-tools-3
  branch: master
created: 2026-12-27T16:11:25Z
---

operator::confirm_reason falls back to operator_plan::confirm_reason(tool, args). gate() calls operator_plan::read_only_refusal for tools listed read-only whose actions are not all reads (branch: list/show only). Add new per-argument rules in those two functions.
