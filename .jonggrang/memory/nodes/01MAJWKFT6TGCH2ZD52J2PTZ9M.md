---
id: 01MAJWKFT6TGCH2ZD52J2PTZ9M
kind: convention
title: Board/watch self re-exec goes through restale::SelfWatch, once per binary fingerprint
about:
- crates/jg-cli/src/restale.rs
- crates/jg-cli/src/orchestrate.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a12
  task: board-reexec-stale
  branch: master
created: 2026-12-24T02:03:12Z
---

check(enabled) → Reexec once per new stamp, then Notice; force() for R; exec_failed() after reexec() returns. Re-exec only between rounds (TUI: ticker paused, terminal restored). JG_BOARD_REEXEC marks the new process; note_reexec logs and removes it so spawned commands don't inherit it.
