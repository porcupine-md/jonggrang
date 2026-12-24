---
id: 01MAHFVPQ0RQSHMTNH53RKV6J5
kind: gotcha
title: Adding a field to ClientSettingsOverlay breaks struct literals in client/shell/tests (graphics.rs)
about:
- candi/src/client/shell/state.rs
- candi/src/client/shell/tests/**
links: []
supersedes: []
by:
  agent: a7
  task: candi-team-settings-2
  branch: master
created: 2026-12-23T13:01:15Z
---

tests/graphics.rs builds every overlay variant literally; add the new field there. Keep big section state boxed: clippy's large_enum_variant fails on ClientShellOverlay otherwise.
