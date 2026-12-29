---
id: 01MAZX6574EJ4000TZRDBAYAY0
kind: convention
title: C SDK version follows the workspace version on every release bump
about:
- Cargo.toml
- sdk/c/**
- docs/release.md
links: []
supersedes: []
by:
  agent: a55
  task: release-0-44-0-2
  branch: master
created: 2026-12-29T03:23:31Z
---

Since 0.44.0, bump JG_SDK_VERSION in sdk/c/src/jonggrang.h and version= in sdk/c/library.properties together with [workspace.package] version and the jonggrang-sdk-core workspace dependency. docs/release.md step 1 lists all four.
