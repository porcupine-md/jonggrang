---
id: 01MAK4W6R05ZZ29E43KMY8DVYB
kind: gotcha
title: 'ServerBuild fingerprints include the exe mtime: compare with version_check::same_binary'
about:
- candi/src/server/upgrade.rs
- candi/src/remote/**
links: []
supersedes: []
by:
  agent: a11
  task: remote-version-warning-2
  branch: master
created: 2026-12-24T04:27:46Z
---

fingerprint is `<build id>-<size>-<mtime>` or `<size>-<mtime>`. A binary that attach copies to a host gets a new mtime, so comparing raw fingerprints flags it as a different build. same_binary strips the trailing -mtime first.
