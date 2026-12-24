---
id: 01MAF4SDRTKP7Z6X3NR0R523SZ
kind: gotcha
title: agentcmd::HideArgs is built by tui.rs; the CLI uses HideCmd
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a1
  task: agent-lifecycle
  branch: master
created: 2026-12-22T15:09:17Z
---

The board menu constructs `HideArgs { agent }` directly. `agent hide [--all]` parses HideCmd and calls hide_cmd. Adding a field to HideArgs breaks tui.rs.
