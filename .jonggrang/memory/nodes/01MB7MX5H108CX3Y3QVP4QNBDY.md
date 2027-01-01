---
id: 01MB7MX5H108CX3Y3QVP4QNBDY
kind: gotcha
title: 'Tests must not exec a script file they just wrote: run it as `/bin/sh <file>` to avoid ETXTBSY'
about:
- candi/**/*_tests.rs
- candi/src/platform/linux/clipboard_tests.rs
links: []
supersedes: []
by:
  agent: a99
  task: flaky-candi-clipboard
  branch: master
created: 2027-01-01T03:32:43Z
---

In a multi-threaded test binary, another thread's fork can inherit the write fd of a freshly written script until it execs, so Command::new(script).spawn() fails with 'Text file busy'. candi's ForkingHelper (clipboard_tests.rs) hit this in CI as a misleading `owner pid: NotFound`. Also assert the operation's result before reading files its helper writes. Verified: clipboard tests 50/50 under 32 busy-loop CPU burners.
