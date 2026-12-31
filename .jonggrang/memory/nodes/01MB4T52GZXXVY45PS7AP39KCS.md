---
id: 01MB4T52GZXXVY45PS7AP39KCS
kind: gotcha
title: candi `cargo test --lib` also runs the ghostty-vt crate's lib tests (pane_graphics_files lives there)
about:
- candi/crates/ghostty-vt/**
- candi/src/server/headless/**
links: []
supersedes: []
by:
  agent: a75
  task: candi-filestore-flake
  branch: master
created: 2026-12-31T01:06:42Z
---

FileStore and its tests are in candi/crates/ghostty-vt/src/pane_graphics_files.rs, not candi/src/pane_graphics_files*. The candi gate's `cargo test --lib` runs ghostty-vt's 76 lib tests as a second binary; check both result lines.
