---
id: 01MB880AZXSTPJZZ2GA3DBG81B
kind: convention
title: 'Operator pane scope across candi sessions: own session + sessions running a project in scope + operator.sessions'
about:
- crates/jg-mcp/src/operator_candi.rs
- crates/jg-mcp/src/operator_events.rs
- crates/jg-mcp/src/operator_pane_stream.rs
links: []
supersedes: []
by:
  agent: a102
  task: op-panes-cross-session
  branch: master
created: 2027-01-01T09:06:30Z
---

pane_sessions() in operator_candi.rs is the single rule; session_in_scope refuses others with 'session X is outside this operator's scope'. Pane ids are bare in the own session and `<session>/<pane>` elsewhere; use pane_target()/split_pane_id() for any new pane tool so it accepts both forms plus session/project.
