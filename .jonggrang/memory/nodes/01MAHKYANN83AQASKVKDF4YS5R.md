---
id: 01MAHKYANN83AQASKVKDF4YS5R
kind: gotcha
title: '`git hash-object --stdin-paths` inside a work tree resolves paths from the top level and applies attributes'
about:
- crates/jg-cli/src/security.rs
- crates/jg-cli/src/security/**
links: []
supersedes: []
by:
  agent: a11
  task: security-reviewer
  branch: master
created: 2026-12-23T14:12:35Z
---

content_hash passes absolute paths with --no-filters. Test stubs must keep their state outside the sealed skill dir (<skill>.state/), or the hash changes under them.
