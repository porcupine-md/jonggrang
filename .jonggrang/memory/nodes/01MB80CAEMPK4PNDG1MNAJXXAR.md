---
id: 01MB80CAEMPK4PNDG1MNAJXXAR
kind: gotcha
title: 'Transcript/harness_status e2e: set CLAUDE_CONFIG_DIR, CODEX_HOME, PI_CODING_AGENT_DIR, XDG_DATA_HOME to the sandbox'
about:
- e2e/**
- crates/jg-mcp/src/operator_agents.rs
links: []
supersedes: []
by:
  agent: a102
  task: desktop-p0-e2e
  branch: master
created: 2027-01-01T06:53:14Z
---

HOME is kept in e2e sandboxes, so the operator's transcript locator and harness_status login checks would look at the real ~/.claude etc. Claude transcript path: $CLAUDE_CONFIG_DIR/projects/<root with non-alnum -> '-'>/<session_id>.jsonl; the session is recorded by a session_start hook. agent.transcript fires only for a file that existed at the previous snapshot.
