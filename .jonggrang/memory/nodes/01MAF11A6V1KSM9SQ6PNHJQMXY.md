---
id: 01MAF11A6V1KSM9SQ6PNHJQMXY
kind: gotcha
title: 'Full candi `cargo test --lib` was flaky: earlier gates ran filtered tests, so env races never showed'
about:
- candi/src/**
links: []
supersedes: []
by:
  agent: worker-1
  task: t4
  branch: master
created: 2026-12-22T14:03:41Z
---

Tests mutating PATH/HOME/XDG_* used ~9 separate env locks (and many readers held none). One panic poisoned a lock and cascaded into ~70 failures. Fix: every test env lock now delegates to `crate::config::test_config_env_lock()` (one process-wide mutex, poison cleared on fetch). Call sites use `.lock().unwrap_or_else(|p| p.into_inner())`. integration_env_lock shares that mutex and snapshots/restores HOME, PATH, XDG_* and *_HOME/*_DIR (not CANDI_*) on drop, also on panic. A test that spawns processes through PATH or reads config_dir() must take the same lock (async tests: #[allow(clippy::await_holding_lock)]). Before task_done, run the FULL suite several times.
