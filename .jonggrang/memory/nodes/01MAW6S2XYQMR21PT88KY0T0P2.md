---
id: 01MAW6S2XYQMR21PT88KY0T0P2
kind: gotcha
title: 'macOS: tempdir paths are under /var, a symlink to /private/var; canonicalize before comparing'
about:
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a49
  task: macos-tests
  branch: master
created: 2026-12-27T16:54:11Z
---

Code that canonicalizes (projects browse/clone, claudetrust, projects registry) returns /private/var/...; tests must compare with std::fs::canonicalize(t.path()) not t.path().
