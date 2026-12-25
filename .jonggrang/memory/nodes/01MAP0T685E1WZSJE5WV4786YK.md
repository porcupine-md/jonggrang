---
id: 01MAP0T685E1WZSJE5WV4786YK
kind: decision
title: agent restart --idle/--all never revive gone agents; --gone does
about:
- crates/jg-cli/src/agentcmd.rs
- candi/src/api/schema/jonggrang.rs
- docs/teams.md
links: []
supersedes: []
by:
  agent: a12
  task: agent-restart-idle-gone
  branch: master
created: 2026-12-25T07:14:29Z
---

restart_plan(agents, task, RestartSel{idle, all, gone, include_lead}). A gone agent (status gone or no pane) is skipped as 'gone (--gone)' unless sel.gone. --gone works alone. candi's space menu calls `agent restart --idle` through its allowlist in candi/src/api/schema/jonggrang.rs; to add a gone option there, also allowlist --gone.
