---
id: 01MAEXSW7W8FGN5AMWDNHAAKKZ
kind: convention
title: max_agents (default 6, lead included) is on Team and enforced by agent add
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: team-config-global
  branch: master
created: 2026-12-22T13:07:12Z
---

Team.max_agents is validated >= agents listed (error names line). --lead/--workers raise it to fit. agentcmd::add refuses when live agents (pane, not gone) >= max_agents; lead-agent-tools should reuse that check. Lead kickoff (kickoff_text_for(m, max_agents)) says: start alone, add workers sized to parallel work up to max_agents, stop idle ones when the queue is empty.
