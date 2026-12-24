---
id: 01MAK8MZV31YG9XXEYPHKD6M3X
kind: convention
title: 'Releases: bump Cargo.toml + Cargo.lock, add a CHANGELOG.md entry (Keep a Changelog) with its compare link, then tag'
about:
- CHANGELOG.md
- docs/release.md
- Cargo.toml
links: []
supersedes: []
by:
  agent: a11
  task: release-0-31
  branch: master
created: 2026-12-24T05:33:44Z
---

CHANGELOG.md at the root lists user-facing changes per version, built from git log vPREV..HEAD. Check each commit's What: line, not the title alone (the tab-switch keys were renamed mid-task from ctrl to alt). The tag annotation reuses the entry.
