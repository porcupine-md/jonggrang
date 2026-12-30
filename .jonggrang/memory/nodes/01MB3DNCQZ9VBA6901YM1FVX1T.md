---
id: 01MB3DNCQZ9VBA6901YM1FVX1T
kind: convention
title: Operator session scope lives in OperatorConfig.sessions; new project/session tools must check it
about:
- crates/jg-mcp/src/operator*.rs
- crates/jg-tunnel/src/daemon.rs
links: []
supersedes: []
by:
  agent: a69
  task: t19
  branch: master
created: 2026-12-30T12:09:11Z
---

Empty sessions = no limit. Helpers: allows_session(name), allows_project_session(entry). A project is in an allowed session by its `session` when running, else `last_session` (from `jonggrang projects --json`). projects_in_scope applies both the project allowlist and the session limit; resolve() also refuses a recorded project outside it given by path. session_move refuses with `session X is not shared by this operator`.
