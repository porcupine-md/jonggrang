---
id: 01MB6DWWNSTWQ4J21N1H0X8R7A
kind: convention
title: 'Tests that spawn the built jonggrang binary: pin it with a hard link first (tunnel Sandbox does)'
about:
- crates/jg-cli/src/tunnel/**
- crates/jg-cli/src/remote/localmcp.rs
links: []
supersedes: []
by:
  agent: a98
  task: flaky-peer-attach-tests
  branch: master
created: 2026-12-31T16:11:00Z
---

cargo build unlinks and relinks target/debug/jonggrang, so spawning it by name mid-test fails with ENOENT or ETXTBSY. tunnel/attach_test.rs pin_binary() hard-links it into target/debug/jg-test-bins/ (same filesystem, no 325 MB copy), falls back to a copy, and Drop removes it. Verified: attach test 10/10 real runs at load ~32 while a loop replaced the binary nonstop. Note: built_binary() returning None makes the test skip and report ok in 0.00s, so check timings when counting passes.
