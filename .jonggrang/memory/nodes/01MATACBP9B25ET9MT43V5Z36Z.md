---
id: 01MATACBP9B25ET9MT43V5Z36Z
kind: gotcha
title: 'Run rustfmt with --edition 2021 here: the workspace and candi are 2021'
about:
- '**'
links: []
supersedes: []
by:
  agent: a40
  task: picker-server-browse
  branch: master
created: 2026-12-26T23:18:39Z
---

rustfmt defaulting to 2024 reorders `use serde_json::{json, Value}` imports, which `cargo fmt --all --check` then rejects; it also follows `mod` declarations into sibling files.
