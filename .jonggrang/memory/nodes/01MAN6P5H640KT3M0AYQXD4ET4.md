---
id: 01MAN6P5H640KT3M0AYQXD4ET4
kind: fact
title: 'attach --remote: ''jonggrang runtime:'' errors after detach come from the host bridge via ssh stderr'
about:
- crates/jg-cli/src/runtime.rs
- candi/src/remote/host.rs
- candi/src/remote/attach.rs
links: []
supersedes: []
by:
  agent: a6
  task: remote-stopped-session-agents
  branch: master
created: 2026-12-24T23:37:54Z
---

The host runs `jonggrang runtime [--session S] remote-client-bridge`. Its io errors reach the local terminal through ssh. run_candi now maps connection-closed errors to exit 0 for that route only. The candi-side fix would belong in candi/src/remote/host.rs (run_remote_client_bridge).
