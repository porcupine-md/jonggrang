---
id: 01MAWZ1KEQV333EA433JFM7C1Y
kind: gotcha
title: 'Viewer panes run via exec: stopping one closes its pane (and a sole-pane tab)'
about:
- crates/jg-cli/src/agentcmd/revive.rs
- crates/jg-cli/src/newtab.rs
links: []
supersedes: []
by:
  agent: a50
  task: viewer-restart-live
  branch: master
created: 2026-12-27T23:58:16Z
---

To restart a running viewer, open the replacement first (pane.split beside it with board_spec env), then stop the old one; never stop-then-reuse as for agents. revive.rs ViewerRestart encodes this.
