---
id: 01MAPNCMYS2MYWX1E4W1REHG8W
kind: gotcha
title: 'pane prompt never reaches an e2e fake agent: candi does not report it as ready'
about:
- crates/jg-cli/src/e2e/**
- e2e/**
links: []
supersedes: []
by:
  agent: a13
  task: e2e-pi-lead
  branch: master
created: 2026-12-25T13:14:05Z
---

jonggrang pane prompt waits for Readiness::Ready (an agent detected in the pane), and the fake harness never qualifies, so it times out with 'not ready (starting)'. In fake runs type into the pane with `jonggrang pane send <agent> "$TEXT"`; the fake reads stdin lines. Keep pane prompt for `only: real` steps.
