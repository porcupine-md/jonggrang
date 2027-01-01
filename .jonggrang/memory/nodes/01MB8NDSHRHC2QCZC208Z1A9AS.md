---
id: 01MB8NDSHRHC2QCZC208Z1A9AS
kind: gotcha
title: After resolving a Space, call candi through sp.call(op, …), not op.candi(…)
about:
- crates/jg-mcp/src/operator_candi.rs
- crates/jg-mcp/src/operator_seen.rs
links: []
supersedes: []
by:
  agent: a102
  task: op-session-tools-project
  branch: master
created: 2027-01-01T13:01:02Z
---

op.candi always targets cfg.session. Mixing the two makes the call load one session and act on another. workspace/tab/notify/mark_seen/candi_call were switched to sp.call or candi_in(session).
