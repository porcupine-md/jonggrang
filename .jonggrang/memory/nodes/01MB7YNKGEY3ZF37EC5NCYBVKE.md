---
id: 01MB7YNKGEY3ZF37EC5NCYBVKE
kind: fact
title: agent_prompt queues by default while the agent state is working or needs_input
about:
- crates/jg-mcp/src/operator_tools.rs
- crates/jg-mcp/src/operator_agents.rs
links: []
supersedes: []
by:
  agent: a102
  task: desktop-api-expose
  branch: master
created: 2027-01-01T06:23:21Z
---

operator_agents::busy reads ledger.agent_state; queue:false forces the old `jonggrang pane prompt` path. Queued prompts use sender "operator" and are typed by the board's promptq tick.
