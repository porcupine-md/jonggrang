---
id: 01MASBJ9GNZ5CEMCZR8NGYE6KV
kind: gotcha
title: 'Gate runs on the shared tree but task_done commits only touched files: a passing gate can commit a broken HEAD'
about:
- candi/**
- crates/jg-core/**
- crates/jg-hook/**
links: []
supersedes: []
by:
  agent: a38
  task: picker-test-literals
  branch: master
created: 2026-12-26T14:20:08Z
---

picker-up changed 6 candi test files and candi-api.schema.json through Bash commands that never named them (or through the schema generator), so they were never recorded as touched. With gate_run=shared, the gate saw them dirty and passed, and the commit (c135665e) left them out. After a Bash or codegen change, check `jonggrang task get <id>` and make sure every changed file is in `touched`. To register dirty files, run a Bash command that names each path (for example `touch <paths>`: a size or mtime change on a path the command names counts as a touch) or use the Edit tool. This is a jonggrang gap: the gate should run against the committed set, or task_done should warn about dirty files under the task's lease, or files changed during its Bash calls, that are not in touched.
