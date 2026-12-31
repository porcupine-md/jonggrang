---
id: 01MB6H8F8VHD308SEZ61WKAE4T
kind: fact
title: 'peer tunnel ledger test: 20/20 passed at load ~30 on 32 cores, ~2.3 s per run'
about:
- crates/jg-cli/src/tunnel/peer_test.rs
links: []
supersedes: []
by:
  agent: a98
  task: flaky-peer-refusal-order
  branch: master
created: 2026-12-31T17:09:45Z
---

Run on 2027-01-01 after the single-transaction refusal fix: each run 2.23–2.39 s, 47 s for 20 runs, run directly as the test binary (`target/debug/build/jg-cli/*/out/jonggrang-* <name> --exact`). Don't pkill -f a pattern that also appears in your own command line: it kills your shell.
