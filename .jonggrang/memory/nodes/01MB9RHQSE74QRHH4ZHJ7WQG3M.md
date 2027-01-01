---
id: 01MB9RHQSE74QRHH4ZHJ7WQG3M
kind: gotcha
title: 'Rust SDK structs in api/mod.rs must keep a #[serde(flatten)] extra map'
about:
- crates/jonggrang-sdk/src/api/mod.rs
- crates/jonggrang-sdk/tests/api_coverage.rs
links: []
supersedes: []
by:
  agent: a118
  task: op-names-pending-codes
  branch: master
created: 2027-01-01T23:14:52Z
---

Hand-written typed results (AgentSummary, NeedsInput, PromptOption ...) keep unknown host fields in `extra` for forward-compat. A struct without one silently drops newer fields (NeedsInput lost `pending` in 0.53.1). api_coverage.rs checks that the spec example leaves NeedsInput.extra empty, so add a typed field when the spec grows one.
