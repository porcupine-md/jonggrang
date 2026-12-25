---
id: 01MAPT97THB16227GVVTGZT8SH
kind: decision
title: '`jonggrang down` closes only the recorded workspace; down_plan is the pure rule'
about:
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/main.rs
links: []
supersedes: []
by:
  agent: a11
  task: up-default-session
  branch: master
created: 2026-12-25T14:39:36Z
---

down (lead or human only) marks the ledger agents gone, removes workspace/board_pane from runtime.json (the session name is kept) before it closes the space (the process may run inside it), then closes only that workspace id. It stops the server only when the session != default and the space was the only one there. When the team is busy (claimed/running/waiting tasks or working agents) it asks on a terminal and refuses off one unless --yes.
