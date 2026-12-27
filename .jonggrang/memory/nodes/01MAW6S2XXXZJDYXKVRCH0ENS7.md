---
id: 01MAW6S2XXXZJDYXKVRCH0ENS7
kind: gotcha
title: 'macOS: setsockopt (set_read_timeout) on a unix socket whose peer closed fails with EINVAL'
about:
- crates/jg-cli/src/localmcp/**
- crates/**
links: []
supersedes: []
by:
  agent: a49
  task: macos-tests
  branch: master
created: 2026-12-27T16:54:11Z
---

Set socket timeouts right after connect, before the peer can close it, and never unwrap/propagate a timeout-setting error as fatal: treat it as 'connection gone'. Linux accepts it, so this only shows on the CI macOS job.
