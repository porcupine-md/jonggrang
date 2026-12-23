---
id: 01MAHMAHNJJY2WTAM9144QHEX2
kind: convention
title: '`jonggrang security install --from` is dev-only: JONGGRANG_SKILL_FROM_OK=1 is needed, never a path inside the project'
about:
- crates/jg-cli/src/security.rs
links: []
supersedes: []
by:
  agent: a11
  task: security-reviewer
  branch: master
created: 2026-12-23T14:19:16Z
---

Tests call security::install() directly with local repos, so they need no env var. check_from guards the CLI path.
