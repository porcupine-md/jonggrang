---
id: 01MAGMFTJP8TKTFRMWFGBZYGPF
kind: convention
title: candi remote tests that build RemoteSsh or managed SSH config must hold env_guard()
about:
- candi/src/remote/**
links: []
supersedes: []
by:
  agent: a6
  task: ssh-test-env-race
  branch: master
created: 2026-12-23T05:02:54Z
---

write_managed_ssh_config / RemoteSsh::new / new_noninteractive read HOME, config::config_path() (CANDI_*/XDG_CONFIG_HOME) and TMPDIR. Other test modules set these concurrently. Call `let _env = env_guard();` (attach.rs tests; wraps crate::config::test_config_env_lock) first. The mutex is not reentrant: don't take it twice in one test.
