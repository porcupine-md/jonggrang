---
id: 01MAHJCR5CXAY3PZ8JF99EP6DY
kind: gotcha
title: 'MCP identity: env JG_AGENT/JG_ROLE win over ancestor in mcp_identity, but pane Caller::from_env prefers ancestor'
about:
- crates/jg-cli/src/link.rs
- crates/jg-mcp/src/lib.rs
- crates/jg-cli/src/pane.rs
links: []
supersedes: []
by:
  agent: a12
  task: threat-model-draft
  branch: master
created: 2026-12-23T13:45:31Z
---

crates/jg-cli/src/link.rs mcp_identity uses $JG_AGENT/$JG_ROLE if set and only falls back to the ancestor process; crates/jg-cli/src/pane.rs Caller::from_env lets the ancestor's JG_AGENT win. So a worker that gets a `JG_ROLE=lead jonggrang mcp` past the identity-guard regex (e.g. through a script) could act as lead over MCP. Not fixed; flagged as threat-model W2.
