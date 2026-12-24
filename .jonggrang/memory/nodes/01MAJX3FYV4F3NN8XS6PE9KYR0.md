---
id: 01MAJX3FYV4F3NN8XS6PE9KYR0
kind: fact
title: Live handoff covers every pane of every tab; 'hidden' tabs are ordinary tabs
about:
- candi/src/server/handoff.rs
- candi/src/server/headless/lifecycle.rs
- candi/src/server/headless/bootstrap.rs
links: []
supersedes: []
by:
  agent: a11
  task: handoff-drain-all-panes
  branch: master
created: 2026-12-24T02:11:56Z
---

server::handoff::pane_terminals(workspaces) lists what is paused, exported and resumed. agent_hide parks panes in a normal tab, so they are included. Imported runtimes start quiesced (initially_quiesced) and only resume via TerminalRuntimeRegistry::resume_handoff_readers after commit.
