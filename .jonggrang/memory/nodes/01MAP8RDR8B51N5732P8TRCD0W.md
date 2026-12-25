---
id: 01MAP8RDR8B51N5732P8TRCD0W
kind: gotcha
title: 'candi ''request handling failed: receiving on a closed channel'' = app thread dropped respond_to, usually a server panic'
about:
- candi/src/server/**
- candi/src/api/server.rs
- crates/jg-cli/src/e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: macos-headless-closed-channel
  branch: master
created: 2026-12-25T09:33:20Z
---

api/server.rs dispatch waits on a per-request channel; the headless loop drops it without replying only if it panics. The detached server's stderr is discarded (runtime::ensure_server), so look in <config>/candi/sessions/<s>/candi-server.log, where the panic hook in server/headless/bootstrap.rs now logs it with a backtrace. e2e failure reports include that tail.
