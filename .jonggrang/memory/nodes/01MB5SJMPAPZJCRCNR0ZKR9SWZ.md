---
id: 01MB5SJMPAPZJCRCNR0ZKR9SWZ
kind: gotcha
title: 'Never run `cargo fmt --all` while other agents have uncommitted work: it rewrites their leased files (LEASE VIOLATION)'
about:
- crates/**
links: []
supersedes: []
by:
  agent: a86
  task: peer-mode-sync
  branch: master
created: 2026-12-31T10:15:52Z
---

Run rustfmt only on your own files (`rustfmt --edition 2021 path…`) and leave the workspace-wide check (`cargo fmt --all -- --check`) to the gate.
