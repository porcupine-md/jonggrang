---
id: 01MAWXF0KDHBZ4QQFN86SRDTVQ
kind: gotcha
title: Board 'exited' uses a pane.process_info probe in tui.rs, a copy of private revive::pane_state
about:
- crates/jg-cli/src/tui.rs
- crates/jg-cli/src/agentcmd/revive.rs
links: []
supersedes: []
by:
  agent: a50
  task: t17
  branch: master
created: 2026-12-27T23:30:38Z
---

Keep the shell test the same as revive::state_of (all foreground procs pass orchestrate::is_shell, and an empty list does not count) if either one changes.
