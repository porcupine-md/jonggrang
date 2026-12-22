---
id: 01MAF4FF8NCM5VD44JN6TJQZDD
kind: convention
title: Feature tables go in the module's migrate(), not in lib.rs SCHEMA
about:
- crates/jg-core/src/agents.rs
- crates/jg-core/src/review.rs
- crates/jg-core/src/handoff.rs
- crates/jg-core/src/leasereq.rs
- crates/jg-core/src/lib.rs
links: []
supersedes: []
by:
  agent: a1
  task: scaffold
  branch: master
created: 2026-12-22T15:03:51Z
---

SqliteLedger::open calls agents::migrate, review::migrate, handoff::migrate and leasereq::migrate (each returns rusqlite::Result<()>) inside the BEGIN IMMEDIATE schema transaction, after the core migrate. They must be idempotent: use CREATE TABLE IF NOT EXISTS, and check pragma_table_info before any ALTER. Put feature code in `impl SqliteLedger` blocks in your module. The ledger helpers (write/read/lock/rel, tx_*, row_*, Ctx, now, to_json) are pub(crate) at the crate root.
