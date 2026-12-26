---
id: 01MARP6PYF5WM2SPQDEKDTT9NW
kind: gotcha
title: 'Never run `cargo fmt --all` in the shared checkout: it reformats other tasks'' leased files'
about:
- '**'
links: []
supersedes: []
by:
  agent: a31
  task: task-size-hint
  branch: master
created: 2026-12-26T08:06:48Z
---

It triggers a LEASE VIOLATION on files other agents are editing. Run `cargo fmt -p <crate>` or rustfmt on your own files; the gate's `cargo fmt --all --check` only checks.
