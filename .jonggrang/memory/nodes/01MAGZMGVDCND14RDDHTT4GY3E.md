---
id: 01MAGZMGVDCND14RDDHTT4GY3E
kind: gotcha
title: candi client and server allowlist must accept both `branch` and `clone` forms
about:
- candi/src/api/schema/jonggrang.rs
- candi/src/client/shell/jonggrang.rs
links: []
supersedes: []
by:
  agent: a11
  task: clone-to-branch
  branch: master
created: 2026-12-23T08:17:42Z
---

jonggrang_exec_allowed matches "branch" | "clone"; clone_workspace() parses both `branch <slug>: workspace …` and the older `clone <slug>: …` line, so mixed old/new client/server versions keep working. Keep both when changing either side.
