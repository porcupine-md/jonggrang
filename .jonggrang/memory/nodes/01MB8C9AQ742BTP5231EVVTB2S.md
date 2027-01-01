---
id: 01MB8C9AQ742BTP5231EVVTB2S
kind: decision
title: needs_input options come from the board's pane scan, not the hook; the hook reports fallback keys
about:
- crates/jg-cli/src/board/panescan.rs
- crates/jg-core/src/agentstate.rs
- crates/jg-hook/src/harness/state.rs
- crates/jg-cli/src/hook.rs
links: []
supersedes: []
by:
  agent: a108
  task: needs-input-options
  branch: master
created: 2027-01-01T10:21:19Z
---

The Claude Notification hook sets options_source 'fallback' (1/2/3). board/panescan.rs reads the pane of agents that are needs_input, have no state row, or whose terminal is not 'working', and calls ledger.set_pane_options / set_screen_dialog. A repeated identical notification keeps the pane options. tool/target come from the agent_tool table, written on every PreToolUse (hook.rs → record_pending_tool), valid for 600 s.
