---
id: 01MB8K5VX9VR155YQKX6GVHNZS
kind: convention
title: Operator agent-scoped calls resolve the candi session from the agent's project (root_session/agent_pane)
about:
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a108
  task: op-agent-calls-project-session-2
  branch: master
created: 2027-01-01T12:21:46Z
---

operator_candi::root_session(op, root) = runtime.json session (else projects' session/last_session), probed with workspace.list; a down session gives `not running: project <p>'s candi session <s> is stopped (start it with session_create or jonggrang up)` (error code not_running). Never pass an agent's bare pane id to pane_action (that means the connection's own session); use agent_pane + pane_action_on. A queued agent_prompt needs no session.
