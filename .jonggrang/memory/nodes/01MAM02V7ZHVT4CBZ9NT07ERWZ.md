---
id: 01MAM02V7ZHVT4CBZ9NT07ERWZ
kind: gotcha
title: 'candi tests: keep socket paths under /tmp, not temp_dir(); a remote/attach.rs test sets a long TMPDIR'
about:
- candi/src/**/tests/**
- candi/src/server/**
- candi/src/remote/**
links: []
supersedes: []
by:
  agent: a11
  task: candi-test-socket-flake
  branch: master
created: 2026-12-24T12:23:15Z
---

remote/attach.rs tests set TMPDIR process-wide to a long path to test sun_path limits. Any parallel test that builds a socket path from std::env::temp_dir() can then fail with 'local socket name length exceeds capacity of sun_path'. Build socket dirs as /tmp/<short>-<pid>-<counter> (see server/headless/tests/mod.rs::unique_test_dir).
