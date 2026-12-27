---
id: 01MATNBHFP4B4NS8EBPNJA1DCY
kind: gotcha
title: 'Global menu tests must find items by label: inserting an item shifts indexes'
about:
- candi/src/client/shell/global_menu.rs
- candi/src/client/shell/tests/**
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-menu
  branch: master
created: 2026-12-27T02:30:27Z
---

chrome_context test used highlighted: 4 for detach; it now looks the index up via global_menu_items. tests::surface() is pub(super) so sibling test modules can compose overlays (no overlay renders without a pane surface).
