---
id: 01MAESDGTSA951VGAYNAZ1D3P1
kind: convention
title: Test with fake agents
about:
- crates/jg-cli/src/fakecandi.rs
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:33Z
---

Engine/board tests use crates/jg-cli/src/fakecandi.rs; live checks use fake claude/pi scripts on PATH. Real claude/pi runs cost money and are only for demos the user asked for. Workspace gates: cargo test --workspace, cargo clippy --workspace --all-targets -- -D warnings, cargo fmt --all --check (plus cargo fmt --check inside candi/).
