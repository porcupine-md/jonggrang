---
id: 01MAEWSTZC97NRX1DCMCQQGBBX
kind: fact
title: Pre-wired stubs for agent add/stop/rename and layout; spawn_member/apply_tab_layout ready
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/rename.rs
- crates/jg-cli/src/relayout.rs
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/main.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: team-file
  branch: master
created: 2026-12-22T12:49:42Z
---

main.rs routes `agent add|stop|rename` to agentcmd.rs / rename.rs and `layout <tab> <preset> [--save]` to relayout.rs; all bail "not implemented yet". orchestrate::spawn_member(p, h, member, beside_pane, session) splits right with the member's env (caller registers/starts the agent). apply_tab_layout(h, ws, tab_id, tab, member_panes, board) parks non-anchor panes in new tabs then pane.move's them back per plan. Both carry #[allow(dead_code)] until their tasks use them; Team::save rewrites YAML without comments.
