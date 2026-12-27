---
id: 01MAWY72Z2G3S8SV9SF3304DST
kind: fact
title: Restart pane rebuilds viewer commands for panes without pane.launch from label/title
about:
- crates/jg-cli/src/agentcmd/revive.rs
- crates/jg-cli/src/files.rs
links: []
supersedes: []
by:
  agent: a50
  task: new-tab-kind
  branch: master
created: 2026-12-27T23:43:47Z
---

revive::viewer_fallback maps a pane label/title files|git|changes|issues to files::view_command, so teams started before 0.43.0 restart too. Keep up's tab names in sync with files::*_TAB.
