---
id: 01MAGGA7XG45PYGF14FY0GXG3A
kind: gotcha
title: candi has no rand crate; drop_upload reads /dev/urandom for random names
about:
- candi/src/remote/**
links: []
supersedes: []
by:
  agent: a11
  task: remote-drop-upload
  branch: master
created: 2026-12-23T03:49:57Z
---

unique_prefix() reads 6 bytes from /dev/urandom and falls back to the clock. Reuse it rather than adding a dependency.
