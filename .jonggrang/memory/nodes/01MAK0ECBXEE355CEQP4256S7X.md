---
id: 01MAK0ECBXEE355CEQP4256S7X
kind: decision
title: Root rust-toolchain.toml is the single source of the Rust version for CI, release and local dev
about:
- rust-toolchain.toml
- .github/workflows/**
- candi/rust-toolchain.toml
- docs/release.md
links: []
supersedes: []
by:
  agent: a11
  task: ci-toolchain-pin
  branch: master
created: 2026-12-24T03:10:19Z
---

ci.yml/release.yml read `channel` from rust-toolchain.toml with sed (ubuntu-22.04 has Python 3.10, no tomllib). To bump Rust, edit only that file. candi/rust-toolchain.toml (1.96.1) stays for standalone candi; CI steps with working-directory: candi use it, and ci.yml installs it explicitly (keep 'Install Rust (candi)' in sync).
