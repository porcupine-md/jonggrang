---
id: 01MAEZR6FYDC0J1HP0GSTR9C75
kind: convention
title: Hidden panes live in meta agent.hidden.<id>
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-core/src/lib.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: worker-2
  task: agent-hide
  branch: master
created: 2026-12-22T13:41:14Z
---

agent hide parks the pane on a candi tab labelled hidden (new_tab, focus false) and stores the origin tab with SqliteLedger::hide_agent. agent show / show --all move_pane's it back and unhide_agent. Relayout and agent add skip agents whose hidden_origin is set. The pane id does not change. Board key h toggles; o (not m or Enter) opens the agent menu; right-click does too.
