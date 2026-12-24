---
id: 01MAGNVJSBWPZDRWT50R4PSTKG
kind: convention
title: 'One team per candi workspace: tab and agent lookups never leave runtime.json''s workspace'
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/compact.rs
- crates/jg-cli/src/relayout.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a11
  task: space-isolation
  branch: master
created: 2026-12-23T05:26:48Z
---

agentcmd::all_tabs/open_tab list only Running.ws (no fallback to other workspaces); layout uses link::team_workspace. Another team in the same session may have tabs labelled team/hidden. Reach agents by pane id (w1:p2), never a bare candi name. Each agent's workspace is in ledger meta agent.ws.<id>.
