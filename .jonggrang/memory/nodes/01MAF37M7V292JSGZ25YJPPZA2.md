---
id: 01MAF37M7V292JSGZ25YJPPZA2
kind: decision
title: Relayout members come from the ledger home tab; one temp tab, rolled back on error
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/relayout.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: t5
  branch: master
created: 2026-12-22T14:42:05Z
---

Ledger meta agent.tab.<id> records each agent's home team tab (assign_ids in up/agent add); agentcmd::home_tab falls back to jonggrang.yaml, then the board's agents tab. tab_members = live, unhidden agents whose home is T, wherever their pane is now. apply_tab_layout brings member 0 home, parks the rest in ONE jonggrang-relayout tab (candi closes a tab when its last pane leaves), and on error moves the still-parked panes back beside member 0. agent hide/show use home_tab, never the current tab label. `layout` without --save stores layout.live.<tab> (cleared by up) and relayout::live_tab applies it.
