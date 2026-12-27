---
id: 01MAWYQQMDYH77XN7PA2Q5W2TT
kind: convention
title: Untitled viewer panes are recognised by tab name only when first pane of that tab (layout order)
about:
- crates/jg-cli/src/agentcmd/revive.rs
- candi/src/client/shell/jonggrang.rs
links: []
supersedes: []
by:
  agent: a50
  task: viewer-fallback-tab
  branch: master
created: 2026-12-27T23:52:52Z
---

revive::tab_name_of_first_pane (CLI, from pane.list order) and candi shell is_viewer_pane (snapshot.panes order) must keep the same rule: label/title is a viewer name, or the pane is the first pane of a tab labelled files/git/changes/issues. Both lists come from tab.layout.pane_ids(), so their order agrees; change both together.
