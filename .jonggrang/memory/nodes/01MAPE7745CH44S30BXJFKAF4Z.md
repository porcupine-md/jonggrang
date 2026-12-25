---
id: 01MAPE7745CH44S30BXJFKAF4Z
kind: decision
title: Board self re-exec watches argv[0]/PATH path (symlinks kept), not $JONGGRANG_BIN or the canonical exe
about:
- crates/jg-cli/src/restale.rs
- crates/jg-cli/src/tui.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a11
  task: board-reexec-after-update
  branch: master
created: 2026-12-25T11:08:47Z
---

restale::self_path resolves argv[0] (PATH lookup when bare), keeps it if it stats equal to the running file (running_stamp: /proc/self/exe on Linux, which still stats the old inode after a rename install), else falls back to current_exe minus ' (deleted)'. Keeping the symlink path means a brew upgrade that repoints bin/jonggrang triggers it. Each start emits event board.self_watch {path, running, installed, version}: check it first when a board did not restart.
