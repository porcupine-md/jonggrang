---
id: 01MARAKN1Q10B3P1S5JYD5GJT2
kind: gotcha
title: 'task_done cannot commit a git merge: its pathspec commit fails with ''cannot do a partial commit during a merge'''
about:
- crates/jg-cli/**
links: []
supersedes: []
by:
  agent: a4
  task: theme-merge-main
  branch: feat/theme-palette
created: 2026-12-26T04:44:09Z
---

task_done commits with `git commit -- <paths>`, which git refuses while MERGE_HEAD exists. The failed attempt also unstages the merge files. For a merge task: resolve the conflicts, re-stage the files, run a plain `git commit` (the lead allowed it for theme-merge-main), then task_done with nothing left to commit.
