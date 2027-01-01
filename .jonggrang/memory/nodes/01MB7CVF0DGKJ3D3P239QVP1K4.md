---
id: 01MB7CVF0DGKJ3D3P239QVP1K4
kind: module
title: 'Board PEERS view: tui/peers.rs collector thread feeds Data.peers; None hides the view and its `p` hint'
about:
- crates/jg-cli/src/tui.rs
- crates/jg-cli/src/tui/**
links: []
supersedes: []
by:
  agent: a99
  task: peer-board-tab
  branch: master
created: 2027-01-01T01:11:59Z
---

peers::collector runs in tui::run's thread scope (stopped via Shared.stop after ui_loop); gather copies Shared::get() into Data.peers. event_loop calls Shared::opened after each key so opening the view pokes an immediate read including shared agents (peermsg::peer_agents, a blocking board read). Use board_hints_for(d), not board_hints(), when drawing the hint bar.
