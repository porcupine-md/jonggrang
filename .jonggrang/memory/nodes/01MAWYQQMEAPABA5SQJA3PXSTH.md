---
id: 01MAWYQQMEAPABA5SQJA3PXSTH
kind: gotcha
title: 'agentcmd::panes_in returns a HashMap: pane order is lost'
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/agentcmd/**
links: []
supersedes: []
by:
  agent: a50
  task: viewer-fallback-tab
  branch: master
created: 2026-12-27T23:52:52Z
---

Need layout order (first pane of a tab)? Call pane.list yourself and keep the array order; panes_in only maps pane→tab.
