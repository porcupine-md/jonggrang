---
id: 01MAK8A1JDXY32GS8P7QZJKDKE
kind: gotcha
title: 'e2e regex: no look-around; events --json is compact; ${X:-default} is not expanded in patterns'
about:
- e2e/**
- crates/jg-cli/src/e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: e2e-v031
  branch: master
created: 2026-12-24T05:27:45Z
---

Use \s* after colons when matching event JSON, use not_expect instead of (?!…), and use \S+ where the scenario passes a shell default such as ${JG_E2E_REMOTE:-l4}.
