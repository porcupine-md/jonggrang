---
id: 01MB4T52H0QXKCMNJ5Q7KDY6BA
kind: decision
title: 'FileStore names: exclusive create + retry; a colliding file is skipped, never an error, overwritten or removed'
about:
- candi/crates/ghostty-vt/src/pane_graphics_files.rs
links: []
supersedes: []
by:
  agent: a75
  task: candi-filestore-flake
  branch: master
created: 2026-12-31T01:06:42Z
---

Generation roots are server-{pid}-{nanos}-{seq} (stale sweep parses only the pid segment); export/snapshot use create_unique_export (create_new, next id on AlreadyExists, 64 tries). Native stores cap live objects at 64, so concurrency tests must keep fewer live exports per store.
