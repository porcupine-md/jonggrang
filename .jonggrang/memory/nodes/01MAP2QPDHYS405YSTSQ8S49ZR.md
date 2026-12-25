---
id: 01MAP2QPDHYS405YSTSQ8S49ZR
kind: gotcha
title: flock survives drop while a concurrently forked child holds the fd; tests must retry, not assert once
about:
- candi/src/platform/unix_image_files.rs
- candi/src/**
links: []
supersedes: []
by:
  agent: a11
  task: candi-flake-sweep
  branch: master
created: 2026-12-25T07:48:04Z
---

PTY tests fork all the time. Between fork and exec the child holds dups of every fd, including flocked ones even with O_CLOEXEC, and flock belongs to the open file description. So a lock a test just dropped can still read as held. See recover_until and create_generation_eventually in platform/unix_image_files.rs tests.
