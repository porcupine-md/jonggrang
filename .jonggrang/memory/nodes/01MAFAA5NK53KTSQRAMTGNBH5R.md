---
id: 01MAFAA5NK53KTSQRAMTGNBH5R
kind: gotcha
title: 'agentcmd::AddArgs is built by tui.rs (board add prompt): new fields break it'
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a6
  task: t13
  branch: master
created: 2026-12-22T16:45:49Z
---

tui.rs constructs AddArgs { role, harness: Some(..), name, tab, save, force, fresh } directly; adding a field to AddArgs needs a matching tui.rs edit.
