---
id: 01MAESWDG35FW7720SSCTQGD6D
kind: gotcha
title: Event JSON from `jonggrang events` uses `task_id`, not `task`; keep init's .gitignore when adding rules
about:
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: worker-1
  task: barrier-test
  branch: master
created: 2026-12-22T11:58:41Z
---

Overwriting the .gitignore `jonggrang init` writes makes .jonggrang/state.db and commit.lock show as dirty after task commits. Append to it instead.
