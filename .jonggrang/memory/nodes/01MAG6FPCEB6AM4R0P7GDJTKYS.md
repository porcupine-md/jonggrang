---
id: 01MAG6FPCEB6AM4R0P7GDJTKYS
kind: gotcha
title: candi lib tests that read XDG_STATE_HOME/XDG_CONFIG_HOME must hold config::test_config_env_lock()
about:
- candi/src/**/tests/**
- candi/src/**/tests.rs
links: []
supersedes: []
by:
  agent: a6
  task: remote-enable
  branch: master
created: 2026-12-23T00:58:10Z
---

detect/manifest tests swap XDG_* env vars under that lock; a test reading them unlocked races and fails nondeterministically (it failed every run of `cargo test --lib remote`).
