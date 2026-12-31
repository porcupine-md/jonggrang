---
id: 01MB6875RB0KPVNRBGDHS1BM23
kind: gotcha
title: 'Operator session tools: --project scope must be checked separately from --session'
about:
- crates/jg-mcp/src/operator_tools.rs
- crates/jg-mcp/src/operator.rs
links: []
supersedes: []
by:
  agent: a96
  task: session-tools
  branch: master
created: 2026-12-31T14:31:45Z
---

allows_session() is true for every name when sessions is empty, so a project-only scoped operator passes it. Destructive session tools (kill/rename) call session_holds_only_scoped_projects() in operator_tools.rs, which refuses a session hosting (session when running, else last_session) a project outside cfg.projects. New session-level tools must do the same.
