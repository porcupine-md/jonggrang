---
id: 01MAF50W8BW6BWAMGRVY8R235W
kind: gotcha
title: SqliteLedger::open creates .jonggrang/state.db wherever it points; jg-mcp fakes have an empty root
about:
- crates/jg-mcp/**
links: []
supersedes: []
by:
  agent: a4
  task: t7
  branch: master
created: 2026-12-22T15:13:21Z
---

jg-mcp's FakeLedger::new() has root "", which resolves to the crate dir when tests run. A tool that opens jg_core::SqliteLedger on srv.ledger.root() must first check that root/.jonggrang is a directory (see tools_lease.rs ledger()); otherwise cargo test leaves crates/jg-mcp/.jonggrang/state.db behind.
