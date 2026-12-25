---
id: 01MAPT97TGJBWH4WHSHPZ57VDG
kind: gotcha
title: Tests must never reach the user's real `default` candi session
about:
- e2e/**
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a11
  task: up-default-session
  branch: master
created: 2026-12-25T14:39:36Z
---

With the shared default, any code path that runs a real `up` (not --no-start/--dry-run) with no session falls back to `default`. Unit tests only use pure helpers (up_session, fallback_session, down_plan). The e2e scenario 28 unsets CANDI_SESSION and JG_ROOT and relies on the sandbox's XDG_CONFIG_HOME, so its `default` is the sandbox's own. Scenario `requires:` checks run before the sandbox env exists, so put sandbox-safety checks in the first step instead.
