---
id: 01MB8EDSYPT6MREAXP0QCE0B1W
kind: decision
title: last_tool lives in agent_state columns but is read separately from AgentStateRow
about:
- crates/jg-core/src/agentstate.rs
- crates/jg-mcp/src/operator_tools.rs
links: []
supersedes: []
by:
  agent: a108
  task: op-last-tool
  branch: master
created: 2027-01-01T10:58:43Z
---

SqliteLedger::record_last_tool writes agent_state.last_tool (JSON) and tool_pushed_ms; read it with last_tool(who)/last_tools(). tx_put's upsert never touches those columns, so state writes keep it. AgentStateRow has no last_tool field on purpose (struct literals in jg-cli board tests).
