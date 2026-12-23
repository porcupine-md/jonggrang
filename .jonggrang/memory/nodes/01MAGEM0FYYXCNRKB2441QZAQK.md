---
id: 01MAGEM0FYYXCNRKB2441QZAQK
kind: convention
title: 'candi shell: use RunJonggrangJob (not RunJonggrang) when the user must see a jonggrang command''s result'
about:
- candi/src/client/shell/**
- candi/src/client/shell_runtime.rs
links: []
supersedes: []
by:
  agent: a11
  task: space-menu-clone
  branch: master
created: 2026-12-23T03:20:20Z
---

ClientShellAction::RunJonggrang is fire-and-forget (null stdio). RunJonggrangJob{cwd,args,title} is dispatched in shell_runtime.rs to ClientShellState::start_jonggrang_job. That runs the command on a thread and turns the result into a notice: Info (green) on success, Rejected on failure. The notice appears through tick_jonggrang_jobs, which tick_endpoint_error calls on every timer tick. Tests assert the action and never spawn anything.
