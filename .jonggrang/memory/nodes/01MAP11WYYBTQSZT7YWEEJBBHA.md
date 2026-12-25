---
id: 01MAP11WYYBTQSZT7YWEEJBBHA
kind: convention
title: 'Action pins: full SHA plus exact # vX.Y.Z comment; check runs.using before bumping'
about:
- .github/workflows/**
- candi/.github/**
links: []
supersedes: []
by:
  agent: a11
  task: actions-node24-2
  branch: master
created: 2026-12-25T07:18:41Z
---

Resolve the tag with gh api repos/O/R/git/ref/tags/T, then dereference annotated tags via git/tags/<sha>. Check action.yml runs.using (node24 or composite). dtolnay/rust-toolchain has only branches, so its comment stays # v1. Steps are in docs/release.md, 'Action pins'.
