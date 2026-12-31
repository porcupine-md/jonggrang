---
id: 01MB60BTQ9P7W7892TVCK3AVM7
kind: decision
title: 'clean build detection fails safe: unreadable process list = project busy'
about:
- crates/jg-cli/src/clean.rs
links: []
supersedes: []
by:
  agent: a90
  task: ci-macos-android-fix
  branch: master
created: 2026-12-31T12:14:29Z
---

builds_running returns one UNKNOWN_PID (0) entry when neither /proc nor ps works, and the ps path counts a build whose cwd lsof cannot read; every caller then refuses/skips unless --force. Tests toggle the cfg(test) thread_local NO_PROCESS_LIST. On macOS a shebang script shows in ps args as `/bin/sh <path>/cargo`, so the name is matched on the first two argv words.
