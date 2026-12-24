---
id: 01MAHK1JEJY6674X5K2WMPCV87
kind: gotcha
title: candi tab bar overflow '…' marker draws over the first cell of a clipped/scrolled tab
about:
- candi/src/client/shell/tabs.rs
links: []
supersedes: []
by:
  agent: a12
  task: candi-tab-badges
  branch: master
created: 2026-12-23T13:56:53Z
---

render_tab_bar puts the overflow ellipsis at tab_scroll_left.right() (or content.x), which is the first column of the first visible tab. Anything that must stay visible at a tab's left edge (the agent badge) needs a blank leading column when the tab is clipped. tabs.rs tab_cell does this: a cut name pushes the padding to the left.
