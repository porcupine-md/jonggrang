---
id: 01MAF21NWH2HV15X4NJX89WNZZ
kind: fact
title: 'Hidden agents are live: documented in ARCHITECTURE (Team) and the skill'
about:
- ARCHITECTURE.md
- crates/jg-cli/assets/skill/**
links: []
supersedes: []
by:
  agent: worker-1
  task: hide-release
  branch: master
created: 2026-12-22T14:21:22Z
---

agent hide only parks the pane on a background `hidden` tab (meta agent.hidden.<id> = origin tab). The agent keeps its task, leases and messages, and still counts toward max_agents (agentcmd counts non-gone agents with a pane). The board engine doesn't special-case it: it is shown as `hidden` only. lead.md covers when to hide vs stop. SKILL.md is now exactly at its 160-line cap, so any addition there must remove a line.
