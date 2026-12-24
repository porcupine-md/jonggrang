---
id: 01MAME8ZG94V44GW97ZA3MQ4BN
kind: fact
title: e2e 23-attach-signals / 24-remote-attach-signals detect terminal-restore regressions via pty log bytes after the signal
about:
- e2e/23-*
- e2e/24-*
links: []
supersedes: []
by:
  agent: a11
  task: attach-sigterm-restore
  branch: master
created: 2026-12-24T16:31:16Z
---

Record the log size before `kill -SIG`, then `tail -c +N | od -c` and look for 033[?1049l / 033[?2004l. Against 0.31.2, the remote run had none and the local run exited 0. Run with JG_E2E_BIN=<old binary> to prove a scenario catches a bug.
