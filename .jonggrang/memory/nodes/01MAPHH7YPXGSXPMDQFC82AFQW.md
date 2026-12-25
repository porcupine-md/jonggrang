---
id: 01MAPHH7YPXGSXPMDQFC82AFQW
kind: convention
title: Never run `cargo fmt --all` in the shared checkout; rustfmt only your own files
about:
- crates/**
links: []
supersedes: []
by:
  agent: a11
  task: security-redteam-e2e
  branch: master
created: 2026-12-25T12:06:41Z
---

cargo fmt --all rewrites every crate, including other agents' uncommitted files under their leases. The bash watch did not flag it. Use `rustfmt --edition 2021 <your files>` or `cargo fmt -p <crate>` only when you lease the whole crate.
