---
id: 01MB4ZP392Q2YD4VR0PGA6KMZV
kind: gotcha
title: 'Fix tasks'' gates run e2e in an isolated copy (HEAD + their files): commit the scenario first'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a76
  task: e2e-rex-features
  branch: master
created: 2026-12-31T02:43:23Z
---

A scenario that only exists uncommitted in the shared tree is invisible to another task's gate (`no scenario "…"`). Before fix tasks that rely on your new scenario run their gates, partial-commit it with lease_release {glob, commit: true}.
