---
id: 01MB5KFXG4HHK6TG8QDQAK0F9Y
kind: gotcha
title: Cargo unit hashes are NOT path-dependent; the isolate.rs claim was wrong
about:
- crates/jg-core/src/gate/**
links: []
supersedes: []
by:
  agent: a82
  task: target-growth-2
  branch: master
created: 2026-12-31T08:29:32Z
---

Tested: copying a workspace to another dir with the same CARGO_TARGET_DIR reuses identical build/<pkg>/<hash> units. Per-task gate copy dirs multiplied units only through the nested .cargo/config.toml (doubled rustflags), not through their path.
