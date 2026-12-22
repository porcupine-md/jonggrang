---
id: 01MAESDGNXA4JEFQTMHT3QAW2C
kind: gotcha
title: candi is its own cargo workspace
about:
- Cargo.toml
- Cargo.lock
- candi/**
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:32Z
---

candi/ is excluded from the root workspace and is a path dependency of jg-cli. The root Cargo.toml copies candi's [patch.crates-io] (vendored portable-pty) because patches only apply from the root. Several deps (tokio, mio, interprocess, tracing, zbus…) are pinned to candi's lock versions. Run fmt/clippy/tests for candi inside candi/; parts of its build need zig (~/.local/bin/zig).
