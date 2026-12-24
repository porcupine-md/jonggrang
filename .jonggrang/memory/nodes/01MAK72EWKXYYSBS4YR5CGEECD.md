---
id: 01MAK72EWKXYYSBS4YR5CGEECD
kind: fact
title: 'agent restart --idle/--all: restart_plan in agentcmd.rs is the pure selection; the menu runs it via jonggrang.exec'
about:
- crates/jg-cli/src/agentcmd.rs
- candi/src/client/shell/jonggrang.rs
- candi/src/client/shell/context_menu.rs
- candi/src/api/schema/jonggrang.rs
links: []
supersedes: []
by:
  agent: a12
  task: restart-agents
  branch: master
created: 2026-12-24T05:06:08Z
---

Working = holds a task or status working (not gone). The lead is skipped unless --include-lead (never allowed from candi). JSON: restart, skip, working, lines, changes, restarted, errors. candi: JonggrangPurpose::RestartChoice -> ClientContextMenuTarget::RestartAgents (centered) -> JonggrangConfirm::restart_agents preview/confirm.
