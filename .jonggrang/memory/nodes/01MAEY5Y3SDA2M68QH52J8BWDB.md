---
id: 01MAEY5Y3SDA2M68QH52J8BWDB
kind: gotcha
title: Long Bash commands (release build) get MEMORY GUARD / LEASE VIOLATION for others' concurrent commits
about:
- .jonggrang/memory/**
- scripts/install.sh
links: []
supersedes: []
by:
  agent: worker-1
  task: team-release
  branch: master
created: 2026-12-22T13:13:47Z
---

The post-tool guard diffs the tree around the whole command; a task_done commit by another agent during a 1-min `scripts/install.sh` shows up as your change. Check `git status` / `git log -1`: if the path is clean or matches a fresh commit, there is nothing to undo.
