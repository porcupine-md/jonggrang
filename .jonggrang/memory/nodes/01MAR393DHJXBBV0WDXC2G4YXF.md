---
id: 01MAR393DHJXBBV0WDXC2G4YXF
kind: gotcha
title: 'Tests that write a fake binary and exec it race with ETXTBSY under parallel tests: warm it up with a retry'
about:
- crates/jg-cli/src/**/tests.rs
- crates/jg-cli/src/**/*_tests.rs
- crates/jg-cli/src/forge/**
links: []
supersedes: []
by:
  agent: a20
  task: release-0-36-0
  branch: master
created: 2026-12-26T02:36:03Z
---

Another test thread forking while the file is open for writing keeps the write fd until its child execs, so exec fails with 'Text file busy' (os error 26). forge/bot_tests.rs settle() and update/tests.rs run_exe run the fresh binary once, retrying on ErrorKind::ExecutableFileBusy; after one successful exec the window is over. Do the same for any new fake gh/glab/claude binary.
