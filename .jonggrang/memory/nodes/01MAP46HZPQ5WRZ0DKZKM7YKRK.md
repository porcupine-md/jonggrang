---
id: 01MAP46HZPQ5WRZ0DKZKM7YKRK
kind: gotcha
title: e2e run pins the binary in .jg-e2e-bin-<pid>/; before that, rebuilds caused sandbox board re-exec loops
about:
- crates/jg-cli/src/e2e.rs
- docs/e2e.md
links: []
supersedes: []
by:
  agent: a12
  task: e2e-real-claude
  branch: master
created: 2026-12-25T08:13:40Z
---

Sandboxes used target/debug/jonggrang directly. A cargo build by another agent mid-run made each sandbox board see an upgrade, re-exec repeatedly and message the lead. Pinned in e2e.rs (struct Pinned). It is safe to cargo build while an e2e run is going.
