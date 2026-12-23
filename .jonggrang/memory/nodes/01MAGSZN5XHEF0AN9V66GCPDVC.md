---
id: 01MAGSZN5XHEF0AN9V66GCPDVC
kind: gotcha
title: '`cargo fmt -p jg-cli` reformats unrelated files (remote.rs, skill.rs, task.rs, team.rs, tests/*)'
about:
- crates/jg-cli/**
links: []
supersedes: []
by:
  agent: a11
  task: clone-into-workspace
  branch: master
created: 2026-12-23T06:38:56Z
---

Those files are not rustfmt-clean on master; cargo fmt pulls them into your task's commit. Run rustfmt on the files you touched only.
