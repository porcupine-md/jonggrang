---
id: 01MAHK1JEK3320W707NE4YECPN
kind: fact
title: 'Per-tab agent status is already aggregated client-side: use ClientShellTab.agent_status, don''t recompute'
about:
- candi/src/client/shell/**
links: []
supersedes: []
by:
  agent: a12
  task: candi-tab-badges
  branch: master
created: 2026-12-23T13:56:53Z
---

endpoint_agent_state::project_aggregate_status sets tab.agent_status (and workspace.agent_status) to the max-priority status of the agents in it, using shell.rs status_priority (Blocked > Done > Working > Idle > Unknown), after the seen/done projection. A tab with no agents keeps the endpoint value, so check snapshot.agents for that tab_id before showing agent UI.
