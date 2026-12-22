---
id: 01MAETQAAWMEP9MMCEQSQ6SB0G
kind: gotcha
title: Snapshot files written by cargo test are not 'touched' until a Bash command names them
about:
- crates/jg-cli/src/snapshots/**
- crates/jg-view/src/snapshots/**
links: []
supersedes: []
by:
  agent: worker-1
  task: task-list-columns
  branch: master
created: 2026-12-22T12:13:22Z
---

UPDATE_SNAPSHOTS / first-run snapshot files are written by the test process, so hooks don't attribute them to the task and task_done would leave them out. Name them in a Bash command (e.g. touch <path>) or use Write, then check `jonggrang diff <task>` lists them.
