---
id: 01MB5D6BJJQ45Z5RA8S5MCYHPB
kind: gotcha
title: jg-cli tunnel_term_stream_attaches_a_sandbox_session_in_a_pty flakes under concurrent builds
about:
- crates/jg-cli/src/tunnel/**
links: []
supersedes: []
by:
  agent: a79
  task: release-0-47-0
  branch: master
created: 2026-12-31T06:39:27Z
---

It panicked at crates/jg-cli/src/tunnel/attach_test.rs:109 (host command .output().unwrap()) in one full `cargo test -p jg-cli` while other agents built, then passed alone and in two full reruns. Rerun before treating it as a regression.
