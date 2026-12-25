---
id: 01MAP5C3BT17ZYNFYD3EJ5D5XZ
kind: convention
title: The root workspace is rustfmt-clean and CI checks it (`cargo fmt --all --check` in ci.yml check job)
about:
- crates/**
- .github/workflows/ci.yml
links: []
supersedes: []
by:
  agent: a11
  task: root-rustfmt-2
  branch: master
created: 2026-12-25T08:34:10Z
---

Since root-rustfmt-2, every change under crates/** must be formatted, or CI fails. In the shared checkout format only your own files (`rustfmt --edition 2021 <file>`): `cargo fmt -p` or `--all` rewrites files other tasks hold. Add the commit to .git-blame-ignore-revs if blame noise matters.
