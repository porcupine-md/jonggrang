---
id: 01MAF93FV4MEJ8W3JH93Q48WYK
kind: gotcha
title: 'Right-click order in mouse.rs: pane passthrough, mouse_capture, agent rows, workspaces, tabs, panes'
about:
- candi/src/client/shell/mouse.rs
links: []
supersedes: []
by:
  agent: a6
  task: t9
  branch: master
created: 2026-12-22T16:24:41Z
---

Sidebar agent rows (hits.agents) must be tested before active_endpoint_workspace_at, or the workspace menu swallows them. hits.endpoint_agents (remote endpoints) get no right-click menu.
