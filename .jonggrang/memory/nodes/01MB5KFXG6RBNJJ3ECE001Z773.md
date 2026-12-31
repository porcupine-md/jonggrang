---
id: 01MB5KFXG6RBNJJ3ECE001Z773
kind: decision
title: Debug builds use line-tables-only debuginfo; the board auto-prunes target/ at 85% disk
about:
- crates/jg-cli/src/clean.rs
- crates/jg-cli/src/engine.rs
- crates/jg-cli/src/watchdog.rs
- .cargo/config.toml
- docs/guards.md
links: []
supersedes: []
by:
  agent: a82
  task: target-growth-2
  branch: master
created: 2026-12-31T08:29:32Z
---

line-tables-only halves test binaries (756->318 MB) while keeping file:line backtraces. Auto-prune: clean::auto_tick from Engine::disk_prune, config watchdog.disk_prune_percent (0=off) / disk_prune_older_than (2h), independent of watchdog.enabled. Checks the disk every 30s, prunes at most every 10min, in a background thread; never while a cargo/rustc of the project runs, re-checked every 25 units. Event disk.pruned.
