---
id: 01MAJZZ1TDSVY4QZV819Q07MYT
kind: fact
title: Root CI skips cargo fmt --check because the root workspace is not rustfmt-clean (candi is, and is checked)
about:
- .github/workflows/ci.yml
links: []
supersedes: []
by:
  agent: a13
  task: release-workflow
  branch: master
created: 2026-12-24T03:01:56Z
---

Add `cargo fmt --all --check` to .github/workflows/ci.yml once the root tree passes it.
