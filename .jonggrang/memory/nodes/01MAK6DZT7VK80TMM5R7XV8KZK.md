---
id: 01MAK6DZT7VK80TMM5R7XV8KZK
kind: convention
title: agent.added marks a runtime extra worker; internal adds that follow the team file must log another event
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/autoscale.rs
- crates/jg-cli/src/team/**
links: []
supersedes: []
by:
  agent: a11
  task: team-apply-config
  branch: master
created: 2026-12-24T04:54:57Z
---

team apply keeps workers that have an agent.added event (autoscale, agent add, the lead's tools) while the team is within max_agents; any other worker missing from the file is stopped. So code that starts an agent because the team file lists it must emit something else (team apply uses agent.applied).
