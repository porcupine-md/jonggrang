---
id: 01MAK5F72QXWMAK99VG02JG5GG
kind: gotcha
title: Tests that exec a binary just written in-process can hit ETXTBSY; retry on ErrorKind::ExecutableFileBusy
about:
- crates/jg-cli/src/update/**
- crates/jg-cli/src/**/tests.rs
links: []
supersedes: []
by:
  agent: a12
  task: remove-init-2
  branch: master
created: 2026-12-24T04:38:09Z
---

A parallel test thread's fork can inherit the write fd (copy/rename window) until it execs. update/tests.rs run_exe retries Command::output up to 100×20ms. Use the same pattern in any test that writes and then execs a file.
