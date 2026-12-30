---
id: 01MB3E03NNC1X8T95MTKJZF39T
kind: gotcha
title: Tunnel tests with operator_projects set now refuse attach/term to a project-less session
about:
- crates/jg-cli/src/tunnel/**
links: []
supersedes: []
by:
  agent: a68
  task: tunnel-scope-session
  branch: master
created: 2026-12-30T12:15:02Z
---

--project also scopes attach/term, so a sandbox session holding no shared project is refused ('holds no project this tunnel shares'). sdk_test.rs uses start_scoped(rt, sb, false) for the term test; use it for any new attach/term test that does not want the project scope.
