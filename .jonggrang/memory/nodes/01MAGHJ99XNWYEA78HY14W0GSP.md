---
id: 01MAGHJ99XNWYEA78HY14W0GSP
kind: gotcha
title: jg-core test repo() ignores all of .jonggrang/, so memory nodes are never committed there
about:
- crates/jg-core/src/tests.rs
links: []
supersedes: []
by:
  agent: a11
  task: diff-shows-commit
  branch: master
created: 2026-12-23T04:11:49Z
---

repo()/deletion_repo() write `.jonggrang/` to .gitignore. A test that needs memory nodes in a commit must write the real pattern `/.jonggrang/*` + `!/.jonggrang/memory/` and commit it first.
