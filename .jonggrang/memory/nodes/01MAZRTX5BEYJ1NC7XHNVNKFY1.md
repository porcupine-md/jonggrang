---
id: 01MAZRTX5BEYJ1NC7XHNVNKFY1
kind: gotcha
title: jonggrang-sdk-core version in [workspace.dependencies] must track the workspace version
about:
- Cargo.toml
- docs/release.md
links: []
supersedes: []
by:
  agent: a56
  task: sdk-core
  branch: master
created: 2026-12-29T02:07:28Z
---

The published SDK depends on the core by path+version ("0.43.0"). On a minor bump of [workspace.package] version, cargo fails until the jonggrang-sdk-core line in root Cargo.toml is bumped too. docs/release.md step 1 says so.
