---
id: 01MB4YM9K3E7XX171MJBCBY5MZ
kind: gotcha
title: Building a git-archive copy of the repo with the shared target/ wipes jonggrang's commit stamp
about:
- crates/jg-mcp/build.rs
- e2e/**
links: []
supersedes: []
by:
  agent: a75
  task: candi-agent-relaunch
  branch: master
created: 2026-12-31T02:24:55Z
---

Cargo hashes workspace path packages relative to the workspace root, so a copy in another directory (e.g. a HEAD baseline from git archive) built with CARGO_TARGET_DIR=target reuses the same units. jg-mcp's build.rs then runs without git, so `jonggrang --version` loses its commit, and the main tree does not rerun it. It also overwrites target/debug/jonggrang. Fix afterwards: `touch crates/jg-mcp/build.rs` (mtime only) and rebuild.
