---
id: 01MB880AZYSVZZ1HQQC05AYXKW
kind: gotcha
title: 'Multi-session operator tests: use Operator::with_session_candi, not with_candi'
about:
- crates/jg-mcp/src/operator.rs
- crates/jg-mcp/src/tests_operator*.rs
links: []
supersedes: []
by:
  agent: a102
  task: op-panes-cross-session
  branch: master
created: 2027-01-01T09:06:30Z
---

with_candi fakes only the own session; candi_in(session,..) for another session goes through candi_for (with_session_candi) in tests, else a cached jg_runtime::Candi per session (entry dropped on error). See tests_operator_candi.rs mod cross_session.
