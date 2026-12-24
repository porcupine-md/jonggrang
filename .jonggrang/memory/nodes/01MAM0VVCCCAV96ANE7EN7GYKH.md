---
id: 01MAM0VVCCCAV96ANE7EN7GYKH
kind: gotcha
title: 'flock-based tests race with parallel PTY forks: a forked child briefly holds the lock file''s description'
about:
- candi/src/plugin_installations.rs
- candi/src/**
links: []
supersedes: []
by:
  agent: a13
  task: candi-timing-flakes
  branch: master
created: 2026-12-24T12:36:54Z
---

candi tests fork PTY children constantly (pre_exec forces fork+exec). Between fork and exec the child holds a copy of every open file description, so a `try_lock` on a lease file (plugin_installations .in-use) can see WouldBlock even after the test dropped its handle. Tests asserting that cleanup reclaims something must retry cleanup with a deadline (see cleanup_until_reclaimed in plugin_installations.rs tests), not assert after one call. The product just skips and retries later, which is correct.
