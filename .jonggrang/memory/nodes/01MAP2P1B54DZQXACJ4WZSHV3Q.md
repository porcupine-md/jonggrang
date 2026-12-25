---
id: 01MAP2P1B54DZQXACJ4WZSHV3Q
kind: decision
title: Ledger::record_usage is a compare-and-set on the usage cursor
about:
- crates/jg-core/src/usage.rs
- crates/jg-hook/src/decide.rs
- crates/jg-proto/src/lib.rs
links: []
supersedes: []
by:
  agent: a12
  task: cost-summary
  branch: master
created: 2026-12-25T07:47:10Z
---

Pass the cursor string usage_cursor returned (None before the first read) as `expected`. Inside the write tx, jg-core re-reads it and adds the delta only if it is unchanged, else returns Ok(false). This is required because parallel hooks of one agent read the same transcript lines.
