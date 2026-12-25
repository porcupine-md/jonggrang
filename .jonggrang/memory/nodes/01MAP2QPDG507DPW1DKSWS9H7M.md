---
id: 01MAP2QPDG507DPW1DKSWS9H7M
kind: gotcha
title: 'candi tests must never replace PATH: prepend the fake dir, or concurrent git/sh spawns get ENOENT'
about:
- candi/src/**
links: []
supersedes: []
by:
  agent: a11
  task: candi-flake-sweep
  branch: master
created: 2026-12-25T07:48:04Z
---

cargo test runs tests on parallel threads that share one process env. A test that set PATH to a fake-only bin dir made other tests' Command::new("git") fail with NotFound. Seen in deferred_worktree_open_disconnect_keeps_other_clients_focus. Put the fake dir first and keep the rest of PATH, and give fakes names no real tool has.
