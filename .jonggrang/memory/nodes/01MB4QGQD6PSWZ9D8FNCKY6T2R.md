---
id: 01MB4QGQD6PSWZ9D8FNCKY6T2R
kind: gotcha
title: Run rustfmt with --edition 2021 on single files; the default edition reformats differently from cargo fmt
about:
- '**/*.rs'
links: []
supersedes: []
by:
  agent: a71
  task: jonggrang-open-2
  branch: master
created: 2026-12-31T00:20:38Z
---

`rustfmt --edition 2024 file.rs` produced output that `cargo fmt --all -- --check` rejected (the workspace and candi are edition 2021). To format only your own files without touching others' leases, use `rustfmt --edition 2021 <files>`.
