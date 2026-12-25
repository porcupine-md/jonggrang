---
id: 01MAQ30BXHVK9FZGXHM6HCR56G
kind: convention
title: Release bump touches only root Cargo.toml version + Cargo.lock; crates use version.workspace
about:
- Cargo.toml
- CHANGELOG.md
links: []
supersedes: []
by:
  agent: a11
  task: release-0-35-0
  branch: master
created: 2026-12-25T17:12:03Z
---

crates/*/Cargo.toml and candi/Cargo.lock need no edit for a jonggrang version bump; cargo build rewrites the jg-* entries in Cargo.lock. Verify notes against docs/*.md and --help, not only commit messages (e.g. notify config lives in ~/.config/jonggrang/jonggrang.yaml).
