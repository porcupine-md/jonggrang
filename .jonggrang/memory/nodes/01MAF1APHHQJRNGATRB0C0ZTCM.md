---
id: 01MAF1APHHQJRNGATRB0C0ZTCM
kind: gotcha
title: flock-based candi tests can hit EWOULDBLOCK from a concurrent test's fork window
about:
- candi/src/platform/unix_image_files.rs
- candi/src/**
links: []
supersedes: []
by:
  agent: worker-1
  task: t4
  branch: master
created: 2026-12-22T14:08:49Z
---

unix_image_files tests each use a unique scratch parent, yet recover_for_test still got WouldBlock: a child forked by another test inherits every open fd (so also a just-released flock) until it execs. Test helpers that take a lock now use lock_with_retry (bounded 5s). Production create_generation keeps LOCK_NB on purpose: generation_cap_bounds_crash_leftovers_and_parent_lock_is_nonblocking asserts it.
