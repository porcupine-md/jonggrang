---
id: 01MB0H70S9BTTA8VD42GWWT8X3
kind: gotcha
title: events_wait (and projects_list's content) need a candi server; SDK host tests must start a private one
about:
- sdk/**
- crates/jg-tunnel/examples/**
links: []
supersedes: []
by:
  agent: a60
  task: sdk-ts-3
  branch: master
created: 2026-12-29T09:13:31Z
---

Without candi, events_wait fails with 'candi is not running'. Start `<jonggrang> runtime server` with sandbox HOME/XDG_*, after creating XDG_CONFIG_HOME/candi-dev and XDG_STATE_HOME/candi-dev with `candi` symlinks to them (debug candi uses candi-dev); wait for XDG_CONFIG_HOME/candi/candi.sock; stop with `runtime server stop`. projects_list lists candi session projects, so it is empty in a sandbox even with --project. See sdk/ts/test/integration.test.mjs.
