---
id: 01MAG597AWNGE66VBYM8KCY2PE
kind: gotcha
title: 'Never run `cargo fmt -p <crate>`: the repo is not rustfmt-clean and fmt rewrites other tasks'' leased files'
about:
- crates/**
links: []
supersedes: []
by:
  agent: a6
  task: hook-launch
  branch: master
created: 2026-12-23T00:37:09Z
---

cargo fmt touches every file in the crate, including files leased by other tasks (a LEASE VIOLATION, and noisy diffs). Format only your own files: `rustfmt --edition 2021 <path>`, or none at all.
