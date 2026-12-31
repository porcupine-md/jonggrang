---
id: 01MB51ZREKAF495GB092Z9ZPN0
kind: gotcha
title: 'Never fake a process with a copy of /bin/sleep: it may be a multicall coreutils binary'
about:
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a77
  task: gate-disk-hygiene
  branch: master
created: 2026-12-31T03:23:36Z
---

uutils coreutils refuses to run under another name. For a fake `cargo` process use a #! script named cargo: the kernel sets /proc/<pid>/comm from the script's file name.
