---
id: 01MAEWF5JX1ZKGQR0EY7B7F19P
kind: fact
title: '`jonggrang up` sets JG_AGENT to the agent id via orchestrate::assign_ids before panes exist'
about:
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: agent-identity
  branch: master
created: 2026-12-22T12:43:52Z
---

assign_ids registers each Member (status starting, no pane) when its name is unknown, then stores the resolved id in Member.id; pane env JG_AGENT=id, kickoff key and later registration use the id. Re-running up keeps existing ids. No CLI/MCP rename yet (task agent-rename); Ledger::rename_agent exists, emits agent.renamed and keeps the old name as alias.
