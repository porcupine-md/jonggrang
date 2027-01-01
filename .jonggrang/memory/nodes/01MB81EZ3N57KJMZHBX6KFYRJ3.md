---
id: 01MB81EZ3N57KJMZHBX6KFYRJ3
kind: gotcha
title: 'Never rewrite a test helper script on each call: a concurrent exec of it races (tunnel Sandbox::host_exe)'
about:
- crates/jg-cli/src/tunnel/**
- crates/jg-cli/src/clean.rs
links: []
supersedes: []
by:
  agent: a106
  task: flaky-etxtbsy-tests
  branch: master
created: 2027-01-01T07:12:09Z
---

tunnel/attach_test.rs host_exe() used to fs::write the host-jonggrang script every time host() ran, while the in-process tunnel daemon was exec'ing the same file: random ETXTBSY / half-written script. Write helper scripts once at setup with jg_core::testexec::write_executable and just return the path. Verified: clean:: tests and tunnel_session_scope test each 30/30 under 32 busy-loop burners (nproc=32).
