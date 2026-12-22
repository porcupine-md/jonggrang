---
id: 01MAFCPY8J7FY6FBJEAAXV5YVR
kind: gotcha
title: opencode render prints JSON for allow ({"decision":"allow"}); codex prints nothing
about:
- crates/jg-hook/tests/opencode*.rs
links: []
supersedes: []
by:
  agent: a11
  task: codex-trust-wire
  branch: master
created: 2026-12-22T17:27:44Z
---

Policy tests shared between harnesses must assert decision==allow for opencode rather than empty stdout.
