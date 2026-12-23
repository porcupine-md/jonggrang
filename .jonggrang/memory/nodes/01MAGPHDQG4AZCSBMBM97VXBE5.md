---
id: 01MAGPHDQG4AZCSBMBM97VXBE5
kind: convention
title: Agents control candi only via `jonggrang pane …` (pane_*/tab_*/agent_prompt tools); raw runtime is hook-blocked
about:
- crates/jg-cli/src/pane.rs
- crates/jg-mcp/src/tools_pane.rs
- crates/jg-hook/src/decide.rs
- crates/jg-hook/assets/pi-extension.ts
links: []
supersedes: []
by:
  agent: a11
  task: lead-candi-control
  branch: master
created: 2026-12-23T05:38:44Z
---

jg-cli pane.rs is the single check point: targets resolved against runtime.json's workspace (pane.list/tab.list), caller from JG_AGENT (none = human, lead rights). Workers: read anywhere in space, send/keys only own pane or pane.owner.<pane> == them. Hook candi-scope blocks `jonggrang runtime|candi … pane|agent|tab|workspace|api` for managed agents. New candi-touching tools must go through pane.rs, not call candi directly.
