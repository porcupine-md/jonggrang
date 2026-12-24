---
id: 01MAK2JMV4YBJGB9X3V32EV3GS
kind: gotcha
title: 'ssh has no --version: use harnesscmd::version_with(exe, "-V")'
about:
- crates/jg-cli/src/harnesscmd.rs
- crates/jg-cli/src/onboard/**
links: []
supersedes: []
by:
  agent: a12
  task: onboard-checks
  branch: master
created: 2026-12-24T03:47:35Z
---

`ssh --version` prints 'unknown option -- -' to stderr, which version_of would report as the version.
