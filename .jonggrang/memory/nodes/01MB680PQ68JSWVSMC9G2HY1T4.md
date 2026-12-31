---
id: 01MB680PQ68JSWVSMC9G2HY1T4
kind: decision
title: 'Operator::confirm_always: confirm that ignores full mode and ''this kind'' grants'
about:
- crates/jg-mcp/src/operator.rs
- crates/jg-mcp/src/operator_tools.rs
links: []
supersedes: []
by:
  agent: a96
  task: session-tools
  branch: master
created: 2026-12-31T14:28:13Z
---

Use op.confirm_always(tool, why) for actions on the user's own things that must never run silently (session_kill of default or of the operator's own session). It uses the confirmer in any mode, never consults or adds to `granted`, and refuses with 'nobody attached' when there is no confirmer. Plain op.confirm keeps the old semantics (full mode = allowed).
