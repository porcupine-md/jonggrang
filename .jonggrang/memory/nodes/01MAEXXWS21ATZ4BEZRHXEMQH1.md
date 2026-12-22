---
id: 01MAEXXWS21ATZ4BEZRHXEMQH1
kind: convention
title: Lead add/stop tools shell out; --force skips the cap
about:
- crates/jg-mcp/src/lib.rs
- crates/jg-cli/src/agentcmd.rs
- crates/jg-hook/assets/pi-extension.ts
links: []
supersedes: []
by:
  agent: worker-2
  task: lead-agent-tools
  branch: master
created: 2026-12-22T13:09:23Z
---

MCP agent_add and agent_stop (and Pi jg_agent_add / jg_agent_stop) are lead-only and run JONGGRANG_BIN or current_exe as `jonggrang agent add|stop --json`, never --force. agentcmd::add refuses at max_agents with "team is at max_agents (N); stop an idle agent or raise max_agents" unless the human CLI passes --force. Tests stub the binary via JONGGRANG_BIN.
