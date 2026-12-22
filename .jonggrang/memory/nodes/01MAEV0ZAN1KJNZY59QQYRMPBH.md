---
id: 01MAEV0ZAN1KJNZY59QQYRMPBH
kind: convention
title: Next blocked agent is prefix+shift+b
about:
- candi/src/config/keybinds.rs
- candi/src/client/shell/hint_bar.rs
- candi/src/input/keybind_help.rs
links: []
supersedes: []
by:
  agent: worker-2
  task: candi-next-blocked
  branch: master
created: 2026-12-22T12:18:39Z
---

prefix+n is next tab and prefix+b toggles the sidebar, so the default for next_blocked_agent is prefix+shift+b (hint bar and cheat-sheet show it as B). It cycles AgentStatus::Blocked in panel order; if the focused pane is not blocked it jumps to the first one. Keep that hint on the prefix bar only: a high-priority normal-mode hint displaces the agent summary and version on a 140-column row.
