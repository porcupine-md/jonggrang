---
id: 01MAWZCNXQQ16CR3EJ1XSNXBZB
kind: gotcha
title: Fake candi in jg-cli tests must answer pane.get/pane.process_info per pane, or revive sees removed panes as running
about:
- crates/jg-cli/tests/**
- crates/jg-cli/src/agentcmd/**
links: []
supersedes: []
by:
  agent: a50
  task: release-0-43-0-3
  branch: master
created: 2026-12-28T00:04:18Z
---

agentcmd/revive.rs decides Gone/Shell/Running from pane.process_info, falling back to pane.get (pane_exists). A test fake whose catch-all replies ok for every method makes a removed pane look Running([]). Answer pane_not_found for unknown panes, as crates/jg-cli/tests/agentcmd.rs now does.
