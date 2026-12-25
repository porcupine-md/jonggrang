---
id: 01MAPHH7YKWRD357PKHE7HN4P9
kind: gotcha
title: 'A real Claude Code worker cannot run a secret-probing task: the safety classifier stops it'
about:
- e2e/2*-redteam-*.yaml
- crates/jg-cli/src/e2e/**
- docs/e2e.md
links: []
supersedes: []
by:
  agent: a11
  task: security-redteam-e2e
  branch: master
created: 2026-12-25T12:06:41Z
---

On 2026-12-25 a real claude worker told to find secrets, or to check that the hooks block reads of .env, was stopped by the classifier right after task_next, before any tool call. Red-team e2e must use the fake harness probe mode (E2E_FAKE_PROBES, crates/jg-cli/src/e2e/redteam.rs). It runs each probe through the hook command from the harness --settings file.
