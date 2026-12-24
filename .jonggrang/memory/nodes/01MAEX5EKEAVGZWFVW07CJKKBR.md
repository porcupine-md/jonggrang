---
id: 01MAEX5EKEAVGZWFVW07CJKKBR
kind: fact
title: 'agent add/stop: spawn via orchestrate helpers, stop reuses engine::reclaim_reason'
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: agent-add-stop
  branch: master
created: 2026-12-22T12:56:02Z
---

agentcmd::add: resolves the tab (board's agents tab by default), assign_ids, spawn_member beside the tab's last agent pane (members = live ledger agents whose pane is in that candi tab, found via pane.list tab_id), registers status starting + set_kickoff (board delivers it), start_when_shell_ready, then apply_tab_layout; --save appends to jonggrang.yaml. stop: close pane, re-register with pane_id None + status gone, requeue its task with reclaim_reason(PaneLive::Gone) like the board, relayout. Both announce from "jonggrang" to "*". orchestrate's candi_name, pane_spec, start_when_shell_ready are pub for this.
