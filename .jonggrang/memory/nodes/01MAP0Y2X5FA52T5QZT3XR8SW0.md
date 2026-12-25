---
id: 01MAP0Y2X5FA52T5QZT3XR8SW0
kind: decision
title: macOS arm64 smoke lives in release-smoke.yml, not release.yml
about:
- .github/workflows/release.yml
- .github/workflows/release-smoke.yml
links: []
supersedes: []
by:
  agent: a13
  task: release-polish-2
  branch: master
created: 2026-12-25T07:16:36Z
---

The macos-15 runner queue cancels jobs. Inside release.yml that made published releases red and blocked homebrew-check (it triggers only on a successful Release run). release-smoke.yml runs on workflow_run of Release (artifact via download-artifact run-id, needs actions: read) or by hand for a tag.
