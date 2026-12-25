---
id: 01MAN8Q4S6VNS8VG6RB2Z61AA8
kind: convention
title: Formula/jonggrang.rb in porcupine-md/homebrew-tap is generated; change scripts/homebrew/render-formula.sh, never the tap
about:
- scripts/homebrew/**
- .github/workflows/release.yml
- docs/release.md
links: []
supersedes: []
by:
  agent: a11
  task: homebrew-tap
  branch: master
created: 2026-12-25T00:13:23Z
---

The release workflow's homebrew job overwrites the tap formula on every tag. Release asset names (jonggrang-<target>.tar.gz, SHA256SUMS) are also hard-coded in render-formula.sh, so renaming an asset breaks the tap too.
