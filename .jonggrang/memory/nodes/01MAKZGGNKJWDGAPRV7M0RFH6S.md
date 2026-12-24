---
id: 01MAKZGGNKJWDGAPRV7M0RFH6S
kind: gotcha
title: candi/src/platform/macos/*_tests.rs only compile on macOS; Linux gate runs never check them
about:
- candi/src/platform/macos/**
links: []
supersedes: []
by:
  agent: a11
  task: agent-start-long-line
  branch: master
created: 2026-12-24T12:13:14Z
---

Edits to macOS-only test files (input_tests.rs etc.) are not compiled by the Linux gate. Keep them rustfmt-clean (cargo fmt --check sees them) and avoid leaving unused imports, because macOS CI runs clippy -D warnings.
