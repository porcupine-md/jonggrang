---
id: 01MAP46HZN8DMCG4FM210RAWK6
kind: convention
title: 'e2e: fake-text checks need `only: fake` plus an `only: real` ledger check; name harnesses via $E2E_HARNESS'
about:
- e2e/**
- crates/jg-cli/src/e2e/**
links: []
supersedes: []
by:
  agent: a12
  task: e2e-real-claude
  branch: master
created: 2026-12-25T08:13:40Z
---

Real agents never print `e2e-fake:` lines, and a real lead may stop the worker and reviewer after all-done, so panes vanish. Real checks: `task` status, `jonggrang --json events` for review.approved, file contents. E2E_HARNESS is the --real harness, else claude. Without it --real pi silently ran claude fakes.
