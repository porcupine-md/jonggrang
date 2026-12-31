---
id: 01MB5NXT9NB6K3XRHTJKRMEWPE
kind: gotcha
title: 'tasks_test.rs server() now also serves the ctl socket: TunnelDir::ensure() before ctl::bind'
about:
- crates/jg-cli/src/peer/**
links: []
supersedes: []
by:
  agent: a83
  task: peer-board-2
  branch: master
created: 2026-12-31T09:12:04Z
---

ctl::bind fails with ENOENT when the tunnel dir does not exist yet. Blocking CLI fns that use ctl::request (peer::board::collect) must run in spawn_blocking inside these tokio tests.
