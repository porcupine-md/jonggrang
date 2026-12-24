---
id: 01MAMFYPNK0D24AQYNJYWXKPWT
kind: decision
title: macos-arm64 release asset is cross-compiled on macos-15-intel; macos-15 only runs a non-blocking smoke job
about:
- .github/workflows/release.yml
- docs/release.md
links: []
supersedes: []
by:
  agent: a11
  task: release-arm-cross
  branch: master
created: 2026-12-24T17:00:36Z
---

The macos-15 arm runner queued for 15 minutes and was cancelled repeatedly. The build matrix sets rust_target=aarch64-apple-darwin and arch=arm64; the binary lands in target/<rust_target>/release (the BIN env var) and cannot be executed, so the job checks it with lipo -archs and by grepping for the version string. Do not add `dist/jonggrang --version` steps that run for every target.
