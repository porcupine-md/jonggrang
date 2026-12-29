---
id: 01MAZW5W8NHQYQZ66J4FA9QBCV
kind: gotcha
title: 'e2e: a task reaches `approval` only while a live reviewer agent exists; register one with the CLI'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a56
  task: sdk-e2e-2
  branch: master
created: 2026-12-29T03:05:53Z
---

`task add --reviews code` alone ends in done when the team has no reviewer. Run `jonggrang agent register --name e2e-r --role reviewer` before the worker's `task done` (see e2e/38-sdk.yaml). Board tasks you don't want a scratch worker's `task next` to claim: add them with `--role lead`.
