---
id: 01MAP11WYZH7J5VMBZT88MM1PZ
kind: gotcha
title: download-artifact v8 errors on digest mismatch; release.yml publish relies on it
about:
- .github/workflows/release.yml
- .github/workflows/release-smoke.yml
links: []
supersedes: []
by:
  agent: a11
  task: actions-node24-2
  branch: master
created: 2026-12-25T07:18:41Z
---

v8 defaults digest-mismatch to error, where v4 only warned. A flaky artifact store now fails the Checksums and release job instead of warning. The digest-mismatch input can relax it if needed.
