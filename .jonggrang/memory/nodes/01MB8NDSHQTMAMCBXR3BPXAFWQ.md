---
id: 01MB8NDSHQTMAMCBXR3BPXAFWQ
kind: decision
title: 'Operator calls that name no session use default_session: own if running, else the only running project session'
about:
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a102
  task: op-session-tools-project
  branch: master
created: 2027-01-01T13:01:02Z
---

operator_candi::default_session (used by session_arg, space_arg, Filter::watch_default) probes the connection's own session with workspace.list. If the session is down, it falls back to the single running session in scope that runs a project. With none or several running it returns `not running: …` (code not_running). Use space_arg/session_arg in new session-scoped tools, never Space::load / op.candi, which are hard-wired to the connection's session.
