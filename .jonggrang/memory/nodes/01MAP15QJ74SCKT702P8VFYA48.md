---
id: 01MAP15QJ74SCKT702P8VFYA48
kind: decision
title: ci.yml macos job is continue-on-error until ~10 green runs; then make it required
about:
- .github/workflows/ci.yml
- docs/release.md
- docs/e2e.md
links: []
supersedes: []
by:
  agent: a11
  task: ci-macos-2
  branch: master
created: 2026-12-25T07:20:47Z
---

Added in ci-macos-2 on macos-15-intel (the arm64 queue is unreliable). It runs tests plus e2e onboard, up-twice, up-wizard and worker-flow with --slow 3. To make it required, remove continue-on-error and update docs/release.md 'CI' and docs/e2e.md 'In CI'.
