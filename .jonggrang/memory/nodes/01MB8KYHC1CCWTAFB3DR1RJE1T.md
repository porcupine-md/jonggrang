---
id: 01MB8KYHC1CCWTAFB3DR1RJE1T
kind: gotcha
title: 'Gate `cargo test -p jg-cli harness` filters by test name: new tests must contain ''harness'' to run'
about:
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a108
  task: ask-preallow-jonggrang-tools-2
  branch: master
created: 2027-01-01T12:35:14Z
---

The task gate only runs tests whose path contains `harness`, so a test like orchestrate::tests::ask_mode_... would silently be skipped. Name new tests with `harness` in them, e.g. ask_mode_harness_preallows_jonggrang_tools.
