---
id: 01MB8TXG9MSEAAJQ31YBDZKP5G
kind: decision
title: Launch permission mode is in the ledger (team.permission, agent.permission.<id>); relaunches use relaunch_yolo
about:
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/agentcmd/**
- crates/jg-core/src/agents.rs
links: []
supersedes: []
by:
  agent: a102
  task: ask-survives-restart
  branch: master
created: 2027-01-01T14:37:00Z
---

Every harness launch site must take yolo from orchestrate::relaunch_yolo(p, Some(id)) and call record_launch_mode after registering. Never pass a literal true. Sites today: agentcmd::launch (agent add, restart of a gone agent), revive::relaunch_here (restart in its own pane), and orchestrate::up (uses `ask = a.ask || kept`). fresh_after_task, restart_fresh_above, auto_restart_stale, watchdog reclaim, autoscale and the MCP/operator agent_restart/agent_add all shell out to `jonggrang agent restart|add`. orchestrate/ask_tests.rs audits the agent_launch( callers and fails when a new one appears.
