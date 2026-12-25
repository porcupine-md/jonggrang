---
id: 01MAP0Y2X4G657RV0T787BWFJT
kind: decision
title: 'Formula has no version line; each url carries the version literally (no #{version})'
about:
- scripts/homebrew/**
- .github/workflows/homebrew-check.yml
links: []
supersedes: []
by:
  agent: a13
  task: release-polish-2
  branch: master
created: 2026-12-25T07:16:36Z
---

brew audit --strict calls a version line redundant when it can be scanned from the url. homebrew-check.yml now fails on any audit finding, so keep the template audit-clean.
