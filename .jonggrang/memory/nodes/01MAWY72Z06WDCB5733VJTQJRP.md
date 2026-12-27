---
id: 01MAWY72Z06WDCB5733VJTQJRP
kind: convention
title: candi New tab goes through begin_new_tab (jonggrang.rs); plain shell path is plain_new_tab (overlay_input.rs)
about:
- candi/src/client/shell/**
links: []
supersedes: []
by:
  agent: a50
  task: new-tab-kind
  branch: master
created: 2026-12-27T23:43:47Z
---

Key, tab bar +, tab menu and mobile all route to begin_new_tab(workspace_id): in a project (workspace_project) it opens a centered ContextMenu target NewTabKind; Shell and non-projects call plain_new_tab (name prompt or tab.create). Other kinds run `--json tab new KIND --workspace WS` (allowlisted). Kinds cached in jonggrang_tab_kinds per root.
