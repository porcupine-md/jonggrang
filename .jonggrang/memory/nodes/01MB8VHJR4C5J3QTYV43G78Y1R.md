---
id: 01MB8VHJR4C5J3QTYV43G78Y1R
kind: gotcha
title: Id-less tool hooks are Signal::Tool with call ANON_CALL (""), not Signal::Working any more
about:
- crates/jg-hook/src/harness/state.rs
- crates/jg-core/src/agentstate.rs
links: []
supersedes: []
by:
  agent: a114
  task: state-working-inflight-tool
  branch: master
created: 2027-01-01T14:47:58Z
---

from_event maps a Pre/PostTool without tool_use_id to an anonymous call; the ledger stores it as '#anon-N' and a PostToolUse ends the oldest one. Anonymous calls are excluded from permission-prompt marking (pending) and always answer a question, as before. Signal::Working now comes only from UserPromptSubmit, and it ends every call in flight.
