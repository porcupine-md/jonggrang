---
id: 01MAJWKFT5QC74DV6ZYRPCMB64
kind: decision
title: Board TUI rounds run on a ticker thread; the UI only reads tui::Status
about:
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a12
  task: board-reexec-stale
  branch: master
created: 2026-12-24T02:03:12Z
---

tui::run spawns ticker() in a thread::scope; the UI talks to it through mpsc Cmd (Refresh, Note, Restart, ExecFailed, Stop) and reads a Mutex<Status> (round, log, error, rounds, notice, reexec). Never call engine.tick from the UI thread again: a blocked terminal write would freeze orchestration. Engine/Project are Send/Sync.
