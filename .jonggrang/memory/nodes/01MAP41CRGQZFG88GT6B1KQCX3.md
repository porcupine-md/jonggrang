---
id: 01MAP41CRGQZFG88GT6B1KQCX3
kind: convention
title: jg-cli integration tests may plant ledger rows with rusqlite (dev-dep) to fake states no CLI can reach
about:
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: a11
  task: lease-release-cli
  branch: master
created: 2026-12-25T08:10:51Z
---

Open root/.jonggrang/state.db with rusqlite::Connection and UPDATE/INSERT directly, for example a done task that still holds leases. See strand() in tests/lease_release_cli.rs. Use it only for states that normal flows cannot produce.
