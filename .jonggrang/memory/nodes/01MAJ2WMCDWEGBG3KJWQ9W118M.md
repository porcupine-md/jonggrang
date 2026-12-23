---
id: 01MAJ2WMCDWEGBG3KJWQ9W118M
kind: decision
title: '`jonggrang e2e review tN` builds the task''s commit from git archive in target/e2e-lane and acts on the ledger itself'
about:
- crates/jg-cli/src/e2elane.rs
- crates/jg-cli/src/e2e.rs
links: []
supersedes: []
by:
  agent: a11
  task: e2e-review-lane
  branch: master
created: 2026-12-23T18:33:48Z
---

Like `security gate`, the command approves/rejects the e2e lane (reviewer never calls review_approve). verdict(): any FAIL rejects; PASS/SKIP/XFAIL-only or no covering scenario approves with a note. Runner output without `scenarios` is an error (no verdict). --here uses the current binary and ./e2e; --results FILE decides from saved JSON (used by tests/e2e_lane.rs).
