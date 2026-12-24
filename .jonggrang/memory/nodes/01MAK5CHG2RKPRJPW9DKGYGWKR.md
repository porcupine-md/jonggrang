---
id: 01MAK5CHG2RKPRJPW9DKGYGWKR
kind: gotcha
title: e2e live-handoff needs free space in /tmp, and TMPDIR must be short (≤40 chars) or the sandbox falls back to /tmp
about:
- e2e/07-live-handoff.yaml
- crates/jg-cli/src/e2e/sandbox.rs
links: []
supersedes: []
by:
  agent: a12
  task: remove-init-2
  branch: master
created: 2026-12-24T04:36:41Z
---

It copies the ~440 MB debug binary into its sandbox. A full per-user /tmp quota fails step 1 with exit 1. A long TMPDIR is ignored (sandbox.rs temp_base) because the candi socket path must stay under ~107 bytes. To run elsewhere, use something like TMPDIR=/home/<user>/.jt.
